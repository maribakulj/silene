//! The program: starts Silene for a person or on a server, and looks after its
//! data. What Silene publishes lives in `silene-server`.

mod access;
mod account;
mod app;
mod backup;
mod browsers;
mod config;
mod doctor;
mod host;
mod install;
mod instance;
mod lang;
mod login;
mod logs;
mod metrics;
mod notice;
mod online;
mod page;
mod service;
mod tray;
mod update;

use std::ffi::OsString;
use std::io::{IsTerminal, Write, stdin, stdout};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use lexopt::ValueExt;
use silene_server::{
    AppState,
    admin::{AdminState, Extras},
};
use silene_store::Store;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;

use app::{App, Exit};
use backup::Origin;
use config::{Options, Settings};
use host::Host;
use install::Install;
use instance::{Lock, Running};
use lang::Lang;
use login::AtLogin;

/// The packaging workflow sets another one to try an update.
pub const VERSION: &str = match option_env!("SILENE_BUILD_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

fn main() -> ExitCode {
    Lang::of_system().make_current();
    let command = match read_command_line(std::env::args_os()) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("Silene: {error}\n\n{}", help());
            return ExitCode::from(2);
        }
    };
    let desktop = matches!(command.action, Action::Desktop { .. });
    match run(command) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Silene: {error:#}");
            if desktop {
                show_failure(&error);
            }
            ExitCode::FAILURE
        }
    }
}

struct CommandLine {
    options: Options,
    action: Action,
}

#[derive(Debug, PartialEq)]
enum Action {
    Desktop {
        background: bool,
    },
    Serve,
    Open {
        print: bool,
    },
    Status,
    Quit,
    Backup {
        to: Option<PathBuf>,
        extras: Extras,
    },
    Restore {
        from: PathBuf,
        origin: Origin,
        publish: bool,
    },
    Online(online::terminal::Wish),
    Doctor,
    Update {
        install: bool,
        undo: bool,
    },
    UninstallData {
        yes: bool,
    },
    Licences,
    Version,
    Help,
}

/// Those of the libraries Silene contains: packaging/licences/licences.sh.
const LICENCES: &str = include_str!("../licences.txt");

fn read_command_line(arguments: impl IntoIterator<Item = OsString>) -> Result<CommandLine> {
    use lexopt::Arg::{Long, Short, Value};
    let mut parser = lexopt::Parser::from_iter(arguments);
    let mut options = Options::default();
    let (mut words, mut flags) = (Vec::<OsString>::new(), Vec::<String>::new());
    let mut contact = None;
    let (mut certificate, mut key) = (None, None);
    while let Some(argument) = parser.next()? {
        match argument {
            Long("data") => options.data = Some(parser.value()?.into()),
            Long("config") => options.config = Some(parser.value()?.into()),
            Long("address") => options.address = Some(parser.value()?.parse()?),
            Long("port") => options.port = Some(parser.value()?.parse()?),
            Long("contact") => contact = Some(parser.value()?.string()?),
            Long("certificate") => certificate = Some(parser.value()?.into()),
            Long("key") => key = Some(parser.value()?.into()),
            Long("version") | Short('V') => words.insert(0, "--version".into()),
            Long("help") | Short('h') => words.insert(0, "--help".into()),
            Long(flag) => flags.push(flag.to_owned()),
            Value(word) => words.push(word),
            Short(_) => return Err(argument.unexpected().into()),
        }
    }
    let mut words = words.into_iter();
    let word = words.next().unwrap_or_default();
    let mut flag = |name: &str| {
        let before = flags.len();
        flags.retain(|flag| flag != name);
        flags.len() < before
    };
    let action = match word.to_str().unwrap_or("?") {
        "" => Action::Desktop {
            background: flag("background"),
        },
        "serve" => Action::Serve,
        "open" => Action::Open {
            print: flag("print"),
        },
        "status" => Action::Status,
        "quit" => Action::Quit,
        "backup" => Action::Backup {
            to: words.next().map(Into::into),
            extras: Extras {
                pictures: flag("pictures"),
                files: flag("files"),
            },
        },
        "restore" | "import" => Action::Restore {
            from: words
                .next()
                .with_context(|| say!("quel fichier ?", "which file?"))?
                .into(),
            origin: if word == "import" {
                Origin::Elsewhere
            } else {
                Origin::Here
            },
            publish: flag("publish"),
        },
        "online" => Action::Online(online::terminal::Wish {
            domain: words.next().map(|name| name.string()).transpose()?,
            contact: contact.take(),
            agreed: flag("agree"),
            only_check: flag("check"),
            letter: flag("letter"),
            leave: flag("off"),
            own: match (&certificate, &key) {
                (Some(_), Some(_)) => certificate.take().zip(key.take()),
                // One without the other is refused below.
                _ => None,
            },
        }),
        "doctor" => Action::Doctor,
        "licences" | "licenses" => Action::Licences,
        "update" => Action::Update {
            install: flag("install"),
            undo: flag("undo"),
        },
        "uninstall-data" => Action::UninstallData { yes: flag("yes") },
        "--version" => {
            return Ok(CommandLine {
                options,
                action: Action::Version,
            });
        }
        "--help" => {
            return Ok(CommandLine {
                options,
                action: Action::Help,
            });
        }
        _ => {
            let word = word.display();
            anyhow::bail!(say!(
                "commande inconnue : {word}",
                "unknown command: {word}"
            ));
        }
    };
    let left = flags
        .into_iter()
        .map(|flag| format!("--{flag}"))
        .chain(words.map(|word| word.display().to_string()))
        .chain(contact)
        .chain(
            [certificate, key]
                .into_iter()
                .flatten()
                .map(|path: PathBuf| path.display().to_string()),
        )
        .next();
    if let Some(left) = left {
        anyhow::bail!(say!(
            "je ne comprends pas : {left}",
            "I do not understand: {left}"
        ));
    }
    Ok(CommandLine { options, action })
}

fn help() -> String {
    say!(
        "Silene publie le catalogue d'une bibliothèque, d'archives, d'un musée ou d'une photothèque.

  silene                      ouvre Silene sur cet ordinateur
  silene serve                sert depuis un serveur ; affiche l'adresse et un code
  silene open [--print]       ouvre la page, ou affiche une adresse à usage unique
  silene status               dit si Silene fonctionne
  silene quit                 arrête Silene
  silene backup [FICHIER]     sauvegarde le catalogue et vos réponses
         --pictures           avec les aperçus des photographies
         --files              avec les fichiers envoyés, parties non publiées comprises
  silene restore FICHIER      remet une sauvegarde en place ; ce qui n'était plus
                              public attend votre accord sur la page privée
         --publish            sans attendre
  silene import FICHIER       reprend ici le catalogue préparé sur un autre ordinateur,
                              avec le même accord et la même option
  silene online [NOM]         sert le catalogue à l'adresse https://NOM, ou dit où il en est
         --contact ADRESSE    où l'autorité peut écrire ; facultatif
         --agree              accepte les conditions de l'autorité qui donne le certificat
         --check              vérifie seulement où mène le nom
         --letter             écrit la demande à envoyer au service informatique
         --certificate FICHIER --key FICHIER
                              utilise le certificat de votre établissement
         --off                ne sert plus d'adresse publique
  silene doctor               vérifie l'installation
  silene licences             montre les licences des bibliothèques qu'il contient
  silene update               cherche une nouvelle version
         --install            l'installe, après une sauvegarde
         --undo               revient à la version précédente
  silene uninstall-data       efface les données ; --yes ne demande rien

  --data DOSSIER --config FICHIER --address IP --port PORT --version --help",
        "Silene publishes the catalogue of a library, an archive, a museum or a photo library.

  silene                      opens Silene on this computer
  silene serve                serves from a server; prints the address and a code
  silene open [--print]       opens the page, or prints an address that works once
  silene status               says whether Silene is running
  silene quit                 stops Silene
  silene backup [FILE]        backs up the catalogue and your answers
         --pictures           with the previews of the photographs
         --files              with the files that were sent, unpublished parts included
  silene restore FILE         puts a backup back; what was no longer public waits
                              for your agreement on the private page
         --publish            without waiting
  silene import FILE          takes over the catalogue prepared on another computer,
                              with the same agreement and option
  silene online [NAME]        serves the catalogue at https://NAME, or says how it is going
         --contact ADDRESS    where the authority can write; optional
         --agree              agrees to the terms of the authority that gives the certificate
         --check              only checks where the name leads
         --letter             writes the request to send to the IT department
         --certificate FILE --key FILE
                              uses the certificate of your institution
         --off                no longer serves a public address
  silene doctor               checks the installation
  silene licences             shows the licences of the libraries it contains
  silene update               looks for a new version
         --install            installs it, after a backup
         --undo               goes back to the previous version
  silene uninstall-data       erases the data; --yes asks nothing

  --data FOLDER --config FILE --address IP --port PORT --version --help"
    )
}

fn run(CommandLine { options, action }: CommandLine) -> Result<ExitCode> {
    // Neither reads the settings: they must work when the settings are wrong.
    match action {
        Action::Version => {
            println!("Silene {VERSION}");
            return Ok(ExitCode::SUCCESS);
        }
        Action::Help => {
            println!("{}", help());
            return Ok(ExitCode::SUCCESS);
        }
        Action::Licences => {
            // Whoever reads the first page only closes the pipe.
            stdout().write_all(LICENCES.as_bytes()).ok();
            return Ok(ExitCode::SUCCESS);
        }
        Action::Doctor => return Ok(doctor::run(&options)),
        _ => {}
    }
    if matches!(&action, Action::Online(wish) if wish.domain.is_some() && !wish.letter) {
        online::terminal::start_service()?;
    }
    let settings = Settings::load(&options)?;
    settings.language.make_current();
    let data = settings.data.clone();
    match action {
        Action::Desktop { background } => desktop(&options, settings, background)?,
        Action::Serve => serve(&options)?,
        Action::Online(wish) => return online::terminal::run(&settings, wish),
        Action::Open { print } => {
            let running = instance::running(&data)?;
            if print {
                println!("{}", running.ask("link")?);
            } else {
                running.ask("open")?;
            }
        }
        Action::Status => {
            let running = Running::read(&data).filter(Running::answers);
            println!(
                "{}",
                match &running {
                    Some(running) => {
                        let address = running.local();
                        say!(
                            "Silene fonctionne : http://{address}/",
                            "Silene is running: http://{address}/"
                        )
                    }
                    None => say!("Silene ne fonctionne pas.", "Silene is not running."),
                }
            );
            if running.is_none() {
                return Ok(ExitCode::FAILURE);
            }
        }
        Action::Quit => drop(quit_running(&data)?),
        Action::Backup { to, extras } => {
            if to.as_deref() == Some(service::HANDED.as_ref()) {
                backup::write(&data, extras, service::handed(stdout())?)?;
                return Ok(ExitCode::SUCCESS);
            }
            let to = to.unwrap_or_else(|| backup::file_name("").into());
            if service::must_do_it(&data)? {
                service::back_up(&to, extras)?;
            } else {
                backup::make(&data, extras, &to)?;
                println!("{}", to.display());
            }
        }
        Action::Restore {
            from,
            origin,
            publish,
        } => {
            let from = if from == Path::new(service::HANDED) {
                service::handed(stdin())?
            } else if service::must_do_it(&data)? {
                service::restore(&from, origin, publish)?;
                return Ok(ExitCode::SUCCESS);
            } else {
                backup::open(&from)?
            };
            let _lock = instance::lock_alone(&data)?;
            let before = backup::restore(&data, from, origin, publish)?;
            let before = before.display();
            println!(
                "{}",
                say!(
                    "Sauvegarde remise en place. Ce qu'elle remplace est gardé trente jours dans {before}",
                    "Backup put back. What it replaces is kept for thirty days in {before}"
                )
            );
            if !publish {
                println!(
                    "{}",
                    say!(
                        "Si elle rendait public ce qui ne l'est plus, le catalogue attend votre accord dans la page privée.",
                        "If it would make public what no longer is, the catalogue waits for your agreement on the private page."
                    )
                );
            }
        }
        Action::Update { install, undo } => update_from_terminal(&settings, install, undo)?,
        Action::UninstallData { yes } => {
            let word = say!("effacer", "erase");
            let folder = data.display();
            if !yes {
                println!(
                    "{}",
                    say!(
                        "Tout ce que Silene garde dans {folder} sera effacé, sauvegardes comprises.\nPour confirmer, écrivez « {word} » :",
                        "Everything Silene keeps in {folder} will be erased, backups included.\nTo confirm, write \"{word}\":"
                    )
                );
                let mut answer = String::new();
                stdin().read_line(&mut answer)?;
                ensure!(
                    answer.trim().to_lowercase() == word,
                    say!("Rien n'a été effacé.", "Nothing was erased.")
                );
            }
            let lock = quit_running(&data)?;
            erase(
                &data,
                &at_login(&options, &settings, &Install::detect()?)?,
                lock,
            )?;
        }
        Action::Doctor | Action::Licences | Action::Version | Action::Help => {}
    }
    Ok(ExitCode::SUCCESS)
}

/// Stops the Silene that runs, if any, and holds its folder.
fn quit_running(data: &Path) -> Result<Lock> {
    let end = Instant::now() + app::END + Duration::from_secs(5);
    loop {
        if let Some(lock) = instance::lock(data)? {
            return Ok(lock);
        }
        // It may be starting, or already stopping: neither answers.
        let asked = Running::read(data).map(|running| running.ask("quit"));
        ensure!(
            Instant::now() < end,
            say!(
                "Silene ne s'arrête pas : {asked:?}",
                "Silene does not stop: {asked:?}"
            )
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn at_login(options: &Options, settings: &Settings, install: &Install) -> Result<AtLogin> {
    let chosen = options.data.is_some() || std::env::var_os("SILENE_DATA").is_some();
    AtLogin::new(install.clone(), chosen.then_some(settings.data.as_path()))
}

fn erase(data: &Path, at_login: &AtLogin, lock: Lock) -> Result<()> {
    // It is not a reason to keep the data.
    let forgotten = at_login.set(false);
    drop(lock);
    backup::erase(data).with_context(|| {
        say!(
            "Tout n'a pas pu être effacé. Fermez les programmes qui lisent ce fichier, puis recommencez.",
            "Not everything could be erased. Close the programs that read this file, then start again."
        )
    })?;
    forgotten.with_context(|| {
        say!(
            "Tout a été effacé, mais Silene démarrera encore avec la session. Retirez-le dans les réglages de votre ordinateur.",
            "Everything was erased, but Silene will still start with the session. Remove it in the settings of your computer."
        )
    })
}

fn desktop(options: &Options, settings: Settings, background: bool) -> Result<()> {
    let Some(lock) = instance::lock(&settings.data)? else {
        if !background {
            instance::running(&settings.data)?.ask("open")?;
        }
        return Ok(());
    };
    logs::start(&settings.data, settings.log)?;
    #[cfg(unix)]
    open_many_files();
    let install = Install::detect()?;
    update::tidy(&settings.data, &install);
    let listener = app::listen(&settings, true)?;
    let address = listener.local_addr()?;
    let app = App::new(
        settings.clone(),
        install.clone(),
        Some(at_login(options, &settings, &install)?),
        address,
    )?;
    let runtime = Runtime::new()?;
    let (server, admin) = start(&runtime, &app, listener)?;
    println!(
        "{}",
        say!(
            "Silene fonctionne : http://{address}/\nSi aucune page ne s'ouvre : silene open --print",
            "Silene is running: http://{address}/\nIf no page opens: silene open --print"
        )
    );
    if !background {
        app.open_browser();
    }
    let exit = tray::run(runtime.handle(), &app);
    end(runtime, &app, server, admin)?;

    match exit {
        Exit::Quit => Ok(()),
        Exit::Erase => erase(
            &settings.data,
            &at_login(options, &settings, &install)?,
            lock,
        ),
        Exit::Update(ready) => {
            let done = update::apply(&settings, &install, &ready);
            drop(lock);
            // The Windows installer starts the new version itself.
            if done.is_err() || !matches!(install, Install::Windows(_)) {
                update::relaunch(&install, &settings.data)?;
            }
            done
        }
        Exit::RollBack => {
            let done = update::roll_back(&settings, &install);
            drop(lock);
            update::relaunch(&install, &settings.data)?;
            done.map(drop)
        }
        Exit::Restore(from, origin) => {
            let done = backup::open(&from)
                .and_then(|file| backup::restore(&settings.data, file, origin, false));
            std::fs::remove_file(&from).ok();
            drop(lock);
            // It opens again either way, on what is there.
            update::relaunch(&install, &settings.data)?;
            done.map(drop)
        }
    }
}

/// Each visitor is an open file. A program opened from the Finder may have 256
/// of them, and the store needs some too.
#[cfg(unix)]
fn open_many_files() {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    const WANTED: u64 = 4096;
    /// As many visitors as the server takes, and what Silene opens for itself.
    const ENOUGH: u64 = 1300;
    let limit = getrlimit(Resource::Nofile);
    let now = limit.current.unwrap_or(u64::MAX);
    let mut obtained = now;
    if now < WANTED {
        let wanted = limit.maximum.map_or(WANTED, |most| most.min(WANTED));
        let raised = Rlimit {
            current: Some(wanted),
            maximum: limit.maximum,
        };
        match setrlimit(Resource::Nofile, raised) {
            Ok(()) => obtained = wanted,
            Err(error) => tracing::warn!(%error, "the limit of open files stays"),
        }
    }
    if obtained < ENOUGH {
        tracing::warn!(
            obtained,
            "few files may be open: many visitors at once would be refused"
        );
    }
}

fn serve(options: &Options) -> Result<()> {
    let settings = Settings::load(options)?;
    logs::start(&settings.data, settings.log)?;
    #[cfg(unix)]
    open_many_files();
    // The same process goes on: a container ends with it.
    while let Exit::Restore(from, origin) = serve_once(Settings::load(options)?)? {
        let lock = instance::lock_alone(&settings.data)?;
        // It serves again either way, on what is there.
        let done = backup::open(&from)
            .and_then(|file| backup::restore(&settings.data, file, origin, false));
        if let Err(error) = done {
            tracing::error!("nothing was replaced: {error:#}");
        }
        std::fs::remove_file(&from).ok();
        drop(lock);
    }
    Ok(())
}

fn serve_once(settings: Settings) -> Result<Exit> {
    let lock = instance::lock_alone(&settings.data)?;
    let listener = app::listen(&settings, false)?;
    let address = listener.local_addr()?;
    let app = App::new(settings, Install::detect()?, None, address)?;
    let runtime = Runtime::new()?;
    let (server, admin) = start(&runtime, &app, listener)?;
    let url = app.url();
    println!(
        "{}",
        say!(
            "Silene sert sur {address}\nAdresse : {url}/\nPour un code d'entrée : silene open --print",
            "Silene is serving on {address}\nAddress: {url}/\nFor a code to come in: silene open --print"
        )
    );
    // A journal has more readers than Silene has administrators.
    if !app.access.is_known() {
        let code = app.access.new_code()?;
        println!(
            "{}",
            say!(
                "Premier code, valable une fois pendant 30 minutes : {code}",
                "First code, valid once within 30 minutes: {code}"
            )
        );
    }
    end(runtime, &app, server, admin)?;
    drop(lock);
    Ok(app.status().exit.unwrap_or(Exit::Quit))
}

/// Lets what is under way end, and closes the store. Each step has its limit.
fn end(runtime: Runtime, app: &App, server: Server, admin: AdminState) -> Result<()> {
    app.waits_for("the last answers");
    let ended = runtime.block_on(server);
    // It also ends by itself, on an error.
    app.stop(Exit::Quit);
    app.waits_for("the readings");
    admin.stop();
    runtime.shutdown_timeout(Duration::from_secs(5));
    app.waits_for("the store");
    close(admin, &app.settings.data);
    app.waits_for("");
    ended??;
    tracing::info!("stopped");
    Ok(())
}

type Server = tokio::task::JoinHandle<Result<()>>;

/// Starts serving, and listening to the signals that stop.
fn start(
    runtime: &Runtime,
    app: &Arc<App>,
    listener: std::net::TcpListener,
) -> Result<(Server, AdminState)> {
    let listener = {
        let _inside = runtime.enter();
        TcpListener::from_std(listener)?
    };
    // Without them, the catalogue is still served.
    let wanted = app.settings.metrics.as_ref();
    let metrics = wanted
        .filter(|_| app.at_login.is_none())
        .and_then(|wanted| {
            let opened = wanted.open();
            if let Err(error) = &opened {
                tracing::error!("the measurements are not served: {error:#}");
            }
            opened.ok()
        });
    backup::before_opening(&app.settings.data)?;
    let store = Store::open(app.settings.data.join(backup::STORE))?;
    let state = AppState::new(
        store,
        silene_server::Settings {
            hosts: host::names_of_computer(),
            trusted_proxies: app.settings.proxies.clone(),
            metrics_key: metrics.as_ref().map(|(_, key)| key.clone()),
            ..Default::default()
        },
    )?;
    if let Some((listener, _)) = metrics {
        let listener = {
            let _inside = runtime.enter();
            TcpListener::from_std(listener)?
        };
        let (router, app) = (silene_server::metrics_router(state.clone()), app.clone());
        runtime.spawn(async move {
            let stop = async { drop(app.stopped().await) };
            if let Err(error) = silene_server::serve(listener, router, stop).await {
                tracing::error!(%error, "measurements");
            }
        });
    }
    let public = silene_server::public_router(state.clone());
    let host = Host::new(app.clone(), runtime.handle().clone());
    host.plug(public.clone());
    let admin =
        AdminState::new(state, host, &app.settings.data).map_err(|error| anyhow::anyhow!(error))?;
    admin.start()?;
    let private = silene_server::admin::router(admin.clone());
    let server = runtime.spawn(app.clone().serve(listener, private, public));
    runtime.spawn(app.clone().bound_the_end());
    runtime.spawn(app.clone().look_for_updates_daily());
    runtime.spawn(app.clone().tend_data());
    // The public pages cite their own address.
    let (mut address, told) = (app.front.watch(), admin.clone());
    runtime.spawn(async move {
        while address.changed().await.is_ok() {
            let told = told.clone();
            if let Ok(Err(error)) = tokio::task::spawn_blocking(move || told.refresh()).await {
                tracing::error!(%error, "public address");
            }
        }
    });
    let app = app.clone();
    runtime.spawn(async move {
        asked_to_stop().await;
        app.stop(Exit::Quit);
    });
    Ok((server, admin))
}

#[cfg(unix)]
async fn asked_to_stop() {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut terminate), Ok(mut hang_up)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::hangup()),
    ) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
        _ = hang_up.recv() => {}
    }
}

#[cfg(windows)]
async fn asked_to_stop() {
    use tokio::signal::windows::{ctrl_close, ctrl_shutdown};
    let (Ok(mut close), Ok(mut shutdown)) = (ctrl_close(), ctrl_shutdown()) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = close.recv() => {}
        _ = shutdown.recv() => {}
    }
}

/// Closes the files of the store: they can then be replaced, or erased.
/// Windows refuses to touch a file that this program still holds.
fn close(admin: AdminState, data: &Path) {
    admin.close();
    let store = data.join(backup::STORE);
    let end = Instant::now() + Duration::from_secs(5);
    while Store::is_open(&store) {
        if Instant::now() > end {
            tracing::error!("the store is still open");
            debug_assert!(false, "something keeps the store open");
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn update_from_terminal(settings: &Settings, install: bool, undo: bool) -> Result<()> {
    let place = Install::detect()?;
    if undo {
        let lock = quit_running(&settings.data)?;
        let version = update::roll_back(settings, &place)?;
        drop(lock);
        println!(
            "{}",
            say!(
                "Silene {version} est de retour.",
                "Silene {version} is back."
            )
        );
        return Ok(());
    }
    let Some(release) = update::check(settings)? else {
        println!(
            "{}",
            say!(
                "Vous avez la dernière version.",
                "You have the latest version."
            )
        );
        return Ok(());
    };
    let (version, page) = (&release.version, &release.page);
    println!(
        "{}",
        say!(
            "Silene {version} est disponible : {page}",
            "Silene {version} is available: {page}"
        )
    );
    if install {
        let ready = release.download(&settings.data, &place)?;
        let lock = quit_running(&settings.data)?;
        update::apply(settings, &place, &ready)?;
        drop(lock);
        let version = ready.version;
        println!(
            "{}",
            say!(
                "Silene {version} est installé.",
                "Silene {version} is installed."
            )
        );
    }
    Ok(())
}

/// Without a terminal nobody reads an error message: show it as a page.
fn show_failure(error: &anyhow::Error) {
    if stdout().is_terminal() {
        return;
    }
    let failed = say!("Silene s'est arrêté.", "Silene has stopped.");
    notice::show(&format!("{failed}\n\n{error:#}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(line: &str) -> Result<Action> {
        let words = std::iter::once("silene").chain(line.split_whitespace());
        read_command_line(words.map(OsString::from)).map(|command| command.action)
    }

    #[test]
    fn commands_are_understood() {
        assert_eq!(action("").unwrap(), Action::Desktop { background: false });
        assert_eq!(
            action("--background --data x").unwrap(),
            Action::Desktop { background: true }
        );
        assert_eq!(
            action("restore a.zip").unwrap(),
            Action::Restore {
                from: "a.zip".into(),
                origin: Origin::Here,
                publish: false,
            }
        );
        assert_eq!(
            action("online a.example --contact me@a.example --check").unwrap(),
            Action::Online(online::terminal::Wish {
                domain: Some("a.example".into()),
                contact: Some("me@a.example".into()),
                only_check: true,
                ..Default::default()
            })
        );
        assert_eq!(action("serve --version").unwrap(), Action::Version);
        assert_eq!(action("licences").unwrap(), Action::Licences);
    }

    #[test]
    fn a_mistake_is_never_ignored() {
        for line in [
            "sreve",
            "serve now",
            "backup --yes",
            "--port x",
            "restore",
            "-x",
            "online a.example --key k",
            "status --contact me",
        ] {
            assert!(action(line).is_err(), "{line}");
        }
    }
}

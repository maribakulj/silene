//! `silene doctor`: what to read, or to send, when something is wrong.

use std::fs::{self, File};
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use rusqlite::Connection;
use silene_server::admin::Online;

use crate::backup::{STORE, check_store, daily_ones};
use crate::config::{Options, Settings};
use crate::install::Install;
use crate::instance::{Running, create_private_dir};
use crate::online::Ask;
use crate::{VERSION, say};

pub fn run(options: &Options) -> ExitCode {
    let mut healthy = true;
    let mut line = |label: String, result: Result<String>| match result {
        Ok(detail) => println!("[ok] {label}: {detail}"),
        Err(error) => {
            healthy = false;
            println!("[!!] {label}: {error:#}");
        }
    };
    line(
        say!("Version", "Version"),
        Ok(format!(
            "{VERSION}, {} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )),
    );
    line(
        say!("Installation", "Installation"),
        Install::detect().map(|install| match install {
            Install::Windows(folder) => folder.display().to_string(),
            Install::Store => "Microsoft Store".into(),
            Install::Mac(path) | Install::AppImage(path) => path.display().to_string(),
            Install::System => say!("gérée par le système", "managed by the system"),
        }),
    );
    line(say!("Moteur de recherche", "Search engine"), full_text());
    match Settings::load(options) {
        Err(error) => line(say!("Réglages", "Settings"), Err(error)),
        Ok(settings) => {
            line(
                say!("Réglages", "Settings"),
                Ok(settings.config.as_ref().map_or_else(
                    || say!("par défaut", "default"),
                    |path| path.display().to_string(),
                )),
            );
            line(
                say!("Dossier des données", "Data folder"),
                folder(&settings),
            );
            line(say!("Données", "Data"), store(&settings));
            if let Ok(Some(last)) = daily_ones(&settings).map(|mut made| made.pop()) {
                line(
                    say!("Dernière sauvegarde du jour", "Last backup of the day"),
                    Ok(last.display().to_string()),
                );
            }
            let running = Running::read(&settings.data).filter(Running::answers);
            line(
                say!("État", "State"),
                Ok(match &running {
                    Some(running) => {
                        let address = running.local();
                        say!(
                            "fonctionne sur http://{address}",
                            "running on http://{address}"
                        )
                    }
                    None => say!("arrêté", "stopped"),
                }),
            );
            if let Some(address) = running.and_then(|running| public_address(&running)) {
                line(say!("Adresse publique", "Public address"), address);
            }
        }
    }
    if healthy {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `None` when Silene serves none by itself.
fn public_address(running: &Running) -> Option<Result<String>> {
    let online: Online = running.ask_online(&Ask::State).ok()?.ok()?;
    match (online.trouble, online.domain) {
        (Some(trouble), _) => Some(Err(anyhow!("{} {}", trouble.text, trouble.remedy))),
        (None, domain) => domain.map(|name| Ok(format!("https://{name}"))),
    }
}

fn full_text() -> Result<String> {
    Connection::open_in_memory()?.execute_batch("CREATE VIRTUAL TABLE t USING fts5(v)")?;
    Ok(format!("SQLite {}, FTS5", rusqlite::version()))
}

fn folder(settings: &Settings) -> Result<String> {
    let data = &settings.data;
    create_private_dir(data)?;
    let probe = data.join(".silene-doctor");
    // Not through a link left there: root may be asking.
    fs::remove_file(&probe).ok();
    File::create_new(&probe).map_err(|error| anyhow!("{}: {error}", data.display()))?;
    fs::remove_file(&probe)?;
    let (path, free) = (data.display(), fs4::available_space(data)? / 1_000_000);
    Ok(say!("{path}, {free} Mo libres", "{path}, {free} MB free"))
}

fn store(settings: &Settings) -> Result<String> {
    let path = settings.data.join(STORE);
    if !path.exists() {
        return Ok(say!("aucune pour l'instant", "none yet"));
    }
    check_store(&path)?;
    let size = fs::metadata(&path)?.len() / 1_000_000;
    Ok(say!("saines, {size} Mo", "sound, {size} MB"))
}

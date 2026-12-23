//! The program itself, started and used the way a person or a script does.
#![allow(clippy::unwrap_used)]

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::{CONTENT_TYPE, COOKIE, HOST, LOCATION, ORIGIN, SET_COOKIE};

const FORM: &str = "application/x-www-form-urlencoded";

struct Silene {
    process: Child,
    data: PathBuf,
}

fn command(data: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_silene"));
    command
        .args(arguments)
        .env("SILENE_DATA", data)
        .env("SILENE_LANGUAGE", "en")
        // Nor the real session.
        .env("HOME", data)
        .env("XDG_CONFIG_HOME", data)
        // Never the real browser of whoever runs the tests.
        .env("SILENE_BROWSER", env!("CARGO_BIN_EXE_silene"));
    command
}

fn output(data: &Path, arguments: &[&str]) -> (bool, String) {
    let output = command(data, arguments).output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(text).unwrap())
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl Silene {
    fn start(data: &Path, arguments: &[&str]) -> Self {
        Self::run(command(data, arguments).stdout(Stdio::null()), data)
    }

    fn run(command: &mut Command, data: &Path) -> Self {
        let silene = Self {
            process: command.spawn().unwrap(),
            data: data.into(),
        };
        wait_for("Silene answers", || output(data, &["status"]).0);
        silene
    }

    /// The one-time address, and the address of the page.
    fn link(&self) -> (String, String) {
        let (ok, link) = output(&self.data, &["open", "--print"]);
        assert!(ok, "{link}");
        let link = link.trim().to_owned();
        let page = link.split_once("enter?").unwrap().0.to_owned();
        (link, page)
    }

    /// Follows a new link, and returns the cookie and the page.
    fn session(&self) -> (String, String) {
        let (link, page) = self.link();
        let answer = get(&link).send().unwrap();
        (cookie(&answer), page)
    }

    /// Sends a form of the private pages, with the proof that it is theirs.
    fn post(&self, (cookie, page): &(String, String), path: &str, form: &str) -> Response {
        let shown = get(&format!("{page}admin/language")).header(COOKIE, cookie);
        let shown = shown.send().unwrap().text().unwrap();
        let proof = shown.split("name=\"proof\" value=\"").nth(1).unwrap();
        let proof = proof.split('"').next().unwrap();
        client()
            .post(format!("{page}admin/{path}"))
            .header(COOKIE, cookie)
            .header(CONTENT_TYPE, FORM)
            .body(format!("proof={proof}&{form}"))
            .send()
            .unwrap()
    }

    /// Ends well, and soon: a failure may show a window that waits for a click.
    fn ended(&mut self) -> bool {
        let end = Instant::now() + Duration::from_secs(60);
        while Instant::now() < end {
            if let Some(status) = self.process.try_wait().unwrap() {
                return status.success();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    fn quit(mut self) {
        let (ok, text) = output(&self.data, &["quit"]);
        assert!(ok, "{text}");
        assert!(self.ended());
    }
}

impl Drop for Silene {
    fn drop(&mut self) {
        self.process.kill().ok();
        self.process.wait().ok();
    }
}

fn client() -> Client {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

fn get(url: &str) -> reqwest::blocking::RequestBuilder {
    client().get(url)
}

fn cookie(answer: &Response) -> String {
    let cookie = answer.headers()[SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("HttpOnly; SameSite=Lax"));
    cookie.split(';').next().unwrap().to_owned()
}

#[test]
fn the_page_opens_with_a_link_that_works_once() {
    let data = tempfile::tempdir().unwrap();
    let silene = Silene::start(data.path(), &["serve", "--port", "0"]);
    let (link, page) = silene.link();

    let private = format!("{page}admin/language");
    let closed = get(&private).send().unwrap();
    assert_eq!(closed.status(), StatusCode::UNAUTHORIZED);
    assert!(!closed.text().unwrap().contains("proof"));
    // Nothing is published yet, and that is all a visitor learns.
    let public = get(&page).send().unwrap();
    assert_eq!(public.status(), StatusCode::SERVICE_UNAVAILABLE);

    let entered = get(&link).send().unwrap();
    assert_eq!(entered.status(), StatusCode::SEE_OTHER);
    assert_eq!(entered.headers()[LOCATION], "/admin");
    let cookie = cookie(&entered);
    let open = get(&private).header(COOKIE, &cookie).send().unwrap();
    assert_eq!(open.status(), StatusCode::OK);
    assert!(open.text().unwrap().contains("proof"));

    assert_eq!(get(&link).send().unwrap().status(), StatusCode::FORBIDDEN);
    silene.quit();
}

#[test]
fn the_measurements_have_their_own_address_and_their_own_key() {
    let free = || {
        let port = TcpListener::bind("127.0.0.1:0").unwrap();
        port.local_addr().unwrap().to_string()
    };
    let data = tempfile::tempdir().unwrap();
    let (address, key) = (free(), "0123456789abcdef");
    let write = |text: String| std::fs::write(data.path().join("config.toml"), text).unwrap();
    std::fs::write(data.path().join("key"), format!("{key}\n")).unwrap();
    let file = data.path().join("key");
    write(format!(
        "metrics = {address:?}\nmetrics_key_file = {file:?}"
    ));
    let ask = |base: &str, key: &str| {
        let asked = get(&format!("{base}metrics")).bearer_auth(key).send();
        asked.map(|answer| answer.status().as_u16())
    };
    let here = format!("http://{address}/");

    let silene = Silene::start(data.path(), &["serve", "--port", "0"]);
    let page = silene.link().1;
    assert_eq!(ask(&here, key).unwrap(), 200);
    assert_eq!(ask(&here, "another-key-as-long").unwrap(), 404);
    assert_eq!(get(&here).send().unwrap().status(), StatusCode::NOT_FOUND);
    assert_ne!(ask(&page, key).unwrap(), 200);
    silene.quit();

    // Its port refused, or on a desktop, the catalogue is served without it.
    let taken = TcpListener::bind(&address).unwrap();
    let silene = Silene::start(data.path(), &["serve", "--port", "0"]);
    silene.quit();
    let logs = std::fs::read_dir(data.path().join("logs")).unwrap();
    let said = logs.map(|log| std::fs::read_to_string(log.unwrap().path()).unwrap());
    assert!(
        said.collect::<String>()
            .contains("the measurements are not served")
    );
    drop(taken);
    let silene = Silene::start(data.path(), &["--background", "--port", "0"]);
    assert!(ask(&here, key).is_err());
    silene.quit();
}

/// On a server, whoever runs the catalogue cannot make a code.
#[test]
fn a_browser_keeps_its_access_to_a_server_until_it_is_taken_away() {
    let data = tempfile::tempdir().unwrap();
    // The cookie bears the name of the port.
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port().to_string();
    drop(free);
    let serve = ["serve", "--port", &port];
    let silene = Silene::start(data.path(), &serve);
    let (session, page) = silene.session();
    let upkeep = format!("{page}admin/maintenance");
    let show = |cookie: &str| get(&upkeep).header(COOKIE, cookie).send().unwrap();
    assert_eq!(show("").status(), StatusCode::UNAUTHORIZED);
    let text = show("").text().unwrap();
    assert!(text.contains("silene open --print") && !text.contains("applications menu"));

    let with_code = (session.clone(), page.clone());
    let kept = silene.post(&with_code, "browsers/keep", "name=Reception");
    let kept = kept.headers()[SET_COOKIE].to_str().unwrap().to_owned();
    assert!(kept.contains("Max-Age=7776000; HttpOnly; SameSite=Strict"));
    let kept = kept.split(';').next().unwrap().to_owned();
    // Its access is now the one that can be taken away.
    assert_eq!(show(&session).status(), StatusCode::UNAUTHORIZED);
    assert!(show(&kept).text().unwrap().contains("Reception"));
    let secret = kept.split_once('=').unwrap().1;
    silene.quit();
    for file in ["browsers.json", "logs"] {
        let path = data.path().join(file);
        let files = match std::fs::read_dir(&path) {
            Ok(inside) => inside.map(|file| file.unwrap().path()).collect(),
            Err(_) => vec![path],
        };
        for file in files {
            assert!(!std::fs::read_to_string(file).unwrap().contains(secret));
        }
    }

    let silene = Silene::start(data.path(), &serve);
    assert_eq!(show(&kept).status(), StatusCode::OK);
    let (other, _) = silene.session();
    silene.post(&(kept.clone(), page.clone()), "browsers/forget", "all=1");
    for cookie in [&kept, &other] {
        assert_eq!(show(cookie).status(), StatusCode::UNAUTHORIZED);
    }
    silene.quit();
}

/// A program opened from the Finder may have 256 files open.
#[cfg(unix)]
#[test]
fn many_visitors_at_once_are_answered() {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    use std::io::{Read, Write};
    // This test holds the other end of each connection.
    let limit = getrlimit(Resource::Nofile);
    let raised = Rlimit {
        current: Some(limit.maximum.map_or(4096, |most| most.min(4096))),
        ..limit
    };
    setrlimit(Resource::Nofile, raised).unwrap();

    let data = tempfile::tempdir().unwrap();
    let ours = command(data.path(), &["serve", "--port", "0"]);
    let mut limited = Command::new("sh");
    limited
        .args(["-c", "ulimit -Sn 256 && exec \"$0\" serve --port 0"])
        .arg(ours.get_program())
        .stdout(Stdio::null());
    limited.envs(
        ours.get_envs()
            .filter_map(|(name, value)| Some((name, value?))),
    );
    let silene = Silene::run(&mut limited, data.path());

    let (_, page) = silene.link();
    let address = page.trim_start_matches("http://").trim_end_matches('/');
    let visitors: Vec<_> = (0..400)
        .map(|_| {
            let mut visitor = std::net::TcpStream::connect(address).unwrap();
            visitor
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            write!(visitor, "GET /healthz HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
            visitor
        })
        .collect();
    for mut visitor in &visitors {
        let mut start = [0; 12];
        visitor.read_exact(&mut start).unwrap();
        assert_eq!(&start, b"HTTP/1.1 200");
    }
    silene.session();
    drop(visitors);
    silene.quit();
}

#[test]
fn a_backup_downloaded_from_the_page_can_be_restored() {
    let data = tempfile::tempdir().unwrap();
    let silene = Silene::start(data.path(), &["serve", "--port", "0"]);
    let session = silene.session();
    let changed = silene.post(&session, "language", "language=fr");
    assert_eq!(changed.status(), StatusCode::SEE_OTHER);
    let archive = silene.post(&session, "backup", "");
    assert_eq!(archive.status(), StatusCode::OK);
    let archive = archive.bytes().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let file = elsewhere.path().join("backup.zip");
    std::fs::write(&file, archive).unwrap();

    let restore = ["restore", file.to_str().unwrap()];
    let (ok, text) = output(data.path(), &restore);
    assert!(!ok && text.contains("quit it first"), "{text}");
    silene.quit();

    let other = tempfile::tempdir().unwrap();
    let (ok, text) = output(other.path(), &restore);
    assert!(ok, "{text}");
    assert!(other.path().join("silene.sqlite").exists());
    assert!(
        !other.path().join("preferences.toml").exists(),
        "a setting of the first computer"
    );
}

#[test]
fn another_page_of_this_computer_cannot_act() {
    let data = tempfile::tempdir().unwrap();
    let silene = Silene::start(data.path(), &["serve", "--port", "0"]);
    let (cookie, page) = silene.session();
    let check = client()
        .post(format!("{page}admin/language"))
        .header(COOKIE, &cookie)
        .header(ORIGIN, "http://127.0.0.1:1")
        .header(CONTENT_TYPE, FORM)
        .body("language=fr")
        .send()
        .unwrap();
    assert_eq!(check.status(), StatusCode::FORBIDDEN);
    // A name that another site points at this server.
    let public = |host: &str| get(&page).header(HOST, host).send().unwrap().status();
    assert_eq!(public("example.org"), StatusCode::MISDIRECTED_REQUEST);
    assert_eq!(public("localhost"), StatusCode::SERVICE_UNAVAILABLE);
    let quit = client().post(format!("{page}local/quit")).send().unwrap();
    assert_eq!(quit.status(), StatusCode::UNAUTHORIZED);
    silene.quit();
}

#[test]
fn the_desktop_runs_once_on_loopback_even_when_its_port_is_taken() {
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let data = tempfile::tempdir().unwrap();
    let silene = Silene::start(data.path(), &["--background", "--port", &port]);
    let (_, page) = silene.link();
    assert!(
        page.starts_with("http://127.0.0.1:") && !page.contains(&port),
        "{page}"
    );

    // A name that another site points at this computer.
    let answer = get(&page).header(HOST, "example.org").send().unwrap();
    assert_eq!(answer.status(), StatusCode::MISDIRECTED_REQUEST);

    let session = silene.session();
    let upkeep = get(&format!("{page}admin/maintenance")).header(COOKIE, &session.0);
    let upkeep = upkeep
        .send()
        .unwrap()
        .text()
        .unwrap()
        .replace("&#x2f;", "/");
    // The icon is enough: no browser keeps an access here.
    assert!(!upkeep.contains("/admin/browsers"));
    let refused = silene.post(&session, "browsers/keep", "name=here");
    assert!(refused.headers().get(SET_COOKIE).is_none());
    // No key was made yet: new versions are not looked for.
    assert!(!upkeep.contains("/admin/update/"));
    assert!(upkeep.contains("https://github.com/maribakulj/silene-r/releases\""));

    // The second launch hands over and ends.
    let (ok, text) = output(data.path(), &["--background"]);
    assert!(ok, "{text}");
    assert_eq!(silene.link().1, page);
    silene.quit();
}

#[test]
fn erasing_asks_for_a_word_then_leaves_nothing() {
    let parent = tempfile::tempdir().unwrap();
    let data = parent.path().join("silene");
    let mut silene = Silene::start(&data, &["--background", "--port", "0"]);
    let session = silene.session();
    let erase = |word: &str| {
        let answer = silene.post(&session, "erase", &format!("word={word}"));
        answer.status()
    };
    assert_eq!(erase("yes"), StatusCode::BAD_REQUEST);
    assert!(data.exists());
    assert_eq!(erase("erase"), StatusCode::OK);
    assert!(silene.ended());
    assert!(!data.exists());
}

#[test]
fn doctor_finds_what_is_wrong() {
    let data = tempfile::tempdir().unwrap();
    let (ok, text) = output(data.path(), &["doctor"]);
    assert!(ok && text.contains("FTS5"), "{text}");
    std::fs::write(data.path().join("config.toml"), "prot = 80").unwrap();
    let (ok, text) = output(data.path(), &["doctor"]);
    assert!(!ok && text.contains("unknown setting: prot"), "{text}");
}

/// Without its data, Silene that starts with the session is only a nuisance.
#[test]
#[cfg(target_os = "linux")]
fn everything_is_erased_even_if_it_still_starts_with_the_session() {
    let folder = tempfile::tempdir().unwrap();
    let data = folder.path().join("data");
    Silene::start(&data, &["serve", "--port", "0"]).quit();
    // A file that cannot be removed.
    let ours = folder.path().join("autostart/silene.desktop/x");
    std::fs::create_dir_all(ours).unwrap();
    let told = command(&data, &["uninstall-data", "--yes"])
        .env("XDG_CONFIG_HOME", folder.path())
        .output()
        .unwrap();
    assert!(!data.exists(), "{told:?}");
    assert!(!told.status.success());
    let text = String::from_utf8(told.stderr).unwrap();
    assert!(text.contains("Everything was erased"), "{text}");
}

/// As the version before this one left it.
fn older(data: &Path) -> i64 {
    let path = data.join("silene.sqlite");
    drop(silene_store::Store::open(&path).unwrap());
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("ALTER TABLE hidden DROP COLUMN met")
        .unwrap();
    db.pragma_update(None, "user_version", form(&path) - 1)
        .unwrap();
    form(&path)
}

fn form(store: &Path) -> i64 {
    let db = rusqlite::Connection::open(store).unwrap();
    db.query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

fn before_update(data: &Path) -> Vec<PathBuf> {
    let kept = std::fs::read_dir(data.join("backups"))
        .into_iter()
        .flatten();
    kept.map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains("silene-before-update-"))
        .collect()
}

#[test]
fn a_version_installed_by_hand_keeps_the_data_as_they_were() {
    let data = tempfile::tempdir().unwrap();
    let store = data.path().join("silene.sqlite");
    let was = older(data.path());
    for _ in 0..2 {
        Silene::start(data.path(), &["serve", "--port", "0"]).quit();
        assert_eq!(before_update(data.path()).len(), 1);
    }
    assert_eq!(form(&store), was + 1);

    let backup = &before_update(data.path())[0];
    let mut archive = zip::ZipArchive::new(std::fs::File::open(backup).unwrap()).unwrap();
    let kept = data.path().join("kept.sqlite");
    let mut out = std::fs::File::create(&kept).unwrap();
    std::io::copy(&mut archive.by_name("silene.sqlite").unwrap(), &mut out).unwrap();
    assert_eq!(form(&kept), was);
    // The version that wrote them has a smaller number than this one.
    let told = std::io::read_to_string(archive.by_name("silene-backup.json").unwrap()).unwrap();
    assert!(told.contains(r#""version":"0.0.0""#), "{told}");
}

#[test]
fn data_that_cannot_be_kept_first_do_not_change() {
    let data = tempfile::tempdir().unwrap();
    let was = older(data.path());
    std::fs::write(data.path().join("backups"), "in the way").unwrap();
    let mut silene = Silene {
        process: command(data.path(), &["serve", "--port", "0"])
            .spawn()
            .unwrap(),
        data: data.path().into(),
    };
    wait_for("it gives up", || {
        silene.process.try_wait().unwrap().is_some()
    });
    assert_eq!(form(&data.path().join("silene.sqlite")), was);
}

/// Root runs it on a server, in a folder that the service writes in.
#[cfg(unix)]
#[test]
fn doctor_writes_through_no_link() {
    let data = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(elsewhere.path(), "kept").unwrap();
    let trap = data.path().join(".silene-doctor");
    std::os::unix::fs::symlink(elsewhere.path(), &trap).unwrap();
    let (ok, text) = output(data.path(), &["doctor"]);
    assert_eq!(std::fs::read(elsewhere.path()).unwrap(), b"kept");
    assert!(ok && !trap.exists(), "{text}");
}

#[test]
fn logs_hold_no_secret_and_no_path() {
    let data = tempfile::tempdir().unwrap();
    let silene = Silene::start(data.path(), &["serve", "--port", "0"]);
    let (link, _) = silene.link();
    get(&link).send().unwrap();
    silene.quit();
    let log: String = std::fs::read_dir(data.path().join("logs"))
        .unwrap()
        .map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap())
        .collect();
    assert!(log.contains("session opened"));
    assert!(!log.contains(link.split_once("code=").unwrap().1));
    assert!(!log.contains(data.path().to_str().unwrap()));
}

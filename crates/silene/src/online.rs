//! The public address: Silene listens on ports 80 and 443 for a name the
//! institution gave it, with a certificate it asked for or was handed.
//!
//! Port 80 only answers the authority and sends visitors to port 443.

mod certificate;
mod domain;
mod order;
pub mod terminal;

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use axum::Router;
use axum::extract::{Path as Segment, State};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use serde::{Deserialize, Serialize};
use silene_server::admin::{Authority, DomainReport, Finding, Online, OnlineState};
use socket2::{Domain, Socket, Type};
use tokio::net::TcpListener;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;

use crate::backup::create_private_file;
use crate::config::OnlineSettings;
use crate::instance::create_private_dir;
use crate::say;
use certificate::{Certificate, Shown};
use domain::cannot_listen;

/// In the data folder, and in no backup: it belongs to this computer.
pub const FOLDER: &str = "tls";
const ABOUT: &str = "about.json";
const CHAIN: &str = "certificate.pem";
const KEY: &str = "key.pem";
const ACCOUNT: &str = "account.json";
/// Browsers then refuse to come back without encryption, for a month.
const ONLY_ENCRYPTED: &str = "max-age=2592000";
const HOUR: Duration = Duration::from_secs(60 * 60);
const LOOK_AGAIN: Duration = Duration::from_secs(12 * 60 * 60);
/// Another program may leave the port free, or the network come late.
const TRY_AGAIN: Duration = Duration::from_secs(60);
/// For the whole conversation with the authority, which may stop answering.
const CONVERSATION: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 5 * 60 });

/// What is asked for again at each renewal.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct About {
    domain: String,
    contact: Option<String>,
    /// Given by the institution, which renews it.
    own: bool,
}

/// What the command line asks of the Silene that runs.
#[derive(Debug, Serialize, Deserialize)]
pub enum Ask {
    State,
    Check(String),
    Authority,
    Letter(String),
    Obtain {
        domain: String,
        contact: Option<String>,
        agreed: bool,
    },
    Use {
        domain: String,
        chain: String,
        key: String,
    },
    Leave,
}

pub struct Front {
    /// In the data folder.
    folder: PathBuf,
    settings: OnlineSettings,
    state: watch::Sender<Online>,
    doors: Mutex<Doors>,
    shown: Arc<Shown>,
    /// What Silene must answer on port 80, by the end of the address.
    answers: Answers,
    /// What the public address shows, once it is known.
    router: Mutex<Option<Router>>,
    /// The certificate changed: the next renewal is another one.
    changed: Notify,
    /// How often a person decided. What the authority answers to what was
    /// decided before no longer counts.
    decided: Mutex<u64>,
}

type Answers = Arc<Mutex<HashMap<String, String>>>;

#[derive(Default)]
struct Doors {
    plain: Option<Door>,
    secure: Option<Door>,
}

/// A port on which Silene listens. Dropping it closes it, and lets the answers
/// under way end.
struct Door {
    close: CancellationToken,
    ended: JoinHandle<std::io::Result<()>>,
}

impl Drop for Door {
    fn drop(&mut self) {
        self.close.cancel();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn address(state: &Online, port: u16) -> Option<String> {
    // Also while another name is asked for.
    let name = state.domain.as_ref().filter(|_| state.ends.is_some())?;
    Some(match port {
        443 => format!("https://{name}"),
        port => format!("https://{name}:{port}"),
    })
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs().cast_signed())
}

/// So many seconds, five at least.
fn seconds(count: i64) -> Duration {
    Duration::from_secs(u64::try_from(count).unwrap_or(0).max(5))
}

fn finding(code: &str, blocks: bool, text: String, remedy: String) -> Finding {
    Finding {
        code: code.to_owned(),
        blocks,
        text,
        remedy,
    }
}

impl Front {
    pub fn new(data: &Path, settings: &OnlineSettings) -> Arc<Self> {
        Arc::new(Self {
            folder: data.join(FOLDER),
            settings: settings.clone(),
            state: watch::Sender::new(Online::default()),
            doors: Mutex::default(),
            shown: Arc::default(),
            answers: Answers::default(),
            router: Mutex::default(),
            changed: Notify::new(),
            decided: Mutex::default(),
        })
    }

    pub fn state(&self) -> Online {
        self.state.borrow().clone()
    }

    pub fn watch(&self) -> watch::Receiver<Online> {
        self.state.subscribe()
    }

    /// `https://catalogue.example.org`, once it answers.
    pub fn url(&self) -> Option<String> {
        address(&self.state.borrow(), self.settings.https_port)
    }

    fn trouble(&self, trouble: Option<Finding>) {
        self.state.send_modify(|state| state.trouble = trouble);
    }

    /// Shows `router` at the public address when there is one, and keeps its
    /// certificate valid, until `stop`.
    pub async fn run(&self, router: Router, stop: impl Future) {
        *lock(&self.router) = Some(router);
        let mut stop = std::pin::pin!(stop);
        loop {
            if self.state().state == OnlineState::Off
                && let Err(trouble) = self.resume()
            {
                tracing::error!(code = trouble.code, "the public address does not answer");
                self.trouble(Some(trouble));
            }
            tokio::select! {
                _ = &mut stop => break,
                () = self.changed.notified() => {}
                () = tokio::time::sleep(self.until_next_look()) => tokio::select! {
                    _ = &mut stop => break,
                    () = self.keep_valid() => {}
                },
            }
        }
        let doors = std::mem::take(&mut *lock(&self.doors));
        let mut doors: Vec<Door> = [doors.plain, doors.secure].into_iter().flatten().collect();
        for door in &doors {
            door.close.cancel();
        }
        for door in &mut doors {
            (&mut door.ended).await.ok();
        }
        // It holds the store, which must close before the program ends.
        *lock(&self.router) = None;
    }

    fn about(&self) -> Option<About> {
        let about = fs::read(self.folder.join(ABOUT)).ok()?;
        serde_json::from_slice(&about).ok()
    }

    /// The address of the last time, if any. Its certificate may have ended
    /// since: it is then renewed at once.
    fn resume(&self) -> Result<(), Finding> {
        let Some(about) = self.about() else {
            return Ok(());
        };
        let read = || {
            let chain = fs::read(self.folder.join(CHAIN))?;
            Certificate::read(&about.domain, &chain, &fs::read(self.folder.join(KEY))?)
        };
        self.show(&about, read().map_err(|error| not_usable(&error))?)
    }

    /// Opens the doors and puts a certificate in force.
    fn show(&self, about: &About, certificate: Certificate) -> Result<(), Finding> {
        self.open_plain()
            .map_err(|error| cannot_listen(self.settings.http_port, &error))?;
        self.open_secure()
            .map_err(|error| cannot_listen(self.settings.https_port, &error))?;
        let ends = certificate.ends;
        self.shown.set(certificate);
        self.state.send_replace(Online {
            state: OnlineState::On,
            domain: Some(about.domain.clone()),
            ends: Some(ends),
            own_certificate: about.own,
            trouble: None,
        });
        Ok(())
    }

    /// Port 80, for the authority and for those who type no `https://`.
    fn open_plain(&self) -> Result<()> {
        let mut doors = lock(&self.doors);
        if doors.plain.is_some() {
            return Ok(());
        }
        let listener = listen(self.settings.http_port)?;
        let plain = Plain {
            answers: self.answers.clone(),
            state: self.watch(),
            https_port: self.settings.https_port,
        };
        let router = Router::new()
            .route("/.well-known/acme-challenge/{token}", get(answer))
            .route("/.well-known/silene/{token}", get(answer))
            .fallback(to_https)
            .with_state(plain);
        let close = CancellationToken::new();
        let closed = close.clone().cancelled_owned();
        doors.plain = Some(Door {
            close,
            ended: tokio::spawn(silene_server::serve(listener, router, closed)),
        });
        Ok(())
    }

    fn open_secure(&self) -> Result<()> {
        let mut doors = lock(&self.doors);
        if doors.secure.is_some() {
            return Ok(());
        }
        let router = lock(&self.router).clone().context("not ready")?;
        let router = router.layer(axum::middleware::map_response(
            |mut response: Response| async {
                response.headers_mut().insert(
                    header::STRICT_TRANSPORT_SECURITY,
                    HeaderValue::from_static(ONLY_ENCRYPTED),
                );
                response
            },
        ));
        let listener = listen(self.settings.https_port)?;
        let tls = TlsAcceptor::from(self.shown.config()?);
        let close = CancellationToken::new();
        let closed = close.clone().cancelled_owned();
        doors.secure = Some(Door {
            close,
            ended: tokio::spawn(async move {
                silene_server::serve_over(listener, router, closed, |stream| tls.accept(stream))
                    .await
            }),
        });
        Ok(())
    }

    /// Where a name leads. Port 80 is open while it looks.
    pub async fn check(&self, name: &str) -> DomainReport {
        let report = domain::check(self, name).await;
        self.close_if_off();
        report
    }

    fn close_if_off(&self) {
        if self.state().state == OnlineState::Off {
            *lock(&self.doors) = Doors::default();
        }
    }

    pub async fn authority(&self) -> Result<Authority, Finding> {
        order::authority(&self.settings)
            .await
            .map_err(order::unreachable)
    }

    /// Asks for a certificate. What is returned ends once the address answers,
    /// or with the reason why it does not; `state` says the same.
    pub fn obtain(
        self: Arc<Self>,
        name: &str,
        contact: Option<String>,
        agreed: bool,
    ) -> Result<impl Future<Output = Result<(), Finding>> + use<>, Finding> {
        let domain = domain::normal(name)?;
        if !agreed {
            return Err(finding(
                "terms_not_agreed",
                true,
                say!(
                    "Le certificat demande d'accepter les conditions de l'autorité.",
                    "The certificate requires agreeing to the terms of the authority."
                ),
                say!(
                    "Lisez-les, puis acceptez-les ou renoncez.",
                    "Read them, then agree or give up."
                ),
            ));
        }
        let decided = *lock(&self.decided);
        let before = self.state();
        if before.state == OnlineState::Asking {
            return Err(finding(
                "already_asking",
                true,
                say!("Une demande est en cours.", "A request is under way."),
                say!("Attendez sa réponse.", "Wait for its answer."),
            ));
        }
        self.state.send_modify(|state| {
            state.state = OnlineState::Asking;
            state.trouble = None;
        });
        Ok(async move {
            let about = About {
                domain,
                contact,
                own: false,
            };
            let asked = self.check_then_ask(&about, decided).await;
            if let Err(trouble) = &asked {
                tracing::warn!(code = trouble.code, "no certificate");
                let Ok(_still) = self.still(decided) else {
                    return asked;
                };
                self.state.send_replace(Online {
                    trouble: Some(trouble.clone()),
                    ..before
                });
                self.close_if_off();
            }
            asked
        })
    }

    /// Nothing else can be decided while what it returns is held.
    fn still(&self, decided: u64) -> Result<MutexGuard<'_, u64>, Finding> {
        let last = lock(&self.decided);
        if *last == decided {
            return Ok(last);
        }
        Err(finding(
            "decided_otherwise",
            true,
            say!(
                "Quelqu'un a retiré ou changé l'adresse entre-temps.",
                "Someone removed or changed the address meanwhile."
            ),
            say!(
                "Recommencez si vous la voulez toujours.",
                "Start again if you still want it."
            ),
        ))
    }

    async fn check_then_ask(&self, about: &About, decided: u64) -> Result<(), Finding> {
        let report = domain::check(self, &about.domain).await;
        match report.findings.into_iter().find(|finding| finding.blocks) {
            Some(blocking) => Err(blocking),
            None => self.ask(about, decided).await,
        }
    }

    async fn ask(&self, about: &About, decided: u64) -> Result<(), Finding> {
        drop(self.still(decided)?);
        let asked = order::certificate(&self.settings, &self.folder, about, &self.answers);
        let (chain, key) = tokio::time::timeout(CONVERSATION, asked)
            .await
            .unwrap_or_else(|ended| Err(order::unreachable(ended.into())))?;
        let _still = self.still(decided)?;
        self.take(about, chain.as_bytes(), key.as_bytes())
    }

    /// Shown first: what cannot be shown is not kept.
    fn take(&self, about: &About, chain: &[u8], key: &[u8]) -> Result<(), Finding> {
        let certificate = Certificate::read(&about.domain, chain, key)
            .and_then(Certificate::still_valid)
            .map_err(|error| not_usable(&error))?;
        self.show(about, certificate)?;
        let keep = || {
            create_private_dir(&self.folder)?;
            write_private(&self.folder.join(CHAIN), chain)?;
            write_private(&self.folder.join(KEY), key)?;
            write_private(&self.folder.join(ABOUT), &serde_json::to_vec(about)?)
        };
        self.changed.notify_one();
        keep().map_err(|error| {
            finding(
                "not_kept",
                true,
                say!(
                    "Le certificat n'a pas pu être gardé : {error:#}.",
                    "The certificate could not be kept: {error:#}."
                ),
                say!(
                    "Faites de la place sur le disque, puis recommencez.",
                    "Make room on the disk, then try again."
                ),
            )
        })
    }

    pub fn use_certificate(&self, name: &str, chain: &[u8], key: &[u8]) -> Result<(), Finding> {
        let about = About {
            domain: domain::normal(name)?,
            contact: None,
            own: true,
        };
        let mut decided = lock(&self.decided);
        self.take(&about, chain, key)
            .inspect(|()| *decided += 1)
            .inspect_err(|_| self.close_if_off())
    }

    pub fn leave(&self) -> Result<()> {
        let mut decided = lock(&self.decided);
        *decided += 1;
        match fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        self.state.send_replace(Online::default());
        self.close_if_off();
        self.changed.notify_one();
        Ok(())
    }

    pub fn letter(&self, name: &str) -> String {
        domain::letter(name, &self.settings.authority)
    }

    /// At two thirds of the life of the certificate, whatever that life is. A
    /// failure is tried again while there is time, then every hour.
    fn until_next_look(&self) -> Duration {
        let state = self.state();
        let Some(ends) = state.ends else {
            let waits = self.folder.join(ABOUT).exists();
            return if waits { TRY_AGAIN } else { LOOK_AGAIN };
        };
        let left = ends - now();
        let Some(trouble) = &state.trouble else {
            return seconds(self.shown.renewal() - now()).min(LOOK_AGAIN);
        };
        if left > 0 {
            return seconds(left / 10).min(LOOK_AGAIN);
        }
        // Too late, and an authority stops listening to whoever fails too often.
        if trouble.code == "authority_unreachable" {
            return TRY_AGAIN;
        }
        seconds(-left / 10).min(HOUR)
    }

    async fn keep_valid(&self) {
        let decided = *lock(&self.decided);
        let Some(about) = self.about() else {
            return;
        };
        if self.state().state != OnlineState::On || now() < self.shown.renewal() {
            return;
        }
        if about.own {
            self.trouble(Some(finding(
                "certificate_ends",
                false,
                say!(
                    "Le certificat de votre établissement se termine bientôt.",
                    "The certificate of your institution ends soon."
                ),
                say!(
                    "Demandez le suivant à votre service informatique, puis donnez-le à Silene.",
                    "Ask your IT department for the next one, then give it to Silene."
                ),
            )));
            return;
        }
        match self.ask(&about, decided).await {
            Ok(()) => tracing::info!("certificate renewed"),
            Err(trouble) => {
                tracing::error!(code = trouble.code, "the certificate was not renewed");
                if let Ok(_still) = self.still(decided) {
                    self.trouble(Some(trouble));
                }
            }
        }
    }

    /// Answers the command line, in JSON.
    pub async fn answer(self: Arc<Self>, ask: Ask) -> Result<serde_json::Value, Finding> {
        let as_finding =
            |error: anyhow::Error| finding("failed", true, format!("{error:#}"), String::new());
        let value = match ask {
            Ask::State => serde_json::to_value(self.state()),
            Ask::Check(name) => serde_json::to_value(self.check(&name).await),
            Ask::Authority => serde_json::to_value(self.authority().await?),
            Ask::Letter(name) => Ok(self.letter(&name).into()),
            Ask::Obtain {
                domain,
                contact,
                agreed,
            } => {
                self.clone().obtain(&domain, contact, agreed)?.await?;
                serde_json::to_value(self.state())
            }
            Ask::Use { domain, chain, key } => {
                self.use_certificate(&domain, chain.as_bytes(), key.as_bytes())?;
                serde_json::to_value(self.state())
            }
            Ask::Leave => {
                self.leave().map_err(as_finding)?;
                serde_json::to_value(self.state())
            }
        };
        value.map_err(|error| as_finding(error.into()))
    }
}

fn not_usable(error: &anyhow::Error) -> Finding {
    finding(
        "certificate_not_usable",
        true,
        say!(
            "Ce certificat ne peut pas servir : {error:#}.",
            "This certificate cannot be used: {error:#}."
        ),
        say!(
            "Il faut, au format PEM, le certificat suivi de ceux de son autorité, et la clé sans mot de passe.",
            "Give, in PEM, the certificate followed by those of its authority, and the key without a password."
        ),
    )
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let beside = path.with_extension("new");
    fs::remove_file(&beside).ok();
    let mut file = create_private_file(&beside)?;
    std::io::Write::write_all(&mut file, bytes)?;
    file.sync_all()?;
    fs::rename(&beside, path)?;
    Ok(())
}

/// IPv6 and IPv4 together, or IPv4 alone where there is nothing else.
fn listen(port: u16) -> Result<TcpListener> {
    let both = || {
        let socket = Socket::new(Domain::IPV6, Type::STREAM, None)?;
        socket.set_only_v6(false)?;
        #[cfg(unix)]
        socket.set_reuse_address(true)?;
        socket.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)).into())?;
        socket.listen(1024)?;
        Ok(std::net::TcpListener::from(socket))
    };
    let listener = both().or_else(|error: std::io::Error| match error.kind() {
        ErrorKind::AddrInUse | ErrorKind::PermissionDenied => Err(error),
        _ => std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)),
    });
    let listener = listener.with_context(|| say!("port {port}", "port {port}"))?;
    listener.set_nonblocking(true)?;
    Ok(TcpListener::from_std(listener)?)
}

#[derive(Clone)]
struct Plain {
    answers: Answers,
    state: watch::Receiver<Online>,
    https_port: u16,
}

async fn answer(State(plain): State<Plain>, Segment(token): Segment<String>) -> Response {
    match lock(&plain.answers).get(&token) {
        Some(answer) => answer.clone().into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// To the name of the certificate, never to one the visitor gives.
async fn to_https(State(plain): State<Plain>, wanted: Uri) -> Response {
    let Some(base) = address(&plain.state.borrow(), plain.https_port) else {
        return (StatusCode::NOT_FOUND, "Silene\n").into_response();
    };
    let rest = wanted.path_and_query().map_or("/", |rest| rest.as_str());
    Redirect::permanent(&format!("{base}{rest}")).into_response()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    const DAY: i64 = 24 * 60 * 60;

    /// Takes every connection, and says nothing.
    fn silent_authority() -> (std::net::TcpListener, String) {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, format!("https://127.0.0.1:{port}/directory"))
    }

    fn front(data: &Path, authority: String) -> Arc<Front> {
        let settings = OnlineSettings {
            authority,
            authority_root: None,
            http_port: 0,
            https_port: 0,
        };
        Front::new(data, &settings)
    }

    /// A public address whose certificate is to be renewed.
    fn keep_one(data: &Path) {
        let folder = data.join(FOLDER);
        let name = "catalogue.example.org";
        let mut about = rcgen::CertificateParams::new([name.to_owned()]).unwrap();
        let day = |after: i64| time::OffsetDateTime::from_unix_timestamp(now() + after * DAY);
        about.not_before = day(-80).unwrap();
        about.not_after = day(10).unwrap();
        let key = rcgen::KeyPair::generate().unwrap();
        let chain = about.self_signed(&key).unwrap().pem();
        let about = About {
            domain: name.to_owned(),
            contact: None,
            own: false,
        };
        create_private_dir(&folder).unwrap();
        fs::write(folder.join(CHAIN), chain).unwrap();
        fs::write(folder.join(KEY), key.serialize_pem()).unwrap();
        fs::write(folder.join(ABOUT), serde_json::to_vec(&about).unwrap()).unwrap();
    }

    async fn within<T>(seconds: u64, what: impl Future<Output = T>) -> T {
        let limit = Duration::from_secs(seconds);
        let ended = tokio::time::timeout(limit, what).await;
        ended.expect("it never ends")
    }

    #[tokio::test]
    async fn an_authority_that_says_nothing_is_not_waited_for_for_ever() {
        let data = tempfile::tempdir().unwrap();
        keep_one(data.path());
        let (_open, authority) = silent_authority();
        let front = front(data.path(), authority);
        *lock(&front.router) = Some(Router::new());
        front.resume().unwrap();
        within(30, front.keep_valid()).await;
        let state = front.state();
        assert_eq!(state.state, OnlineState::On);
        assert_eq!(state.trouble.unwrap().code, "authority_unreachable");
    }

    #[tokio::test]
    async fn a_renewal_under_way_does_not_keep_silene_from_stopping() {
        let data = tempfile::tempdir().unwrap();
        keep_one(data.path());
        let (listener, authority) = silent_authority();
        let front = front(data.path(), authority);
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let run = front.run(Router::new(), stopped);
        let asked = tokio::task::spawn_blocking(move || (listener.accept(), listener));
        let stopping = async {
            let silent = asked.await.unwrap();
            stop.send(()).unwrap();
            (Instant::now(), silent)
        };
        let ((), (since, _silent)) = within(60, async { tokio::join!(run, stopping) }).await;
        let waited = since.elapsed();
        assert!(waited < Duration::from_secs(2), "{waited:?}");
    }

    #[tokio::test]
    async fn an_address_taken_away_does_not_come_back() {
        let data = tempfile::tempdir().unwrap();
        let (_open, authority) = silent_authority();
        let front = front(data.path(), authority);
        front.state.send_modify(|state| {
            state.state = OnlineState::On;
            state.domain = Some("catalogue.invalid".into());
        });
        let asked = front.clone().obtain("catalogue.invalid", None, true);
        let asked = asked.unwrap();
        front.leave().unwrap();
        assert!(within(60, asked).await.is_err());
        assert_eq!(front.state(), Online::default());
    }

    /// The renewal had begun when it was taken away.
    #[tokio::test]
    async fn an_address_taken_away_is_not_renewed() {
        let data = tempfile::tempdir().unwrap();
        keep_one(data.path());
        let (_open, authority) = silent_authority();
        let front = front(data.path(), authority);
        *lock(&front.router) = Some(Router::new());
        front.resume().unwrap();
        let taken_away = async {
            tokio::task::yield_now().await;
            front.leave().unwrap();
        };
        within(30, async { tokio::join!(front.keep_valid(), taken_away) }).await;
        assert_eq!(front.state(), Online::default());
        assert!(!front.folder.exists());
    }

    #[test]
    fn a_refusal_is_not_met_with_a_thousand_requests() {
        let data = tempfile::tempdir().unwrap();
        let front = front(data.path(), String::new());
        let wait = |ends: i64, code: &str| {
            front.state.send_replace(Online {
                state: OnlineState::On,
                ends: Some(now() + ends),
                trouble: Some(finding(code, true, String::new(), String::new())),
                ..Online::default()
            });
            front.until_next_look().as_secs()
        };
        assert_eq!(wait(30 * DAY, "closed_from_outside"), LOOK_AGAIN.as_secs());
        // The certificate has ended: the authority counts the failures.
        assert_eq!(wait(-30 * DAY, "closed_from_outside"), 60 * 60);
        // Nobody counts those.
        assert_eq!(wait(-30 * DAY, "authority_unreachable"), 60);
    }
}

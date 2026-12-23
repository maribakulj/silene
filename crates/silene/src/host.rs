//! What the administration asks of this program: its updates, its backups, its
//! start and its end, and the door it opens to the network.

use std::fs::{self, File};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::Router;
use axum::http::HeaderMap;
use silene_server::Language;
use silene_server::admin::{
    About, Authority, Browser, DomainReport, Extras, Finding, News, NewsState, Online, Program,
    Reach, Said,
};
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use crate::app::{App, Exit, Update, now};
use crate::backup::Origin;
use crate::config::{DOWNLOADS, save_preference};
use crate::install::Install;
use crate::lang::Lang;
use crate::{VERSION, backup, logs, say, update};

pub struct Host {
    app: Arc<App>,
    runtime: Handle,
    public: OnceLock<Router>,
    door: Mutex<Option<Door>>,
}

/// The public pages, and nothing else, on the network of this computer.
struct Door {
    port: u16,
    close: CancellationToken,
}

fn said<T>(result: Result<T>) -> Said<T> {
    result.map_err(|error| format!("{error:#}"))
}

fn in_words(finding: Finding) -> String {
    format!("{} {}", finding.text, finding.remedy)
}

impl Host {
    pub fn new(app: Arc<App>, runtime: Handle) -> Arc<Self> {
        Arc::new(Self {
            app,
            runtime,
            public: OnceLock::new(),
            door: Mutex::default(),
        })
    }

    /// Gives the public pages, once they exist, and opens them to the network
    /// if that was chosen.
    pub fn plug(&self, public: Router) {
        self.public.set(public).ok();
        if self.is_desktop() && self.app.settings.network {
            // Still visible from this computer.
            if self.open().is_err() {
                tracing::error!("the pages could not be opened to the network");
            }
        }
    }

    fn is_desktop(&self) -> bool {
        self.app.at_login.is_some()
    }

    fn door(&self) -> MutexGuard<'_, Option<Door>> {
        self.door.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open(&self) -> Result<()> {
        let mut door = self.door();
        if door.is_some() {
            return Ok(());
        }
        let public = self.public.get().context("not ready")?;
        let any = Ipv4Addr::UNSPECIFIED;
        // The same every day when it can: people write it down.
        let wanted = self.app.port().saturating_add(1);
        let listener = std::net::TcpListener::bind((any, wanted))
            .or_else(|_| std::net::TcpListener::bind((any, 0)))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let listener = {
            let _inside = self.runtime.enter();
            tokio::net::TcpListener::from_std(listener)?
        };
        let close = CancellationToken::new();
        let (app, closed) = (self.app.clone(), close.clone());
        let public = public.clone();
        self.runtime.spawn(async move {
            let end = async move {
                tokio::select! {
                    () = closed.cancelled() => {}
                    _ = app.stopped() => {}
                }
            };
            if let Err(error) = silene_server::serve(listener, public, end).await {
                tracing::error!(%error, "network");
            }
        });
        *door = Some(Door { port, close });
        Ok(())
    }
}

/// As its neighbours know it, `.local` left out.
pub fn name_of_computer() -> Option<String> {
    let name = if cfg!(windows) {
        std::env::var("COMPUTERNAME").ok()?
    } else if cfg!(target_os = "macos") {
        let asked = Command::new("/usr/sbin/scutil")
            .args(["--get", "LocalHostName"])
            .output();
        String::from_utf8(asked.ok()?.stdout).ok()?
    } else {
        fs::read_to_string("/proc/sys/kernel/hostname").ok()?
    };
    Some(name.trim().to_owned()).filter(|name| !name.is_empty())
}

/// The names this computer answers to besides its addresses.
pub fn names_of_computer() -> Vec<String> {
    let name = name_of_computer();
    // Windows says which domain it belongs to.
    let domain = std::env::var("USERDNSDOMAIN")
        .ok()
        .filter(|_| cfg!(windows));
    let full = name.iter().zip(domain);
    let full = full.map(|(name, domain)| format!("{name}.{domain}"));
    full.collect::<Vec<_>>().into_iter().chain(name).collect()
}

/// The address of this computer on its network. Nothing is sent: the system
/// only says which way it would go.
pub fn address_on_network() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

impl Program for Host {
    fn about(&self) -> About {
        let open = self.door().as_ref().map(|door| door.port);
        let known = self
            .app
            .front
            .url()
            .or(self.app.settings.public_url.clone());
        // A server may listen on this computer alone.
        let itself = self.app.settings.address.is_loopback();
        let reach = match &known {
            Some(url) if url.starts_with("https://") => Reach::Internet,
            None if open.is_none() && (self.is_desktop() || itself) => Reach::Computer,
            _ => Reach::Network,
        };
        let public_url = match (known, open) {
            (None, Some(port)) => {
                let ip = address_on_network().unwrap_or(Ipv4Addr::LOCALHOST.into());
                format!("http://{}", SocketAddr::new(ip, port))
            }
            _ => self.app.url(),
        };
        About {
            version: VERSION.to_owned(),
            data: self.app.settings.data.clone(),
            desktop: self.is_desktop(),
            icon: self.app.status().icon,
            at_login: self.app.starts_at_login(),
            reach,
            public_url,
            folders: self.app.settings.folders.clone(),
        }
    }

    fn set_language(&self, language: Language) -> Said<()> {
        let language = match language {
            Language::French => Lang::Fr,
            Language::English => Lang::En,
        };
        said(save_preference(&self.app.settings.data, |layer| {
            layer.language = Some(language);
        }))?;
        language.make_current();
        self.app.change(|_| ());
        Ok(())
    }

    fn set_reach(&self, reach: Reach) -> Said<()> {
        if !self.is_desktop() {
            return Ok(());
        }
        let network = reach == Reach::Network;
        if network {
            said(self.open().with_context(|| {
                say!(
                    "Le catalogue n'a pas pu être ouvert au réseau.",
                    "The catalogue could not be opened to the network."
                )
            }))?;
        } else if let Some(door) = self.door().take() {
            door.close.cancel();
        }
        said(save_preference(&self.app.settings.data, |layer| {
            layer.network = Some(network);
        }))
    }

    fn set_at_login(&self, wanted: bool) -> Said<()> {
        said(self.app.set_at_login(wanted))
    }

    fn news(&self) -> News {
        let mut news = News {
            host: reqwest::Url::parse(&self.app.settings.update_url)
                .ok()
                .and_then(|url| url.host_str().map(ToOwned::to_owned)),
            daily: self.app.update_daily.load(Ordering::Relaxed),
            store: self.app.install == Install::Store,
            previous: update::previous(&self.app.settings.data)
                .map(|previous| previous.version.to_string()),
            ..News::default()
        };
        if self.app.settings.update_key.is_none() {
            news.state = NewsState::ByHand;
            news.page = Some(DOWNLOADS.to_owned());
            return news;
        }
        news.state = match self.app.status().update {
            Update::Unknown => NewsState::Unknown,
            Update::Latest => NewsState::Latest,
            Update::Downloading(version) => {
                news.version = Some(version.to_string());
                NewsState::Downloading
            }
            Update::Failed(error) => {
                news.notes = Some(error);
                NewsState::Failed
            }
            Update::Available(release) => {
                news.version = Some(release.version.to_string());
                news.notes = Some(match Lang::current() {
                    Lang::Fr => release.notes.fr.clone(),
                    Lang::En => release.notes.en.clone(),
                });
                news.page = Some(release.page.clone());
                if release.installs_on(&self.app.install) {
                    NewsState::Available
                } else {
                    NewsState::Elsewhere
                }
            }
        };
        news
    }

    fn look_for_update(&self) {
        self.app.look_for_update();
    }

    fn install_update(&self) {
        let app = self.app.clone();
        std::thread::spawn(move || app.install_update());
    }

    fn undo_update(&self) {
        self.app.stop(Exit::RollBack);
    }

    fn set_update_daily(&self, daily: bool) -> Said<()> {
        said(save_preference(&self.app.settings.data, |layer| {
            layer.update.daily = Some(daily);
        }))?;
        self.app.update_daily.store(daily, Ordering::Relaxed);
        Ok(())
    }

    fn backup(&self, extras: Extras) -> Said<(String, File)> {
        let settings = &self.app.settings;
        let make = || {
            let folder = backup::folder(&settings.data);
            crate::instance::create_private_dir(&folder)?;
            let path = folder.join(format!("{}.zip", crate::access::secret()?));
            backup::make(&settings.data, extras, &path)?;
            let file = File::open(&path)?;
            // Its content stays readable until the file is closed.
            fs::remove_file(&path)?;
            Ok((backup::file_name(""), file))
        };
        said(make())
    }

    fn restore(&self, from: &Path) -> Said<()> {
        said(backup::check(from))?;
        self.app.stop(Exit::Restore(from.to_owned(), Origin::Here));
        Ok(())
    }

    fn import(&self, from: &Path) -> Said<()> {
        said(backup::check(from))?;
        self.app
            .stop(Exit::Restore(from.to_owned(), Origin::Elsewhere));
        Ok(())
    }

    fn replaced_until(&self) -> Option<i64> {
        backup::replaced_until(&self.app.settings.data)
            .ok()
            .flatten()
    }

    fn forget_replaced(&self) -> Said<()> {
        said(backup::forget_replaced(
            &self.app.settings.data,
            Duration::ZERO,
        ))
    }

    fn online(&self) -> Online {
        self.app.front.state()
    }

    fn check_domain(&self, domain: &str) -> Said<DomainReport> {
        Ok(self.runtime.block_on(self.app.front.check(domain)))
    }

    fn authority(&self) -> Said<Authority> {
        self.runtime
            .block_on(self.app.front.authority())
            .map_err(in_words)
    }

    fn obtain(&self, domain: &str, contact: Option<&str>, agreed: bool) -> Said<()> {
        let contact = contact.map(ToOwned::to_owned);
        let front = self.app.front.clone();
        self.runtime
            .spawn(front.obtain(domain, contact, agreed).map_err(in_words)?);
        Ok(())
    }

    fn use_certificate(&self, domain: &str, chain: &[u8], key: &[u8]) -> Said<()> {
        let _inside = self.runtime.enter();
        self.app
            .front
            .use_certificate(domain, chain, key)
            .map_err(in_words)
    }

    fn go_offline(&self) -> Said<()> {
        said(self.app.front.leave())
    }

    fn way_in(&self) -> Said<String> {
        said(self.app.link())
    }

    fn access_request(&self, domain: &str) -> String {
        self.app.front.letter(domain)
    }

    fn browsers(&self, headers: &HeaderMap) -> Option<Vec<Browser>> {
        let browsers = self.app.browsers.as_ref()?;
        Some(browsers.list(headers, now()))
    }

    fn keep_browser(&self, headers: &HeaderMap, name: &str) -> Said<String> {
        let keep = || {
            let browsers = self.app.browsers.as_ref().context("desktop")?;
            let cookie = browsers.keep(name, self.app.wants_encryption(headers), now())?;
            self.app.access.close(headers);
            tracing::info!("a browser keeps its access");
            Ok(cookie)
        };
        said(keep())
    }

    fn forget_browsers(&self, id: Option<&str>) -> Said<()> {
        if id.is_none() {
            self.app.access.close_all();
        }
        tracing::info!(all = id.is_none(), "access taken away");
        said(self.app.browsers.iter().try_for_each(|b| b.forget(id)))
    }

    fn quit(&self) {
        self.app.stop(Exit::Quit);
    }

    fn erase(&self) {
        self.app.stop(Exit::Erase);
    }

    fn log(&self) -> String {
        logs::last_lines(&self.app.settings.data).unwrap_or_default()
    }

    fn last_errors(&self, most: usize) -> Vec<(i64, String)> {
        logs::last_errors(&self.app.settings.data, most).unwrap_or_default()
    }

    fn log_days(&self) -> u32 {
        self.app.log_days.load(Ordering::Relaxed)
    }

    fn set_log_days(&self, days: u32) -> Said<()> {
        let (days, data) = (days.max(1), &self.app.settings.data);
        said(save_preference(data, |layer| layer.log_days = Some(days)))?;
        self.app.log_days.store(days, Ordering::Relaxed);
        said(logs::forget(data, days))
    }

    fn free_space(&self) -> Option<u64> {
        fs4::available_space(&self.app.settings.data).ok()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_computer_has_a_name() {
        let names = super::names_of_computer();
        assert!(!names.is_empty());
        let plain = |c: char| c.is_ascii_alphanumeric() || "-._".contains(c);
        assert!(
            names.iter().all(|name| name.chars().all(plain)),
            "{names:?}"
        );
    }
}

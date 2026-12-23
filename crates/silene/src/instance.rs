//! One Silene for each data folder, and how a second launch talks to the first.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use silene_server::admin::Finding;

use crate::online::Ask;
use crate::say;

/// Held while Silene runs. The system frees it however the program ends.
pub struct Lock {
    file: File,
    running: PathBuf,
}

/// `None` when another Silene holds the folder.
pub fn lock(data: &Path) -> Result<Option<Lock>> {
    create_private_dir(data)?;
    let path = data.join("silene.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| path.display().to_string())?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Lock {
            file,
            running: Running::path(data),
        })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error).with_context(|| path.display().to_string()),
    }
}

/// For what cannot be done while Silene runs.
pub fn lock_alone(data: &Path) -> Result<Lock> {
    lock(data)?.with_context(|| {
        say!(
            "Silene fonctionne : quittez-le d'abord.",
            "Silene is running: quit it first."
        )
    })
}

impl Drop for Lock {
    fn drop(&mut self) {
        // Neither matters: the lock ends with the process, and a stale
        // description is ignored by whoever gets the lock.
        fs::remove_file(&self.running).ok();
        self.file.unlock().ok();
    }
}

/// How to reach the Silene that runs, readable by its user only.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Running {
    pub address: SocketAddr,
    pub secret: String,
}

impl Running {
    fn path(data: &Path) -> PathBuf {
        data.join("instance.json")
    }

    pub fn write(&self, data: &Path) -> Result<()> {
        let path = Self::path(data);
        fs::remove_file(&path).ok();
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        serde_json::to_writer(options.open(&path)?, self)?;
        Ok(())
    }

    pub fn read(data: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(Self::path(data)).ok()?).ok()
    }

    /// The address to use from this computer.
    pub fn local(&self) -> SocketAddr {
        let ip = match self.address.ip() {
            IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
            IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
            ip => ip,
        };
        SocketAddr::new(ip, self.address.port())
    }

    /// Asks for `open`, `link` or `quit`, and returns the answer.
    pub fn ask(&self, what: &str) -> Result<String> {
        let answer = client(Duration::from_secs(5))?
            .post(format!("http://{}/local/{what}", self.local()))
            .bearer_auth(&self.secret)
            .send()?
            .error_for_status()?;
        Ok(answer.text()?)
    }

    /// Asks about the public address. The authority may take minutes.
    pub fn ask_online<T: DeserializeOwned>(&self, ask: &Ask) -> Result<Result<T, Finding>> {
        let answer = client(Duration::from_secs(10 * 60))?
            .post(format!("http://{}/local/online", self.local()))
            .bearer_auth(&self.secret)
            .json(ask)
            .send()?
            .error_for_status()?;
        Ok(answer.json()?)
    }

    pub fn answers(&self) -> bool {
        client(Duration::from_secs(5))
            .and_then(|client| {
                Ok(client
                    .get(format!("http://{}/health", self.local()))
                    .send()?)
            })
            .is_ok_and(|answer| answer.status().is_success())
    }
}

/// The Silene that runs on this folder. It may still be starting.
pub fn running(data: &Path) -> Result<Running> {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(running) = Running::read(data).filter(Running::answers) {
            return Ok(running);
        }
        ensure!(
            Instant::now() < end,
            say!(
                "Silene ne fonctionne pas, ou ne répond pas.",
                "Silene is not running, or does not answer."
            )
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn client(patience: Duration) -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .no_proxy()
        // Plain HTTP, on a computer that may have no certificate at all.
        .tls_certs_only([])
        .timeout(patience)
        .build()?)
}

pub fn create_private_dir(path: &Path) -> Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(path)
        .with_context(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_holder_at_a_time() {
        let data = tempfile::tempdir().unwrap();
        let first = lock(data.path()).unwrap().unwrap();
        assert!(lock(data.path()).unwrap().is_none());
        drop(first);
        assert!(lock(data.path()).unwrap().is_some());
    }

    #[test]
    fn a_wildcard_address_is_reached_on_loopback() {
        let running = Running {
            address: "0.0.0.0:80".parse().unwrap(),
            secret: String::new(),
        };
        assert_eq!(running.local(), "127.0.0.1:80".parse().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn the_secret_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let data = tempfile::tempdir().unwrap();
        let running = Running {
            address: "127.0.0.1:80".parse().unwrap(),
            secret: "s".into(),
        };
        running.write(data.path()).unwrap();
        let mode = fs::metadata(Running::path(data.path()))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

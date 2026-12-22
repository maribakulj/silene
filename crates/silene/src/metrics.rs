//! What the monitoring tools of a server read, at an address of its own that
//! no public door leads to.

use std::fs::File;
use std::io::Read;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;

use anyhow::{Context, Result, ensure};
use silene_server::hash_key;

use crate::say;

const SHORTEST_KEY: usize = 16;
const LARGEST_FILE: u64 = 4096;

#[derive(Debug, Clone)]
pub struct Metrics {
    pub address: SocketAddr,
    /// The digest of the key to ask for.
    pub key: Option<String>,
    /// Read when the service starts: the command line may not be allowed to.
    pub key_file: Option<PathBuf>,
}

/// All that is kept of the key.
pub fn digest(key: &str) -> Result<String> {
    let key = key.trim();
    ensure!(
        key.len() >= SHORTEST_KEY,
        say!(
            "la clé des mesures est absente ou trop courte, il faut {SHORTEST_KEY} caractères.",
            "the key of the measurements is missing or too short, it needs {SHORTEST_KEY} characters."
        )
    );
    Ok(hash_key(key))
}

impl Metrics {
    /// The open port, and the digest of the key.
    pub fn open(&self) -> Result<(TcpListener, String)> {
        let key = match (&self.key, &self.key_file) {
            (Some(key), _) => key.clone(),
            (None, Some(path)) => {
                let mut key = String::new();
                File::open(path)
                    .and_then(|file| file.take(LARGEST_FILE).read_to_string(&mut key))
                    .context("metrics_key_file")?;
                digest(&key)?
            }
            (None, None) => digest("")?,
        };
        let listener = TcpListener::bind(self.address).context("metrics")?;
        listener.set_nonblocking(true)?;
        Ok((listener, key))
    }
}

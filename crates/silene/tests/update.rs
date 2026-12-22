//! A whole update and the way back, offline, with a key made for the test.
//!
//! The program is made to believe that it is an AppImage: it is then one file,
//! like here. The packaging workflow does the same with the real packages.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output};

use minisign::{KeyAlgorithm, KeyPair};
use sha2::{Digest, Sha256};

/// Serves these files, by name, until the test ends.
fn publish(files: Vec<(&'static str, Vec<u8>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 4096];
            let length = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let path = request.split(' ').nth(1).unwrap_or_default();
            match files.iter().find(|(name, _)| path == *name) {
                Some((_, body)) => {
                    let head = format!(
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    stream.write_all(head.as_bytes()).unwrap();
                    stream.write_all(body).unwrap();
                }
                None => stream
                    .write_all(
                        b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                    )
                    .unwrap(),
            }
        }
    });
    address
}

struct Computer {
    folder: tempfile::TempDir,
    url: String,
    key: String,
}

impl Computer {
    /// Silene is installed, and `new` is published as version 9.0.0.
    fn new(new: &[u8], announced: &[u8]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let image = folder.path().join("Silene.AppImage");
        fs::copy(env!("CARGO_BIN_EXE_silene"), image).unwrap();
        let file = publish(vec![("/new", new.to_vec())]);
        let hash: String = Sha256::digest(announced)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let manifest = format!(
            r#"{{"version": "9.0.0", "page": "https://example.org", "files": {{
                "linux-x64-appimage": {{"url": "{file}/new", "sha256": "{hash}", "size": {}}}}}}}"#,
            announced.len()
        );
        let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let signature = minisign::sign(None, &pair.sk, manifest.as_bytes(), None, None).unwrap();
        let url = publish(vec![
            ("/update.json", manifest.into_bytes()),
            ("/update.json.minisig", signature.to_bytes()),
        ]);
        Self {
            folder,
            url: format!("{url}/update.json"),
            key: pair.pk.to_base64(),
        }
    }

    fn silene(&self, arguments: &[&str]) -> Output {
        let folder = self.folder.path();
        Command::new(folder.join("Silene.AppImage"))
            .args(arguments)
            .env("APPDIR", folder)
            .env("APPIMAGE", folder.join("Silene.AppImage"))
            .env("SILENE_DATA", folder.join("data"))
            .env("SILENE_LANGUAGE", "en")
            .env("SILENE_UPDATE_URL", &self.url)
            .env("SILENE_UPDATE_KEY", &self.key)
            .output()
            .unwrap()
    }

    fn preferences(&self) -> std::path::PathBuf {
        self.folder.path().join("data/preferences.toml")
    }

    fn program(&self) -> Vec<u8> {
        fs::read(self.folder.path().join("Silene.AppImage")).unwrap()
    }
}

fn next_version(current: &Path) -> Vec<u8> {
    let mut bytes = fs::read(current).unwrap();
    bytes.extend(b"next");
    bytes
}

#[test]
fn an_update_keeps_the_data_and_can_be_undone() {
    let current = Path::new(env!("CARGO_BIN_EXE_silene"));
    let new = next_version(current);
    let computer = Computer::new(&new, &new);
    fs::create_dir(computer.folder.path().join("data")).unwrap();
    fs::write(computer.preferences(), "log = \"warn\"").unwrap();

    let looked = computer.silene(&["update"]);
    assert!(String::from_utf8_lossy(&looked.stdout).contains("9.0.0 is available"));
    assert!(computer.program() != new, "looking installs nothing");

    let installed = computer.silene(&["update", "--install"]);
    assert!(installed.status.success(), "{installed:?}");
    assert!(computer.program() == new);
    assert_eq!(
        fs::read_to_string(computer.preferences()).unwrap(),
        "log = \"warn\""
    );

    fs::write(computer.preferences(), "log = \"debug\"").unwrap();
    let undone = computer.silene(&["update", "--undo"]);
    assert!(undone.status.success(), "{undone:?}");
    assert!(computer.program() == fs::read(current).unwrap());
    assert_eq!(
        fs::read_to_string(computer.preferences()).unwrap(),
        "log = \"warn\""
    );
    assert!(!computer.silene(&["update", "--undo"]).status.success());
}

#[test]
fn a_file_that_was_changed_is_not_installed() {
    let current = Path::new(env!("CARGO_BIN_EXE_silene"));
    let computer = Computer::new(b"altered!", b"original");
    let refused = computer.silene(&["update", "--install"]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("not the one Silene published"));
    assert!(computer.program() == fs::read(current).unwrap());
}

#[test]
fn another_key_is_not_believed() {
    let mut computer = Computer::new(b"new", b"new");
    let other = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    computer.key = other.pk.to_base64();
    let refused = computer.silene(&["update"]);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("not signed by Silene"));
}

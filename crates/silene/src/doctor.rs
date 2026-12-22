//! `silene doctor`: what to read, or to send, when something is wrong.

use std::fs;
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use rusqlite::Connection;

use crate::backup::{STORE, check_store};
use crate::config::{Options, Settings};
use crate::install::Install;
use crate::instance::{Running, create_private_dir};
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
            line(
                say!("État", "State"),
                Ok(
                    match Running::read(&settings.data).filter(Running::answers) {
                        Some(running) => {
                            let address = running.local();
                            say!(
                                "fonctionne sur http://{address}",
                                "running on http://{address}"
                            )
                        }
                        None => say!("arrêté", "stopped"),
                    },
                ),
            );
        }
    }
    if healthy {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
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
    fs::write(&probe, "").map_err(|error| anyhow!("{}: {error}", data.display()))?;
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

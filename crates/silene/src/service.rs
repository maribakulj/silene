//! What an administrator asks as root is done under the identity of the
//! service: whoever controls the service writes what they want in its folder,
//! links included, and root must not act on it.

use std::ffi::OsStr;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use silene_server::admin::Extras;

use crate::backup::{self, Origin, make_with};
use crate::config::is_root;
use crate::lang::Lang;
use crate::say;

/// For a file that root has opened: on the standard input or output.
pub const HANDED: &str = "-";
/// The folder systemd gives to the service, as `silene.service` says.
pub const DATA: &str = "/var/lib/silene";
const UNIT: &str = "/usr/lib/systemd/system/silene.service";

/// Root on a computer where Silene is a service.
pub fn is_ours_to_run() -> bool {
    is_root()
        && [UNIT, "/run/systemd/system"]
            .iter()
            .all(|path| Path::new(path).exists())
}

/// Whether the service must do it. Refuses to act as root in the folder of
/// anyone else.
pub fn must_do_it(data: &Path) -> Result<bool> {
    if data == Path::new(DATA) && is_ours_to_run() {
        return Ok(true);
    }
    #[cfg(unix)]
    if is_root() && data.exists() {
        use std::os::unix::fs::MetadataExt;
        let owner = std::fs::metadata(data)?.uid();
        anyhow::ensure!(
            owner == 0,
            say!(
                "Ce dossier est à un autre compte. Lancez cette commande sous son identité : sudo -u '#{owner}' silene …",
                "This folder belongs to another account. Run this command as that account: sudo -u '#{owner}' silene …"
            )
        );
    }
    Ok(false)
}

/// The service writes the backup in the file that root has opened.
pub fn back_up(to: &Path, extras: Extras) -> Result<()> {
    let mut words = vec![OsStr::new("backup")];
    if extras.pictures {
        words.push("--pictures".as_ref());
    }
    if extras.files {
        words.push("--files".as_ref());
    }
    if let Some(to) = in_its_folder(to) {
        words.push(to.as_os_str());
        return run(&words, None, None);
    }
    words.push(HANDED.as_ref());
    make_with(to, |file| run(&words, None, Some(file)))?;
    println!("{}", to.display());
    Ok(())
}

pub fn restore(from: &Path, origin: Origin, publish: bool) -> Result<()> {
    let mut words = vec![OsStr::new(match origin {
        Origin::Here => "restore",
        Origin::Elsewhere => "import",
    })];
    if publish {
        words.push("--publish".as_ref());
    }
    if let Some(from) = in_its_folder(from) {
        words.push(from.as_os_str());
        return run(&words, None, None);
    }
    words.push(HANDED.as_ref());
    run(&words, Some(backup::open(from)?), None)
}

/// A file that the service must open by itself: there, it may be a link.
fn in_its_folder(file: &Path) -> Option<PathBuf> {
    // systemd keeps the folder in the second one.
    let folders = [DATA, "/var/lib/private/silene"];
    let file = std::path::absolute(file).ok()?;
    folders
        .iter()
        .any(|it| file.starts_with(it))
        .then_some(file)
}

/// Runs `silene <words>` as the service, whose files it cannot reach otherwise.
fn run(words: &[&OsStr], input: Option<File>, output: Option<File>) -> Result<()> {
    let mut command = Command::new("systemd-run");
    command.args(["--quiet", "--collect", "--wait", "--pipe"]);
    // As in `silene.service`: the same name gives the same user.
    for property in [
        "User=silene",
        "DynamicUser=yes",
        "StateDirectory=silene",
        "StateDirectoryMode=0700",
        "UMask=0077",
    ] {
        command.arg(format!("--property={property}"));
    }
    command
        .arg(format!("--setenv=SILENE_DATA={DATA}"))
        .arg(format!(
            "--setenv=SILENE_LANGUAGE={}",
            Lang::current().tag()
        ))
        .arg(std::env::current_exe()?)
        .args(words)
        .stdin(input.map_or_else(Stdio::null, Stdio::from));
    if let Some(output) = output {
        command.stdout(output);
    }
    let done = command.status().context("systemd-run")?;
    // It has said why.
    if !done.success() {
        bail!(say!("rien n'a été fait.", "nothing was done."));
    }
    Ok(())
}

/// The other side: the file that root has opened, on `stream`.
#[cfg(unix)]
pub fn handed(stream: impl std::os::fd::AsFd) -> Result<File> {
    Ok(stream.as_fd().try_clone_to_owned()?.into())
}

#[cfg(windows)]
pub fn handed(stream: impl std::os::windows::io::AsHandle) -> Result<File> {
    Ok(stream.as_handle().try_clone_to_owned()?.into())
}

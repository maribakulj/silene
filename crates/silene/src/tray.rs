//! The icon near the clock: open, state, start at login, quit.

#[cfg_attr(not(target_os = "linux"), path = "tray/native.rs")]
#[cfg_attr(target_os = "linux", path = "tray/linux.rs")]
mod system;

use crate::app::{Exit, Status, Update};
use crate::say;

pub use system::run;

fn open_label() -> String {
    say!("Ouvrir Silene", "Open Silene")
}

fn login_label() -> String {
    say!("Démarrer à l'ouverture de la session", "Start at login")
}

fn quit_label() -> String {
    say!("Quitter Silene", "Quit Silene")
}

fn state_label(status: &Status) -> String {
    match (&status.exit, &status.update) {
        (Some(Exit::Quit | Exit::Erase | Exit::RollBack | Exit::Restore(..)), _) => {
            say!("Silene s'arrête", "Silene is stopping")
        }
        (Some(Exit::Update(_)), _) | (None, Update::Downloading(_)) => {
            say!("Mise à jour en cours", "Updating")
        }
        (None, Update::Available(release)) => {
            let version = &release.version;
            say!(
                "Version {version} disponible",
                "Version {version} available"
            )
        }
        _ => say!("Silene fonctionne", "Silene is running"),
    }
}

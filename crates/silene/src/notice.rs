//! Words shown to the person at the computer without a browser, for when there
//! is none or it does not open.

use crate::say;

/// The page did not open: the same door, by hand.
pub fn no_browser(url: &str, code: &str) {
    let text = say!(
        "Silene fonctionne, mais sa page ne s'est pas ouverte.\n\nDans un navigateur, tapez cette adresse :\n{url}/admin\n\npuis ce code :\n{code}",
        "Silene is running, but its page did not open.\n\nIn a browser, type this address:\n{url}/admin\n\nthen this code:\n{code}"
    );
    show(&text);
}

/// Blocks until it is read, on Windows and macOS.
#[cfg(not(target_os = "linux"))]
pub fn show(text: &str) {
    // The other kind of dialog holds the main thread of macOS until it is
    // read: the icon no longer answers, and Silene cannot quit.
    let dialog = rfd::AsyncMessageDialog::new()
        .set_title("Silene")
        .set_description(text)
        .show();
    match tokio::runtime::Builder::new_current_thread().build() {
        Ok(runtime) => {
            let answer = runtime.block_on(dialog);
            // The only button says "OK", and so does closing the box: the rest
            // is Windows unable to show it.
            if cfg!(windows) && answer != rfd::MessageDialogResult::Ok {
                tracing::error!("Windows did not show a message");
            }
        }
        Err(error) => tracing::error!(%error, "no message"),
    }
}

/// Stays until it is closed. Also written, for a desktop that shows none.
#[cfg(target_os = "linux")]
pub fn show(text: &str) {
    eprintln!("{text}");
    let hints = std::collections::HashMap::from([("urgency", zbus::zvariant::Value::from(2u8))]);
    let shown = zbus::blocking::Connection::session().and_then(|bus| {
        bus.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(
                "Silene",
                0u32,
                "io.github.maribakulj.silene",
                "Silene",
                text,
                Vec::<&str>::new(),
                hints,
                0i32,
            ),
        )
    });
    if let Err(error) = shown {
        tracing::warn!(%error, "no notification on this desktop");
    }
}

//! Pure D-Bus: the same program runs on a server without any desktop library.

use std::sync::Arc;

use ksni::menu::{CheckmarkItem, StandardItem};
use ksni::{Icon, MenuItem, OfflineReason, Tray, TrayMethods};
use tokio::runtime::Handle;

use super::{login_label, open_label, quit_label, state_label};
use crate::app::{App, Exit};

const SIDE: i32 = 32;
const ICON: &[u8] = include_bytes!("../../../../packaging/icons/tray-32.rgba");

struct Item {
    app: Arc<App>,
}

impl Tray for Item {
    fn id(&self) -> String {
        "io.github.maribakulj.silene".into()
    }

    fn title(&self) -> String {
        "Silene".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let argb = ICON
            .chunks_exact(4)
            .flat_map(|pixel| [pixel[3], pixel[0], pixel[1], pixel[2]])
            .collect();
        vec![Icon {
            width: SIDE,
            height: SIDE,
            data: argb,
        }]
    }

    fn activate(&mut self, _: i32, _: i32) {
        self.app.open_browser();
    }

    fn watcher_online(&self) {
        self.app.change(|status| status.icon = true);
    }

    /// The panel may come back, or start after Silene at login: stay.
    fn watcher_offline(&self, _: OfflineReason) -> bool {
        self.app.change(|status| status.icon = false);
        true
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: open_label(),
                activate: Box::new(|item: &mut Self| item.app.open_browser()),
                ..StandardItem::default()
            }
            .into(),
            StandardItem {
                label: state_label(&self.app.status()),
                enabled: false,
                ..StandardItem::default()
            }
            .into(),
            MenuItem::Separator,
            CheckmarkItem {
                label: login_label(),
                checked: self.app.starts_at_login(),
                activate: Box::new(|item: &mut Self| {
                    let wanted = !item.app.starts_at_login();
                    if let Err(error) = item.app.set_at_login(wanted) {
                        tracing::warn!(%error, "start at login");
                    }
                }),
                ..CheckmarkItem::default()
            }
            .into(),
            StandardItem {
                label: quit_label(),
                activate: Box::new(|item: &mut Self| item.app.stop(Exit::Quit)),
                ..StandardItem::default()
            }
            .into(),
        ]
    }
}

/// Returns once Silene must stop. Without a session bus there is no icon, and
/// the page says how to do without.
pub fn run(runtime: &Handle, app: &Arc<App>) -> Exit {
    runtime.block_on(async {
        let item = Item { app: app.clone() };
        // `watcher_offline` corrects this while spawning, if need be.
        app.change(|status| status.icon = true);
        let handle = match item.assume_sni_available(true).spawn().await {
            Ok(handle) => handle,
            Err(error) => {
                tracing::info!(%error, "no icon on this desktop");
                app.change(|status| status.icon = false);
                return app.stopped().await;
            }
        };
        let mut watch = app.watch();
        let refresh = async {
            while watch.changed().await.is_ok() {
                handle.update(|_| ()).await;
            }
        };
        tokio::select! {
            exit = app.stopped() => {
                handle.shutdown().await;
                exit
            }
            () = refresh => Exit::Quit,
        }
    })
}

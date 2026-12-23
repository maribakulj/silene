//! Windows and macOS: the icon needs the event loop of the main thread.

use std::sync::Arc;

use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder};
use tao::platform::run_return::EventLoopExtRunReturn;
use tokio::runtime::Handle;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
#[cfg(windows)]
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

use super::{login_label, open_label, quit_label, state_label};
use crate::app::{App, Exit};

#[cfg(target_os = "macos")]
const ICON: (&[u8], u32) = (
    include_bytes!("../../../../packaging/icons/tray-mono-36.rgba"),
    36,
);
#[cfg(windows)]
const ICON: (&[u8], u32) = (
    include_bytes!("../../../../packaging/icons/tray-32.rgba"),
    32,
);

enum Signal {
    Menu(MenuEvent),
    #[cfg(windows)]
    Open,
    Changed,
}

struct Bar {
    _icon: TrayIcon,
    open: MenuItem,
    state: MenuItem,
    login: CheckMenuItem,
    quit: MenuItem,
}

impl Bar {
    fn new(app: &App) -> anyhow::Result<Self> {
        let open = MenuItem::new(open_label(), true, None);
        let state = MenuItem::new(state_label(&app.status()), false, None);
        let login = CheckMenuItem::new(login_label(), true, app.starts_at_login(), None);
        let quit = MenuItem::new(quit_label(), true, None);
        let menu = Menu::with_items(&[
            &open,
            &state,
            &PredefinedMenuItem::separator(),
            &login,
            &quit,
        ])?;
        let (pixels, side) = ICON;
        let icon = Icon::from_rgba(pixels.to_vec(), side, side)?;
        let builder = TrayIconBuilder::new();
        #[cfg(windows)]
        let builder = builder.with_icon(icon);
        // The menu bar tints it.
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        let icon = builder
            .with_tooltip("Silene")
            .with_menu(Box::new(menu))
            // On Windows a left click opens the page, a right click the menu.
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build()?;
        Ok(Self {
            _icon: icon,
            open,
            state,
            login,
            quit,
        })
    }

    /// The language may have changed too.
    fn refresh(&self, app: &App) {
        self.open.set_text(open_label());
        self.state.set_text(state_label(&app.status()));
        self.login.set_text(login_label());
        self.login.set_checked(app.starts_at_login());
        self.quit.set_text(quit_label());
    }

    fn chosen(&self, app: &Arc<App>, event: &MenuEvent) {
        if event.id == self.open.id() {
            app.open_browser();
        } else if event.id == self.quit.id() {
            app.stop(Exit::Quit);
        } else if event.id == self.login.id() {
            if let Err(error) = app.set_at_login(!app.starts_at_login()) {
                tracing::warn!(%error, "start at login");
            }
            self.refresh(app);
        }
    }
}

/// Returns once Silene must stop.
pub fn run(runtime: &Handle, app: &Arc<App>) -> Exit {
    let mut events: EventLoop<Signal> = EventLoopBuilder::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        events.set_activation_policy(ActivationPolicy::Accessory);
    }
    let proxy = events.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        proxy.send_event(Signal::Menu(event)).ok();
    })));
    #[cfg(windows)]
    {
        let proxy = events.create_proxy();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                proxy.send_event(Signal::Open).ok();
            }
        }));
    }
    let proxy = events.create_proxy();
    let mut watch = app.watch();
    runtime.spawn(async move {
        while watch.changed().await.is_ok() {
            proxy.send_event(Signal::Changed).ok();
        }
    });

    let mut bar = None;
    events.run_return(|event, _, flow| {
        *flow = if app.status().exit.is_some() {
            ControlFlow::Exit
        } else {
            ControlFlow::Wait
        };
        match event {
            // macOS wants the icon created once the loop runs.
            Event::NewEvents(StartCause::Init) => match Bar::new(app) {
                Ok(new) => {
                    bar = Some(new);
                    app.change(|status| status.icon = true);
                }
                Err(error) => tracing::warn!(%error, "no icon"),
            },
            Event::UserEvent(Signal::Menu(event)) => {
                if let Some(bar) = &bar {
                    bar.chosen(app, &event);
                }
            }
            #[cfg(windows)]
            Event::UserEvent(Signal::Open) => app.open_browser(),
            Event::UserEvent(Signal::Changed) => {
                if let Some(bar) = &bar {
                    bar.refresh(app);
                }
            }
            // Opened again from the Finder or the Launchpad: macOS starts no
            // second program.
            #[cfg(target_os = "macos")]
            Event::Reopen { .. } => app.open_browser(),
            _ => {}
        }
    });
    // The loop also ends when the system closes the session.
    app.stop(Exit::Quit);
    runtime.block_on(app.stopped())
}

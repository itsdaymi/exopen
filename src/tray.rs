//! System tray icon: the way back to the toolbar in ghost mode, and a place to quit.

use crate::hotkeys::Action;
use std::sync::mpsc::{Receiver, channel};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const ID_TOOLBAR: &str = "toolbar";
const ID_SETTINGS: &str = "settings";
const ID_QUIT: &str = "quit";

/// What the tray asks the application to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayRequest {
    /// Left click on the icon: bring the toolbar back.
    ShowToolbar,
    Action(Action),
}

pub struct Tray {
    _icon: TrayIcon,
    events: Receiver<TrayRequest>,
}

impl Tray {
    /// Must be called on the event-loop thread once the loop is running.
    /// `wake` is called whenever the tray produces a request.
    pub fn new(wake: impl Fn() + Send + Sync + Clone + 'static) -> Option<Self> {
        let menu = Menu::new();
        menu.append_items(&[
            &MenuItem::with_id(ID_TOOLBAR, "Show / hide toolbar", true, None),
            &MenuItem::with_id(ID_SETTINGS, "Settings…", true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(ID_QUIT, "Quit ExoPen", true, None),
        ])
        .ok()?;
        // The notification area shows icons at the small-icon size: 16 px at 100 % scaling.
        let logo = crate::brand::logo(crate::platform::small_icon_size());
        let icon = Icon::from_rgba(logo.rgba, logo.size, logo.size).ok()?;
        let tray = TrayIconBuilder::new()
            .with_tooltip("ExoPen")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;

        let (tx, events) = channel();
        let (menu_tx, menu_wake) = (tx.clone(), wake.clone());
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            let request = match event.id().as_ref() {
                ID_TOOLBAR => TrayRequest::Action(Action::GhostMode),
                ID_SETTINGS => TrayRequest::Action(Action::Settings),
                ID_QUIT => TrayRequest::Action(Action::Quit),
                _ => return,
            };
            let _ = menu_tx.send(request);
            menu_wake();
        })));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                let _ = tx.send(TrayRequest::ShowToolbar);
                wake();
            }
        }));
        Some(Self { _icon: tray, events })
    }

    pub fn drain(&self) -> Vec<TrayRequest> {
        self.events.try_iter().collect()
    }
}

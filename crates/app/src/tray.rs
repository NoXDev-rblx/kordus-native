//! Notification-area (tray) icon. Closing the window hides it here and the
//! app keeps its connection, so messages, sounds and notifications still
//! arrive. Windows and macOS (menu bar); elsewhere closing the window quits.

use std::sync::{Mutex, OnceLock};

use iced::futures::channel::mpsc;
use iced::futures::StreamExt;
use iced::Subscription;

const LOGO: &[u8] = include_bytes!("../assets/logo.webp");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    Online,
    Dnd,
    Quit,
}

/// The logo resized to `size`×`size`, as RGBA.
pub fn logo_rgba(size: u32) -> Option<Vec<u8>> {
    let img = image::load_from_memory(LOGO).ok()?;
    Some(img.resize_exact(size, size, image::imageops::FilterType::Lanczos3).to_rgba8().into_raw())
}

pub fn window_icon() -> Option<iced::window::Icon> {
    iced::window::icon::from_rgba(logo_rgba(64)?, 64, 64).ok()
}

type Rx = mpsc::UnboundedReceiver<TrayAction>;

fn channel() -> &'static (mpsc::UnboundedSender<TrayAction>, Mutex<Option<Rx>>) {
    static C: OnceLock<(mpsc::UnboundedSender<TrayAction>, Mutex<Option<Rx>>)> = OnceLock::new();
    C.get_or_init(|| {
        let (tx, rx) = mpsc::unbounded();
        (tx, Mutex::new(Some(rx)))
    })
}

/// Tray menu clicks as app messages.
pub fn subscription() -> Subscription<TrayAction> {
    Subscription::run(|| {
        let rx = channel().1.lock().ok().and_then(|mut g| g.take());
        iced::futures::stream::iter(rx).flatten()
    })
}

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use std::cell::RefCell;

    use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    use super::{channel, logo_rgba, TrayAction};

    struct Handles {
        _icon: TrayIcon,
        online: CheckMenuItem,
        dnd: CheckMenuItem,
    }

    thread_local! {
        // The tray belongs to the UI thread that created it.
        static TRAY: RefCell<Option<Handles>> = const { RefCell::new(None) };
    }

    pub fn install(dnd: bool) -> bool {
        let installed = TRAY.with(|t| t.borrow().is_some());
        if installed {
            return true;
        }
        let Some(rgba) = logo_rgba(32) else { return false };
        let Ok(icon) = tray_icon::Icon::from_rgba(rgba, 32, 32) else { return false };
        let menu = Menu::new();
        let show = MenuItem::with_id("show", "Open Kordus", true, None);
        let online = CheckMenuItem::with_id("online", "Online", true, !dnd, None);
        let dnd_item = CheckMenuItem::with_id("dnd", "Do not disturb", true, dnd, None);
        let quit = MenuItem::with_id("quit", "Quit", true, None);
        let built = menu
            .append_items(&[&show, &PredefinedMenuItem::separator(), &online, &dnd_item, &PredefinedMenuItem::separator(), &quit])
            .is_ok();
        if !built {
            return false;
        }
        let tx = channel().0.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let a = match e.id.0.as_str() {
                "show" => TrayAction::Show,
                "online" => TrayAction::Online,
                "dnd" => TrayAction::Dnd,
                "quit" => TrayAction::Quit,
                _ => return,
            };
            let _ = tx.unbounded_send(a);
        })));
        let tx = channel().0.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            let show = matches!(
                e,
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
                    | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }
            );
            if show {
                let _ = tx.unbounded_send(TrayAction::Show);
            }
        }));
        match TrayIconBuilder::new().with_icon(icon).with_tooltip("Kordus").with_menu(Box::new(menu)).with_menu_on_left_click(false).build() {
            Ok(i) => {
                TRAY.with(|t| *t.borrow_mut() = Some(Handles { _icon: i, online, dnd: dnd_item }));
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "tray icon unavailable");
                false
            }
        }
    }

    pub fn set_dnd(dnd: bool) {
        TRAY.with(|t| {
            if let Some(h) = &*t.borrow() {
                h.online.set_checked(!dnd);
                h.dnd.set_checked(dnd);
            }
        });
    }

    pub fn remove() {
        TRAY.with(|t| *t.borrow_mut() = None);
    }

    pub fn set_tooltip(text: &str) {
        TRAY.with(|t| {
            if let Some(h) = &*t.borrow() {
                let _ = h._icon.set_tooltip(Some(text));
            }
        });
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub fn install(_dnd: bool) -> bool {
        false
    }
    pub fn set_dnd(_dnd: bool) {}
    pub fn set_tooltip(_text: &str) {}
    pub fn remove() {}
}

/// Creates the tray icon (once). Returns whether a tray is available.
pub fn install(dnd: bool) -> bool {
    imp::install(dnd)
}

pub fn set_dnd(dnd: bool) {
    imp::set_dnd(dnd)
}

pub fn set_tooltip(text: &str) {
    imp::set_tooltip(text)
}

/// Takes the tray / menu bar icon away (Settings: tray icon off).
pub fn remove() {
    imp::remove()
}

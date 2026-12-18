//! Window settings for the three kinds of windows: the boot (splash) window,
//! the main window, and pop-up notifications.

use iced::window::{self, Level, Position, Settings};
use iced::{Point, Size};

pub const SPLASH: Size = Size::new(300.0, 340.0);
pub const POPUP: Size = Size::new(340.0, 76.0);
/// Most pop-ups shown at once; older ones are closed first.
pub const MAX_POPUPS: usize = 3;
/// Gap from the screen corner, above the taskbar.
const MARGIN: f32 = 16.0;
const TASKBAR: f32 = 48.0;

pub fn splash() -> Settings {
    Settings {
        size: SPLASH,
        position: Position::Centered,
        resizable: false,
        decorations: false,
        icon: crate::tray::window_icon(),
        exit_on_close_request: false,
        #[cfg(windows)]
        platform_specific: window::settings::PlatformSpecific { corner_preference: window::settings::platform::CornerPreference::DoNotRound, ..Default::default() },
        ..Default::default()
    }
}

pub fn main(custom_titlebar: bool) -> Settings {
    Settings {
        size: Size::new(1280.0, 860.0),
        min_size: Some(Size::new(900.0, 560.0)),
        position: Position::Centered,
        decorations: !custom_titlebar,
        icon: crate::tray::window_icon(),
        exit_on_close_request: false,
        #[cfg(windows)]
        platform_specific: window::settings::PlatformSpecific { undecorated_shadow: true, corner_preference: window::settings::platform::CornerPreference::DoNotRound, ..Default::default() },
        ..Default::default()
    }
}

fn corner(slot: usize, monitor: Size) -> Point {
    Point::new(
        monitor.width - POPUP.width - MARGIN,
        monitor.height - TASKBAR - MARGIN - (slot as f32 + 1.0) * (POPUP.height + 8.0),
    )
}

/// Pop-up window for stack position `slot` (0 = lowest). Created hidden and
/// then shown without taking focus (see [`show_without_focus`]).
pub fn popup(slot: usize) -> Settings {
    const POS: [fn(Size, Size) -> Point; MAX_POPUPS] = [|_, m| corner(0, m), |_, m| corner(1, m), |_, m| corner(2, m)];
    Settings {
        size: POPUP,
        position: Position::SpecificWith(POS[slot.min(MAX_POPUPS - 1)]),
        resizable: false,
        decorations: false,
        visible: !cfg!(windows),
        level: Level::AlwaysOnTop,
        icon: crate::tray::window_icon(),
        exit_on_close_request: false,
        #[cfg(windows)]
        platform_specific: window::settings::PlatformSpecific { skip_taskbar: true, undecorated_shadow: true, corner_preference: window::settings::platform::CornerPreference::DoNotRound, ..Default::default() },
        ..Default::default()
    }
}

/// Shows a hidden window without activating it, so a notification never
/// steals focus from whatever the user is doing (a game, a call, typing).
pub fn show_without_focus<T: Send + 'static>(id: window::Id, done: T) -> iced::Task<T> {
    window::run(id, move |w| {
        #[cfg(windows)]
        {
            use raw_window_handle::RawWindowHandle;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNOACTIVATE,
            };
            if let Ok(h) = w.window_handle() {
                if let RawWindowHandle::Win32(h) = h.as_raw() {
                    let hwnd = h.hwnd.get() as windows_sys::Win32::Foundation::HWND;
                    // SAFETY: plain Win32 calls on a live window handle owned by this process.
                    unsafe {
                        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
                    }
                }
            }
        }
        #[cfg(not(windows))]
        let _ = w;
        done
    })
}

/// Starts Kordus with Windows (HKCU Run key). `minimized` adds `--hidden`,
/// which starts in the tray.
#[cfg(windows)]
pub fn set_autostart(enabled: bool, minimized: bool) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let name = wide("Kordus Native");
    if !enabled {
        // SAFETY: valid null-terminated UTF-16 strings.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let cmd = format!("\"{}\"{}", exe.display(), if minimized { " --hidden" } else { "" });
    let value = wide(&cmd);
    // SAFETY: valid strings; the size is in bytes including the terminator.
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr() as *const _, (value.len() * 2) as u32) };
    if r == 0 {
        Ok(())
    } else {
        Err(format!("registry error {r}"))
    }
}

#[cfg(not(windows))]
pub fn set_autostart(_enabled: bool, _minimized: bool) -> Result<(), String> {
    Err("only available on Windows".into())
}

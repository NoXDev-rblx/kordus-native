//! "Rich presence" for the Kordus bio: a status line (custom text, the game
//! or app you are using, or the Spotify song) and an optional local time /
//! uptime line, put above the bio you wrote.
//!
//! The server has no presence field, so this edits your bio. Updates are
//! rate-limited by the caller (never more than one every 20 s).

use std::time::Duration;

/// The fewest seconds between two bio updates.
pub const MIN_INTERVAL: u32 = 20;
/// Visible width of a scrolling status line.
pub const SCROLL_WIDTH: usize = 28;

const STATUS_PREFIXES: [&str; 3] = ["Playing: ", "Listening: ", "Local time: "];

/// Splits a bio into (managed header lines, the user's own bio). The header
/// is the leading status / clock lines followed by one empty line.
pub fn strip_header(bio: &str) -> &str {
    let mut rest = bio;
    let mut any = false;
    loop {
        let (line, after) = match rest.split_once('\n') {
            Some((l, a)) => (l, a),
            None => (rest, ""),
        };
        if STATUS_PREFIXES.iter().any(|p| line.starts_with(p)) {
            any = true;
            rest = after;
            continue;
        }
        if any && line.is_empty() {
            return after;
        }
        return if any { rest } else { bio };
    }
}

/// Builds the full bio: status line(s), an empty line, then the user's bio,
/// cut to `max` characters.
pub fn compose(status: Option<&str>, clock: Option<&str>, base: &str, max: usize) -> String {
    let mut head = String::new();
    if let Some(s) = status {
        head.push_str("Playing: ");
        head.push_str(s);
        head.push('\n');
    }
    if let Some(c) = clock {
        head.push_str("Local time: ");
        head.push_str(c);
        head.push('\n');
    }
    if head.is_empty() {
        return base.chars().take(max).collect();
    }
    if !base.is_empty() {
        head.push('\n');
        head.push_str(base);
    } else {
        head.pop();
    }
    head.chars().take(max).collect()
}

/// One frame of a scrolling line: `text` wraps around with a gap, `step`
/// characters in. Short text is returned as it is.
pub fn marquee(text: &str, step: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= SCROLL_WIDTH {
        return text.to_owned();
    }
    let mut ring = chars.clone();
    ring.extend("   ".chars());
    let n = ring.len();
    (0..SCROLL_WIDTH).map(|i| ring[(step + i) % n]).collect()
}

/// Shortens a line that does not scroll.
pub fn ellipsize(text: &str, width: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= width {
        return text.to_owned();
    }
    let mut s: String = chars[..width.saturating_sub(2)].iter().collect();
    s.push_str("..");
    s
}

/// "22:09 (UTC+01:00) · up 1h 23m"
pub fn clock_line(uptime: Duration, h24: bool) -> String {
    let now = chrono::Local::now();
    let time = if h24 { now.format("%H:%M").to_string() } else { now.format("%-I:%M %p").to_string() };
    let offset = now.format("%:z");
    let mins = uptime.as_secs() / 60;
    let up = if mins >= 60 { format!("{}h {}m", mins / 60, mins % 60) } else { format!("{mins}m") };
    format!("{time} (UTC{offset}) · up {up}")
}

/// "Artist - Song" (Spotify's window title) → "Song - Artist".
pub fn spotify_title(window_title: &str) -> Option<String> {
    let (artist, song) = window_title.split_once(" - ")?;
    if artist.trim().is_empty() || song.trim().is_empty() {
        return None;
    }
    Some(format!("{} - {}", song.trim(), artist.trim()))
}

/// Known apps by executable name (lowercase, without `.exe`).
const KNOWN_APPS: &[(&str, &str)] = &[
    ("godot", "Godot Engine"),
    ("code", "Visual Studio Code"),
    ("devenv", "Visual Studio"),
    ("rider64", "JetBrains Rider"),
    ("idea64", "IntelliJ IDEA"),
    ("pycharm64", "PyCharm"),
    ("clion64", "CLion"),
    ("blender", "Blender"),
    ("unity", "Unity"),
    ("unrealeditor", "Unreal Editor"),
    ("photoshop", "Photoshop"),
    ("krita", "Krita"),
    ("aseprite", "Aseprite"),
    ("fl64", "FL Studio"),
    ("obs64", "OBS Studio"),
    ("davinci resolve", "DaVinci Resolve"),
    ("resolve", "DaVinci Resolve"),
    ("minecraft", "Minecraft"),
    ("robloxplayerbeta", "Roblox"),
    ("fortniteclient-win64-shipping", "Fortnite"),
    ("valorant-win64-shipping", "VALORANT"),
    ("league of legends", "League of Legends"),
    ("osu!", "osu!"),
];

/// Known macOS apps by bundle name (lowercase, without `.app`; a prefix is enough).
const MAC_APPS: &[(&str, &str)] = &[
    ("godot", "Godot Engine"),
    ("visual studio code", "Visual Studio Code"),
    ("xcode", "Xcode"),
    ("rider", "JetBrains Rider"),
    ("intellij idea", "IntelliJ IDEA"),
    ("pycharm", "PyCharm"),
    ("clion", "CLion"),
    ("blender", "Blender"),
    ("unity", "Unity"),
    ("unrealeditor", "Unreal Editor"),
    ("adobe photoshop", "Photoshop"),
    ("krita", "Krita"),
    ("aseprite", "Aseprite"),
    ("fl studio", "FL Studio"),
    ("logic pro", "Logic Pro"),
    ("final cut pro", "Final Cut Pro"),
    ("obs", "OBS Studio"),
    ("davinci resolve", "DaVinci Resolve"),
    ("minecraft", "Minecraft"),
    ("roblox", "Roblox"),
    ("league of legends", "League of Legends"),
    ("osu!", "osu!"),
];

/// The app bundle a macOS executable belongs to: "Godot" for
/// "/Applications/Godot.app/Contents/MacOS/Godot".
fn mac_bundle(path: &str) -> Option<&str> {
    let i = path.find(".app/Contents/MacOS/")?;
    let start = path[..i].rfind('/').map_or(0, |j| j + 1);
    Some(&path[start..i])
}

/// Picks what to show from the running programs: a Steam game first (its
/// folder under `steamapps\common`), then a known app.
pub fn pick_app(processes: &[(String, String)]) -> Option<String> {
    for (exe_path, _title) in processes {
        let lower = exe_path.to_lowercase().replace('/', "\\");
        if let Some(i) = lower.find("\\steamapps\\common\\") {
            let rest = &exe_path[i + "\\steamapps\\common\\".len()..];
            let game = rest.split(['\\', '/']).next().unwrap_or("");
            if !game.is_empty() && !game.eq_ignore_ascii_case("Steamworks Shared") {
                return Some(game.to_owned());
            }
        }
    }
    for (exe_path, _) in processes {
        // macOS: go by the app bundle, ".../Visual Studio Code.app/Contents/MacOS/Electron".
        if let Some(bundle) = mac_bundle(exe_path) {
            let b = bundle.to_lowercase();
            if let Some((_, name)) = MAC_APPS.iter().find(|(k, _)| b == *k || b.starts_with(k)) {
                return Some((*name).to_owned());
            }
            continue;
        }
        let file = exe_path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
        let stem = file.strip_suffix(".exe").unwrap_or(&file);
        if let Some((_, name)) = KNOWN_APPS.iter().find(|(k, _)| *k == stem || (k.len() >= 5 && stem.starts_with(k))) {
            return Some((*name).to_owned());
        }
    }
    None
}

/// What is running, as (executable path, window title) for visible windows.
#[cfg(windows)]
pub fn windows_list() -> Vec<(String, String)> {
    use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible};

    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: lparam is the &mut Vec passed below; hwnd comes from EnumWindows.
        let out = unsafe { &mut *(lparam as *mut Vec<(String, String)>) };
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return 1;
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return 1;
            }
            let mut path = vec![0u16; 1024];
            let mut size = path.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut size);
            CloseHandle(h);
            if ok != 0 {
                out.push((String::from_utf16_lossy(&path[..size as usize]), title));
            }
        }
        1
    }
    let mut out: Vec<(String, String)> = Vec::new();
    // SAFETY: the callback only runs during this call and the Vec outlives it.
    unsafe {
        EnumWindows(Some(each), &mut out as *mut _ as LPARAM);
    }
    out
}

/// macOS: the running programs' executable paths (from `ps`; no window
/// titles, which would need the Screen Recording permission).
#[cfg(target_os = "macos")]
pub fn windows_list() -> Vec<(String, String)> {
    let Ok(out) = std::process::Command::new("/bin/ps").args(["-axo", "comm="]).output() else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout).lines().map(|l| (l.trim().to_owned(), String::new())).filter(|(p, _)| p.starts_with('/')).collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn windows_list() -> Vec<(String, String)> {
    Vec::new()
}

/// The song Spotify is playing (its window title is "Artist - Song" while
/// playing and just "Spotify…" when paused).
#[cfg(not(target_os = "macos"))]
pub fn spotify(windows: &[(String, String)]) -> Option<String> {
    windows.iter().filter(|(p, _)| p.to_lowercase().ends_with("spotify.exe")).find_map(|(_, t)| spotify_title(t))
}

/// macOS: asks Spotify itself, only while it is running. The first time,
/// macOS asks whether Kordus may control Spotify.
#[cfg(target_os = "macos")]
pub fn spotify(processes: &[(String, String)]) -> Option<String> {
    if !processes.iter().any(|(p, _)| p.contains("/Spotify.app/")) {
        return None;
    }
    let script = r#"tell application "Spotify" to if player state is playing then return (artist of current track) & " - " & (name of current track)"#;
    let out = std::process::Command::new("/usr/bin/osascript").args(["-e", script]).output().ok()?;
    spotify_title(String::from_utf8_lossy(&out.stdout).trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trip() {
        let bio = compose(Some("Godot Engine"), Some("22:09 (UTC+01:00) · up 5m"), "my bio\nline 2", 400);
        assert_eq!(bio, "Playing: Godot Engine\nLocal time: 22:09 (UTC+01:00) · up 5m\n\nmy bio\nline 2");
        assert_eq!(strip_header(&bio), "my bio\nline 2");
        assert_eq!(strip_header("plain bio"), "plain bio");
        assert_eq!(compose(None, None, "x", 400), "x");
        assert_eq!(compose(Some("a"), None, "", 400), "Playing: a");
        assert_eq!(strip_header("Playing: a"), "");
    }

    #[test]
    fn mac_apps_by_bundle() {
        let ps = |p: &str| vec![(p.to_owned(), String::new())];
        assert_eq!(pick_app(&ps("/Applications/Visual Studio Code.app/Contents/MacOS/Electron")).as_deref(), Some("Visual Studio Code"));
        assert_eq!(pick_app(&ps("/Applications/Godot.app/Contents/MacOS/Godot")).as_deref(), Some("Godot Engine"));
        assert_eq!(pick_app(&ps("/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder")), None);
        assert_eq!(
            pick_app(&ps("/Users/a/Library/Application Support/Steam/steamapps/common/Buckshot Roulette/Buckshot Roulette.app/Contents/MacOS/Buckshot Roulette")).as_deref(),
            Some("Buckshot Roulette")
        );
    }

    #[test]
    fn marquee_scrolls_and_wraps() {
        let t = "songname - artistname that is long";
        let f0 = marquee(t, 0);
        let f1 = marquee(t, 1);
        assert_eq!(f0.chars().count(), SCROLL_WIDTH);
        assert_eq!(&f0[1..], &f1[..f1.len() - 1]);
        assert_eq!(marquee("short", 5), "short");
    }

    #[test]
    fn spotify_and_apps() {
        assert_eq!(spotify_title("Daft Punk - One More Time").as_deref(), Some("One More Time - Daft Punk"));
        assert_eq!(spotify_title("Spotify Premium"), None);
        let procs = vec![
            ("C:\\Program Files\\Godot\\Godot.exe".to_string(), "Godot".to_string()),
            ("D:\\SteamLibrary\\steamapps\\common\\Buckshot Roulette\\Buckshot Roulette.exe".to_string(), "Buckshot Roulette".to_string()),
        ];
        assert_eq!(pick_app(&procs).as_deref(), Some("Buckshot Roulette"));
        assert_eq!(pick_app(&procs[..1]).as_deref(), Some("Godot Engine"));
    }
}

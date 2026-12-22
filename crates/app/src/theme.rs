//! Visual constants and widget styles taken from the Kordus web client's CSS
//! (see docs/DESIGN_SYSTEM.md).

use iced::widget::{button, container, scrollable, text_editor, text_input};
use iced::{gradient, Background, Border, Color, Degrees, Font, Shadow, Theme, Vector};

pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb8(r, g, b)
}
pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::from_rgba8(r, g, b, a)
}

/// How messages are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// `name: message` (the Kordus web client).
    Kordus,
    /// `[12:34] <name> message` (classic IRC).
    Irc,
    /// Avatar, name and time on a header line, messages grouped (modern chat apps).
    Cozy,
}

/// Every color and font a theme can change.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub name: &'static str,
    pub page: Color,
    pub bg: Color,
    pub panel: Color,
    pub border: Color,
    pub hbord: Color,
    pub fg: Color,
    pub muted: Color,
    pub strong: Color,
    pub active: Color,
    pub danger: Color,
    pub danger_active: Color,
    pub online: Color,
    pub away: Color,
    pub announce: Color,
    pub error: Color,
    pub motd: Color,
    pub connecting: Color,
    pub unread: Color,
    pub admin_mark: Color,
    pub mod_mark: Color,
    pub link: Color,
    pub bio: Color,
    pub hover_row: Color,
    pub banned_bg: Color,
    /// Side panels (rooms / users): gradient top and bottom, and their text.
    pub side_top: Color,
    pub side_bottom: Color,
    pub side_fg: Color,
    /// Panel title bars.
    pub title_top: Color,
    pub title_bottom: Color,
    /// Selected list item background (None: the Kordus gradient).
    pub selected: Option<Color>,
    /// Button hover background and text.
    pub hover_bg: Color,
    pub hover_fg: Color,
    pub radius: f32,
    pub sans: bool,
    pub layout: Layout,
    /// Light background: user name colors are darkened for contrast.
    pub light: bool,
    pub shadow: bool,
}

pub const KORDUS: Palette = Palette {
    name: "Kordus",
    page: rgb(0, 0, 0),
    bg: rgb(0x18, 0x18, 0x18),
    panel: rgb(0x06, 0x06, 0x06),
    border: rgba(0x88, 0x88, 0x88, 0xBB as f32 / 255.0),
    hbord: rgb(0xAA, 0xAA, 0xAA),
    fg: rgb(0xDC, 0xDC, 0xDC),
    muted: rgb(0x88, 0x88, 0x88),
    strong: rgb(0xFF, 0xFF, 0xFF),
    active: rgb(0xAA, 0xAA, 0xAA),
    danger: rgb(0xFF, 0x00, 0x00),
    danger_active: rgb(0xAA, 0x00, 0x00),
    online: rgb(0x1A, 0xA0, 0x00),
    away: rgb(0xA0, 0xA0, 0x00),
    announce: rgb(0xE4, 0xBA, 0x00),
    error: rgb(0xFF, 0x00, 0x00),
    motd: rgb(0xB1, 0xB1, 0xB1),
    connecting: rgb(0x00, 0xFF, 0x00),
    unread: rgb(0x88, 0x00, 0x00),
    admin_mark: rgb(0x88, 0x00, 0x00),
    mod_mark: rgb(0x00, 0x88, 0x00),
    link: rgb(0x9E, 0x9E, 0xFF),
    bio: rgb(0xCC, 0xCC, 0xCC),
    hover_row: rgba(0xFF, 0xFF, 0xFF, 0x22 as f32 / 255.0),
    banned_bg: rgb(0x8B, 0x00, 0x00),
    side_top: rgb(0x18, 0x18, 0x18),
    side_bottom: rgb(0, 0, 0),
    side_fg: rgb(0xDC, 0xDC, 0xDC),
    title_top: rgb(0x33, 0x33, 0x33),
    title_bottom: rgb(0, 0, 0),
    selected: None,
    hover_bg: rgb(0xFF, 0xFF, 0xFF),
    hover_fg: rgb(0, 0, 0),
    radius: 2.0,
    sans: false,
    layout: Layout::Kordus,
    light: false,
    shadow: true,
};

/// Green phosphor terminal.
pub const TERMINAL: Palette = Palette {
    name: "Terminal",
    page: rgb(0, 0, 0),
    bg: rgb(0x02, 0x0A, 0x04),
    panel: rgb(0, 0, 0),
    border: rgb(0x1F, 0x7A, 0x3A),
    hbord: rgb(0x33, 0xCC, 0x66),
    fg: rgb(0x4A, 0xF6, 0x7E),
    muted: rgb(0x23, 0x8A, 0x45),
    strong: rgb(0xB6, 0xFF, 0xC9),
    active: rgb(0x1F, 0x7A, 0x3A),
    danger: rgb(0xFF, 0x55, 0x55),
    danger_active: rgb(0xAA, 0x22, 0x22),
    online: rgb(0x4A, 0xF6, 0x7E),
    away: rgb(0xD8, 0xD8, 0x4A),
    announce: rgb(0xE8, 0xFF, 0x6A),
    error: rgb(0xFF, 0x55, 0x55),
    motd: rgb(0x8A, 0xD8, 0x9E),
    connecting: rgb(0x4A, 0xF6, 0x7E),
    unread: rgb(0x0E, 0x4A, 0x22),
    admin_mark: rgb(0xFF, 0x55, 0x55),
    mod_mark: rgb(0x4A, 0xF6, 0x7E),
    link: rgb(0x6A, 0xE8, 0xFF),
    bio: rgb(0x8A, 0xD8, 0x9E),
    hover_row: rgba(0x4A, 0xF6, 0x7E, 0.12),
    banned_bg: rgb(0x5A, 0x00, 0x00),
    side_top: rgb(0x02, 0x10, 0x06),
    side_bottom: rgb(0, 0, 0),
    side_fg: rgb(0x4A, 0xF6, 0x7E),
    title_top: rgb(0x06, 0x24, 0x10),
    title_bottom: rgb(0, 0, 0),
    selected: Some(rgb(0x06, 0x30, 0x14)),
    hover_bg: rgb(0x4A, 0xF6, 0x7E),
    hover_fg: rgb(0, 0, 0),
    radius: 0.0,
    sans: false,
    layout: Layout::Kordus,
    light: false,
    shadow: false,
};

/// Classic IRC client: grey window chrome, white chat, `<nick>` lines.
pub const IRC: Palette = Palette {
    name: "IRC Classic",
    page: rgb(0xD4, 0xD0, 0xC8),
    bg: rgb(0xD4, 0xD0, 0xC8),
    panel: rgb(0xFF, 0xFF, 0xFF),
    border: rgb(0x80, 0x80, 0x80),
    hbord: rgb(0x40, 0x40, 0x40),
    fg: rgb(0, 0, 0),
    muted: rgb(0x60, 0x60, 0x60),
    strong: rgb(0, 0, 0),
    active: rgb(0xA0, 0xA0, 0xA0),
    danger: rgb(0xC0, 0x00, 0x00),
    danger_active: rgb(0x80, 0x00, 0x00),
    online: rgb(0x00, 0x93, 0x00),
    away: rgb(0x80, 0x80, 0x00),
    announce: rgb(0x00, 0x00, 0x7F),
    error: rgb(0xC0, 0x00, 0x00),
    motd: rgb(0x00, 0x7F, 0x7F),
    connecting: rgb(0x00, 0x93, 0x00),
    unread: rgb(0xC0, 0x00, 0x00),
    admin_mark: rgb(0xC0, 0x00, 0x00),
    mod_mark: rgb(0x00, 0x93, 0x00),
    link: rgb(0x00, 0x00, 0xFC),
    bio: rgb(0x20, 0x20, 0x20),
    hover_row: rgba(0x00, 0x00, 0x80, 0.08),
    banned_bg: rgb(0xFF, 0xC0, 0xC0),
    side_top: rgb(0xFF, 0xFF, 0xFF),
    side_bottom: rgb(0xFF, 0xFF, 0xFF),
    side_fg: rgb(0, 0, 0),
    title_top: rgb(0x00, 0x00, 0x80),
    title_bottom: rgb(0x10, 0x84, 0xD0),
    selected: Some(rgb(0x00, 0x00, 0x80)),
    hover_bg: rgb(0x00, 0x00, 0x80),
    hover_fg: rgb(0xFF, 0xFF, 0xFF),
    radius: 0.0,
    sans: false,
    layout: Layout::Irc,
    light: true,
    shadow: false,
};

/// Dark grey with a blurple accent, like modern gaming chat apps.
pub const BLURPLE: Palette = Palette {
    name: "Blurple",
    page: rgb(0x1E, 0x1F, 0x22),
    bg: rgb(0x1E, 0x1F, 0x22),
    panel: rgb(0x31, 0x33, 0x38),
    border: rgb(0x1E, 0x1F, 0x22),
    hbord: rgb(0x3F, 0x41, 0x47),
    fg: rgb(0xDB, 0xDE, 0xE1),
    muted: rgb(0x94, 0x9B, 0xA4),
    strong: rgb(0xF2, 0xF3, 0xF5),
    active: rgb(0x40, 0x42, 0x49),
    danger: rgb(0xDA, 0x37, 0x3C),
    danger_active: rgb(0xA1, 0x28, 0x29),
    online: rgb(0x23, 0xA5, 0x59),
    away: rgb(0xF0, 0xB2, 0x32),
    announce: rgb(0xF0, 0xB2, 0x32),
    error: rgb(0xF2, 0x3F, 0x43),
    motd: rgb(0xB5, 0xBA, 0xC1),
    connecting: rgb(0x23, 0xA5, 0x59),
    unread: rgb(0xF2, 0x3F, 0x43),
    admin_mark: rgb(0xF2, 0x3F, 0x43),
    mod_mark: rgb(0x23, 0xA5, 0x59),
    link: rgb(0x00, 0xA8, 0xFC),
    bio: rgb(0xDB, 0xDE, 0xE1),
    hover_row: rgba(0x2E, 0x30, 0x35, 1.0),
    banned_bg: rgb(0x8B, 0x1A, 0x1D),
    side_top: rgb(0x2B, 0x2D, 0x31),
    side_bottom: rgb(0x2B, 0x2D, 0x31),
    side_fg: rgb(0x94, 0x9B, 0xA4),
    title_top: rgb(0x31, 0x33, 0x38),
    title_bottom: rgb(0x31, 0x33, 0x38),
    selected: Some(rgb(0x40, 0x42, 0x49)),
    hover_bg: rgb(0x58, 0x65, 0xF2),
    hover_fg: rgb(0xFF, 0xFF, 0xFF),
    radius: 4.0,
    sans: true,
    layout: Layout::Cozy,
    light: false,
    shadow: false,
};

/// Purple sidebar and a white chat area, like workplace chat apps.
pub const AUBERGINE: Palette = Palette {
    name: "Aubergine",
    page: rgb(0x3F, 0x0E, 0x40),
    bg: rgb(0x3F, 0x0E, 0x40),
    panel: rgb(0xFF, 0xFF, 0xFF),
    border: rgb(0xDD, 0xDD, 0xDD),
    hbord: rgb(0xCF, 0xCF, 0xCF),
    fg: rgb(0x1D, 0x1C, 0x1D),
    muted: rgb(0x61, 0x60, 0x61),
    strong: rgb(0x1D, 0x1C, 0x1D),
    active: rgb(0xE8, 0xE8, 0xE8),
    danger: rgb(0xE0, 0x1E, 0x5A),
    danger_active: rgb(0xA0, 0x10, 0x40),
    online: rgb(0x2B, 0xAC, 0x76),
    away: rgb(0xEC, 0xB2, 0x2E),
    announce: rgb(0x12, 0x64, 0xA3),
    error: rgb(0xE0, 0x1E, 0x5A),
    motd: rgb(0x61, 0x60, 0x61),
    connecting: rgb(0x2B, 0xAC, 0x76),
    unread: rgb(0xE0, 0x1E, 0x5A),
    admin_mark: rgb(0xE0, 0x1E, 0x5A),
    mod_mark: rgb(0x2B, 0xAC, 0x76),
    link: rgb(0x12, 0x64, 0xA3),
    bio: rgb(0x1D, 0x1C, 0x1D),
    hover_row: rgba(0xF8, 0xF8, 0xF8, 1.0),
    banned_bg: rgb(0xFF, 0xD6, 0xE0),
    side_top: rgb(0x3F, 0x0E, 0x40),
    side_bottom: rgb(0x3F, 0x0E, 0x40),
    side_fg: rgb(0xCF, 0xC3, 0xCF),
    title_top: rgb(0x35, 0x0D, 0x36),
    title_bottom: rgb(0x35, 0x0D, 0x36),
    selected: Some(rgb(0x11, 0x64, 0xA3)),
    hover_bg: rgb(0x11, 0x64, 0xA3),
    hover_fg: rgb(0xFF, 0xFF, 0xFF),
    radius: 6.0,
    sans: true,
    layout: Layout::Cozy,
    light: true,
    shadow: false,
};

pub const THEMES: [Palette; 5] = [KORDUS, TERMINAL, IRC, BLURPLE, AUBERGINE];

static CURRENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static TWEAKS: std::sync::RwLock<Tweaks> = std::sync::RwLock::new(Tweaks::NONE);
static LIVE: std::sync::RwLock<Palette> = std::sync::RwLock::new(KORDUS);

/// The user's changes on top of a theme (Settings > Appearance > Customize).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tweaks {
    pub accent: Option<Color>,
    pub background: Option<Color>,
    pub text: Option<Color>,
    /// 0 theme default, 1 square, 2 rounded, 3 round.
    pub corners: u8,
    pub text_size: f32,
    /// 0 compact, 1 normal, 2 roomy.
    pub density: u8,
    /// 0 theme default, 1 sans-serif, 2 monospace.
    pub font: u8,
    /// 0.6–1.0; below 1 the window shows what is behind it (macOS).
    pub opacity: f32,
    pub avatars: bool,
}

impl Tweaks {
    pub const NONE: Tweaks =
        Tweaks { accent: None, background: None, text: None, corners: 0, text_size: 13.0, density: 1, font: 0, opacity: 1.0, avatars: true };

    pub fn from_look(l: &kordus_storage::Look) -> Self {
        Tweaks {
            accent: l.accent.as_deref().and_then(parse_hex),
            background: l.background.as_deref().and_then(parse_hex),
            text: l.text.as_deref().and_then(parse_hex),
            corners: l.corners.min(3),
            text_size: l.text_size.clamp(10.0, 20.0),
            density: l.density.min(2),
            font: l.font.min(2),
            opacity: if cfg!(target_os = "macos") { (l.opacity.clamp(60, 100) as f32) / 100.0 } else { 1.0 },
            avatars: l.avatars,
        }
    }
}

/// `#rrggbb` or `rrggbb` to a color.
pub fn parse_hex(s: &str) -> Option<Color> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

fn lum(c: Color) -> f32 {
    0.299 * c.r + 0.587 * c.g + 0.114 * c.b
}

/// A theme with the user's tweaks applied.
pub fn build(base: Palette, t: &Tweaks) -> Palette {
    let mut p = base;
    if let Some(bg) = t.background {
        let light = lum(bg) > 0.5;
        let darker = |k: f32| mix(bg, if light { rgb(0x80, 0x80, 0x80) } else { rgb(0, 0, 0) }, k);
        let lighter = |k: f32| mix(bg, if light { rgb(255, 255, 255) } else { rgb(0x60, 0x60, 0x60) }, k);
        p.bg = bg;
        p.page = darker(0.45);
        p.panel = darker(0.25);
        p.side_top = lighter(0.12);
        p.side_bottom = darker(0.15);
        p.title_top = lighter(0.2);
        p.title_bottom = bg;
        p.hover_row = lighter(0.18);
        p.hover_bg = lighter(0.3);
        p.light = light;
        if t.text.is_none() && light != base.light {
            let fg = if light { rgb(0x1d, 0x1c, 0x1d) } else { rgb(0xdc, 0xdc, 0xdc) };
            p.fg = fg;
            p.strong = if light { rgb(0, 0, 0) } else { rgb(255, 255, 255) };
            p.side_fg = fg;
            p.hover_fg = fg;
            p.muted = mix(fg, bg, 0.45);
            p.border = mix(fg, bg, 0.7);
        }
    }
    if let Some(fg) = t.text {
        p.fg = fg;
        p.side_fg = fg;
        p.hover_fg = fg;
        p.strong = mix(fg, if p.light { rgb(0, 0, 0) } else { rgb(255, 255, 255) }, 0.5);
        p.muted = mix(fg, p.bg, 0.45);
        p.border = mix(fg, p.bg, 0.7);
    }
    if let Some(a) = t.accent {
        p.active = a;
        p.link = a;
        p.unread = a;
        p.hbord = a;
        p.selected = Some(mix(a, p.bg, 0.55));
    }
    match t.corners {
        1 => p.radius = 0.0,
        2 => p.radius = 6.0,
        3 => p.radius = 12.0,
        _ => {}
    }
    match t.font {
        1 => p.sans = true,
        2 => p.sans = false,
        _ => {}
    }
    if t.opacity < 1.0 {
        for c in [&mut p.page, &mut p.bg, &mut p.panel, &mut p.side_top, &mut p.side_bottom, &mut p.title_top, &mut p.title_bottom] {
            c.a *= t.opacity;
        }
    }
    p
}

fn rebuild() {
    let t = *TWEAKS.read().unwrap();
    *LIVE.write().unwrap() = build(THEMES[current()], &t);
}

pub fn set_theme(i: usize) {
    CURRENT.store(i.min(THEMES.len() - 1), std::sync::atomic::Ordering::Relaxed);
    rebuild();
}

pub fn set_tweaks(t: Tweaks) {
    *TWEAKS.write().unwrap() = t;
    rebuild();
}

pub fn tweaks() -> Tweaks {
    *TWEAKS.read().unwrap()
}

pub fn current() -> usize {
    CURRENT.load(std::sync::atomic::Ordering::Relaxed)
}

/// The active palette: the chosen theme with the user's tweaks.
pub fn pal() -> Palette {
    *LIVE.read().unwrap()
}

/// Message text size.
#[allow(non_snake_case)]
pub fn TEXT_SIZE() -> f32 {
    tweaks().text_size
}

/// Space between messages.
pub fn message_spacing() -> f32 {
    [0.0, 2.0, 8.0][tweaks().density.min(2) as usize]
}

macro_rules! colors {
    ($($name:ident => $field:ident),* $(,)?) => {
        $(
            #[allow(non_snake_case)]
            #[inline]
            pub fn $name() -> Color {
                pal().$field
            }
        )*
    };
}

colors! {
    PAGE => page, BG => bg, PANEL => panel, BORDER => border, HBORD => hbord, FG => fg, MUTED => muted,
    WHITE => strong, ACTIVE => active, DANGER => danger, DANGER_ACTIVE => danger_active, ONLINE => online,
    AWAY => away, ANNOUNCE => announce, ERROR => error, MOTD => motd, CONNECTING => connecting, UNREAD => unread,
    ADMIN_MARK => admin_mark, MOD_MARK => mod_mark, LINK => link, BIO => bio, HOVER_ROW => hover_row,
    BANNED_BG => banned_bg, SIDE_FG => side_fg,
}

/// User name color, darkened on light themes so pale names stay readable.
pub fn name_color(c: Color) -> Color {
    if !pal().light {
        return c;
    }
    let lum = 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
    if lum < 0.55 {
        c
    } else {
        let k = 0.55 / lum;
        Color::from_rgb(c.r * k, c.g * k, c.b * k)
    }
}

pub const SIDE_WIDTH: f32 = 256.0; // 16rem
pub const COMPOSER_HEIGHT: f32 = 144.0; // 9rem
pub const GAP: f32 = 16.0;

/// Body font: monospace, or the system UI font on sans themes.
#[allow(non_snake_case)]
pub fn MONO() -> Font {
    if pal().sans {
        SANS
    } else {
        Font::MONOSPACE
    }
}

#[allow(non_snake_case)]
pub fn MONO_BOLD() -> Font {
    Font { weight: iced::font::Weight::Bold, ..MONO() }
}

/// The system UI font: Segoe UI on Windows, Helvetica Neue on macOS; other
/// systems fall back to their sans-serif.
#[cfg(target_os = "macos")]
pub const SANS: Font = Font::with_name("Helvetica Neue");
#[cfg(not(target_os = "macos"))]
pub const SANS: Font = Font::with_name("Segoe UI");
pub const FIXED: Font = Font::MONOSPACE;

/// The "bank" heading font (F25 Bank Printer), loaded at runtime from the
/// Kordus server. Falls back to monospace until it is available.
pub fn bank(name: Option<&'static str>) -> Font {
    match name {
        Some(n) => Font::with_name(n),
        None => MONO_BOLD(),
    }
}

fn vgrad(top: Color, bottom: Color) -> Background {
    Background::Gradient(gradient::Linear::new(Degrees(180.0)).add_stop(0.0, top).add_stop(1.0, bottom).into())
}

fn border(color: Color, width: f32, radius: f32) -> Border {
    Border { color, width, radius: radius.into() }
}

const PANEL_SHADOW: Shadow = Shadow { color: rgba(0, 0, 0, 0.4), offset: Vector::new(8.0, 8.0), blur_radius: 3.0 };

// ---- containers --------------------------------------------------------

pub fn frame(_: &Theme) -> container::Style {
    container::Style { background: Some(BG().into()), text_color: Some(FG()), ..Default::default() }
}

pub fn page(_: &Theme) -> container::Style {
    container::Style { background: Some(PAGE().into()), text_color: Some(FG()), ..Default::default() }
}

/// Rooms / users side panel.
pub fn side_panel(_: &Theme) -> container::Style {
    let p = pal();
    let (a, b) = (p.side_top, p.side_bottom);
    let mid = Color::from_rgb((a.r + b.r) / 2.0, (a.g + b.g) / 2.0, (a.b + b.b) / 2.0);
    container::Style {
        background: Some(Background::Gradient(
            gradient::Linear::new(Degrees(180.0)).add_stop(0.0, a).add_stop(0.075, a).add_stop(0.45, mid).add_stop(0.825, b).add_stop(1.0, b).into(),
        )),
        border: border(BORDER(), 1.0, p.radius),
        shadow: if p.shadow { PANEL_SHADOW } else { Shadow::default() },
        text_color: Some(p.side_fg),
        ..Default::default()
    }
}

/// Messages / composer panel.
pub fn panel(_: &Theme) -> container::Style {
    container::Style { background: Some(PANEL().into()), border: border(BORDER(), 1.0, pal().radius), text_color: Some(FG()), ..Default::default() }
}

/// `h2` title bar of a panel.
pub fn title_bar(_: &Theme) -> container::Style {
    let p = pal();
    let fg = if p.light && p.layout == Layout::Irc { Color::WHITE } else if p.light { p.side_fg } else { p.fg };
    container::Style { background: Some(vgrad(p.title_top, p.title_bottom)), text_color: Some(fg), ..Default::default() }
}

/// Inner bordered article of the messages panel.
pub fn article(_: &Theme) -> container::Style {
    container::Style { border: border(HBORD(), 1.0, 1.0), ..Default::default() }
}

pub fn rule_line(_: &Theme) -> container::Style {
    container::Style { background: Some(BORDER().into()), ..Default::default() }
}

pub fn dotted_rule(_: &Theme) -> container::Style {
    container::Style { background: Some(MUTED().into()), ..Default::default() }
}

pub fn hbord_line(_: &Theme) -> container::Style {
    container::Style { background: Some(HBORD().into()), ..Default::default() }
}

pub fn hovered_message(_: &Theme) -> container::Style {
    container::Style { background: Some(HOVER_ROW().into()), ..Default::default() }
}

pub fn modal(_: &Theme) -> container::Style {
    let p = pal();
    if p.layout == Layout::Kordus {
        return side_panel(&Theme::Dark);
    }
    container::Style {
        background: Some(p.panel.into()),
        border: border(p.border, 1.0, p.radius),
        shadow: PANEL_SHADOW,
        text_color: Some(p.fg),
        ..Default::default()
    }
}

pub fn backdrop(_: &Theme) -> container::Style {
    container::Style { background: Some(rgba(0, 0, 0, 0.27).into()), ..Default::default() }
}

/// The glowing login box.
pub fn login_box(_: &Theme) -> container::Style {
    container::Style {
        background: Some(PAGE().into()),
        border: border(rgb(0x5C, 0x5C, 0x5C), 1.0, 0.0),
        shadow: Shadow { color: rgba(255, 255, 255, 0.13), offset: Vector::ZERO, blur_radius: 64.0 },
        text_color: Some(MUTED()),
        ..Default::default()
    }
}

pub fn user_card(role: kordus_api::Role) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let top = match role {
            kordus_api::Role::User => rgb(0x22, 0x22, 0x22),
            kordus_api::Role::Moderator => rgb(0x00, 0x44, 0x00),
            kordus_api::Role::Administrator => rgb(0x44, 0x00, 0x00),
        };
        container::Style {
            background: Some(if pal().layout == Layout::Kordus { vgrad(top, rgb(0, 0, 0)) } else { PANEL().into() }),
            border: border(BORDER(), 1.0, 0.0),
            text_color: Some(FG()),
            ..Default::default()
        }
    }
}

pub fn avatar_frame(_: &Theme) -> container::Style {
    container::Style { border: border(BORDER(), 1.0, pal().radius), background: Some(PANEL().into()), ..Default::default() }
}

pub fn role_banner(role: kordus_api::Role) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let (a, b) = match role {
            kordus_api::Role::Moderator => (rgb(0x00, 0x8B, 0x00), rgb(0x10, 0x3B, 0x10)),
            _ => (rgb(0x8B, 0x00, 0x00), rgb(0x3B, 0x10, 0x10)),
        };
        container::Style { background: Some(vgrad(a, b)), border: border(rgb(0x57, 0x57, 0x57), 1.0, 0.0), text_color: Some(WHITE()), ..Default::default() }
    }
}

pub fn dot(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(color.into()), border: border(color, 0.0, 5.0), ..Default::default() }
}

pub fn status_line(banned: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: if banned { Some(BANNED_BG().into()) } else { None },
        text_color: Some(FG()),
        ..Default::default()
    }
}

pub fn commands_popup(_: &Theme) -> container::Style {
    container::Style { background: Some(PANEL().into()), border: border(HBORD(), 1.0, pal().radius), text_color: Some(FG()), ..Default::default() }
}

pub fn notice(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Color { a: 0.92, ..PANEL() }.into()),
        border: border(color, 1.0, pal().radius),
        text_color: Some(color),
        ..Default::default()
    }
}

pub fn game_icon(owned: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        border: border(if owned { rgba(255, 255, 255, 0.4) } else { rgba(255, 255, 255, 0.27) }, 1.0, 2.0),
        ..Default::default()
    }
}

// ---- buttons ----------------------------------------------------------

/// Flat footer/header buttons: transparent, white on hover, grey when pressed.
pub fn flat_button(_: &Theme, status: button::Status) -> button::Style {
    let (bg, fg) = match status {
        button::Status::Hovered => (Some(pal().hover_bg.into()), pal().hover_fg),
        button::Status::Pressed => (Some(ACTIVE().into()), pal().hover_fg),
        button::Status::Disabled => (None, MUTED()),
        button::Status::Active => (None, Color::TRANSPARENT),
    };
    // Active text inherits the surrounding container's colour (side panels differ).
    let fg = if fg == Color::TRANSPARENT { if pal().light { pal().side_fg } else { FG() } } else { fg };
    button::Style { background: bg, text_color: fg, border: border(Color::TRANSPARENT, 0.0, pal().radius), shadow: Shadow::default(), snap: true }
}

/// Bordered dialog buttons (`.modal button`).
pub fn dialog_button(danger: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, fg) = match (status, danger) {
            (button::Status::Hovered, false) => (Some(pal().hover_bg.into()), pal().hover_fg),
            (button::Status::Pressed, false) => (Some(ACTIVE().into()), pal().hover_fg),
            (button::Status::Hovered, true) => (Some(DANGER().into()), Color::WHITE),
            (button::Status::Pressed, true) => (Some(DANGER_ACTIVE().into()), Color::WHITE),
            (button::Status::Disabled, _) => (None, MUTED()),
            _ => (None, FG()),
        };
        button::Style { background: bg, text_color: fg, border: border(BORDER(), 1.0, pal().radius), shadow: Shadow::default(), snap: true }
    }
}

/// Room and user list buttons.
pub fn list_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let p = pal();
        if let Some(sel) = p.selected {
            let light_text = p.light && p.layout != Layout::Irc;
            let (bg, fg) = if selected {
                (Some(sel.into()), if p.layout == Layout::Irc || light_text { Color::WHITE } else { p.strong })
            } else if hovered {
                (Some(Color { a: 0.5, ..sel }.into()), if light_text { Color::WHITE } else { p.side_fg })
            } else {
                (None, p.side_fg)
            };
            return button::Style { background: bg, text_color: fg, border: border(Color::TRANSPARENT, 0.0, p.radius), shadow: Shadow::default(), snap: true };
        }
        button::Style {
            background: Some(vgrad(rgb(0x22, 0x22, 0x22), rgb(0, 0, 0))),
            text_color: FG(),
            border: border(if selected || hovered { HBORD() } else { BORDER() }, 1.0, 0.0),
            shadow: if selected {
                Shadow { color: rgb(0x44, 0x44, 0x44), offset: Vector::ZERO, blur_radius: 3.0 }
            } else {
                Shadow::default()
            },
            snap: true,
        }
    }
}

/// Outset composer buttons (SEND / B / I / U).
pub fn outset_button(_: &Theme, status: button::Status) -> button::Style {
    let (bg, fg, edge) = match status {
        button::Status::Hovered => (Some(pal().hover_bg.into()), pal().hover_fg, HBORD()),
        button::Status::Pressed => (Some(ACTIVE().into()), pal().hover_fg, BORDER()),
        _ => (None, FG(), BORDER()),
    };
    let w = if pal().layout == Layout::Kordus { 2.0 } else { 1.0 };
    button::Style { background: bg, text_color: fg, border: border(edge, w, pal().radius), shadow: Shadow::default(), snap: true }
}

/// Small hover buttons on messages (`report`, `delete`).
pub fn message_button(_: &Theme, status: button::Status) -> button::Style {
    let (bg, fg) = match status {
        button::Status::Hovered => (pal().hover_bg, pal().hover_fg),
        button::Status::Pressed => (ACTIVE(), pal().hover_fg),
        _ => (PANEL(), FG()),
    };
    button::Style { background: Some(bg.into()), text_color: fg, border: border(BORDER(), 1.0, pal().radius), shadow: Shadow::default(), snap: true }
}

/// Clickable text (usernames, links).
pub fn text_button(color: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: None,
        text_color: if matches!(status, button::Status::Hovered) { LINK() } else { color },
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn swatch(color: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(color.into()),
        text_color: PAGE(),
        border: border(if matches!(status, button::Status::Hovered) { WHITE() } else { rgb(0xEE, 0xEE, 0xEE) }, if matches!(status, button::Status::Hovered) { 3.0 } else { 1.0 }, 0.0),
        shadow: Shadow::default(),
        snap: true,
    }
}

// ---- inputs ------------------------------------------------------------

pub fn editor(_: &Theme, status: text_editor::Status) -> text_editor::Style {
    let focused = matches!(status, text_editor::Status::Focused { .. });
    text_editor::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: border(if focused { HBORD() } else { Color::TRANSPARENT }, 1.0, 2.0),
        placeholder: MUTED(),
        value: FG(),
        selection: rgba(0x88, 0x88, 0x88, 0.6),
    }
}

pub fn boxed_editor(_: &Theme, status: text_editor::Status) -> text_editor::Style {
    let focused = matches!(status, text_editor::Status::Focused { .. });
    text_editor::Style {
        background: Background::Color(PANEL()),
        border: border(if focused { HBORD() } else { BORDER() }, 1.0, 2.0),
        placeholder: MUTED(),
        value: FG(),
        selection: rgba(0x88, 0x88, 0x88, 0.6),
    }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(PANEL()),
        border: border(if focused { HBORD() } else { BORDER() }, 1.0, 2.0),
        icon: FG(),
        placeholder: MUTED(),
        value: FG(),
        selection: rgba(0x88, 0x88, 0x88, 0.6),
    }
}

pub fn scrollbar(_: &Theme, status: scrollable::Status) -> scrollable::Style {
    let hovered = matches!(status, scrollable::Status::Hovered { is_vertical_scrollbar_hovered: true, .. } | scrollable::Status::Dragged { .. });
    let rail = scrollable::Rail {
        background: None,
        border: border(if pal().layout == Layout::Kordus { HBORD() } else { Color::TRANSPARENT }, 1.0, 0.0),
        scroller: scrollable::Scroller {
            background: Background::Color(if hovered { DANGER() } else if pal().layout == Layout::Kordus { FG() } else { MUTED() }),
            border: border(PANEL(), 2.0, pal().radius),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(PAGE()),
            border: border(HBORD(), 1.0, 0.0),
            shadow: Shadow::default(),
            icon: FG(),
        },
    }
}

/// Parses `#rrggbb` (and `hsl(...)` is not sent by the server: it stores colors as hex).
pub fn parse_color(s: Option<&str>) -> Color {
    s.and_then(|s| s.parse::<Color>().ok()).unwrap_or(MUTED())
}

/// HSL → Color for the color picker preview (server receives the `h,s,l` triplet).
pub fn hsl(h: f32, s: f32, l: f32) -> Color {
    let s = s / 100.0;
    let l = l / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h % 360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    Color::from_rgb(r + m, g + m, b + m)
}

pub fn check_box(_: &Theme, st: iced::widget::checkbox::Status) -> iced::widget::checkbox::Style {
    use iced::widget::checkbox::Status;
    let p = pal();
    let (checked, hovered) = match st {
        Status::Active { is_checked } => (is_checked, false),
        Status::Hovered { is_checked } => (is_checked, true),
        Status::Disabled { is_checked } => (is_checked, false),
    };
    let accent = if p.layout == Layout::Kordus { p.fg } else { p.link };
    iced::widget::checkbox::Style {
        background: if checked { accent.into() } else { p.page.into() },
        icon_color: if checked { p.page } else { p.fg },
        border: border(if hovered { p.link } else { p.border }, 1.0, (p.radius / 2.0).min(3.0)),
        text_color: None,
    }
}

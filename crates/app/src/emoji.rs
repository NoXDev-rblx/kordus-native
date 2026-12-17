//! Twemoji support: the bundled colour font, splitting text into emoji /
//! non-emoji runs (so emoji are always drawn with Twemoji), and the picker's
//! emoji list.
//!
//! The font is the user-supplied Twemoji 16.0.1 converted to COLRv0 by
//! `tools/twemoji_colr0.py` (the text renderer draws COLRv0 colour glyphs).
//! Twemoji graphics: (c) Twitter, Inc and other contributors, CC-BY 4.0.
//! Emoji names: unicode-emoji-json (MIT).

use std::collections::HashSet;
use std::sync::OnceLock;

use iced::Font;

pub const FONT_BYTES: &[u8] = include_bytes!("../assets/Twemoji.ttf");
pub const FONT: Font = Font::with_name("Twemoji");
const DATA: &str = include_str!("../assets/emoji.tsv");

pub struct Group {
    pub name: &'static str,
    pub emojis: Vec<(&'static str, &'static str)>,
}

/// Emoji grouped as in Unicode's emoji-test ordering (skin-tone variants excluded).
pub fn groups() -> &'static [Group] {
    static G: OnceLock<Vec<Group>> = OnceLock::new();
    G.get_or_init(|| {
        let mut out: Vec<Group> = Vec::new();
        for line in DATA.lines() {
            if let Some(name) = line.strip_prefix('@') {
                out.push(Group { name, emojis: Vec::new() });
            } else if let (Some((e, n)), Some(g)) = (line.split_once('\t'), out.last_mut()) {
                g.emojis.push((e, n));
            }
        }
        out
    })
}

/// Case-insensitive name search over all groups.
pub fn search(query: &str) -> Vec<(&'static str, &'static str)> {
    let q = query.trim().to_lowercase();
    groups()
        .iter()
        .flat_map(|g| g.emojis.iter().copied())
        .filter(|(_, n)| n.contains(&q))
        .collect()
}

/// Code points the font has glyphs for.
fn coverage() -> &'static HashSet<char> {
    static C: OnceLock<HashSet<char>> = OnceLock::new();
    C.get_or_init(|| {
        let mut set = HashSet::new();
        if let Ok(face) = ttf_parser::Face::parse(FONT_BYTES, 0) {
            if let Some(cmap) = face.tables().cmap {
                for st in cmap.subtables {
                    if st.is_unicode() {
                        st.codepoints(|cp| {
                            if let Some(c) = char::from_u32(cp) {
                                set.insert(c);
                            }
                        });
                    }
                }
            }
        }
        set
    })
}

/// BMP characters whose default presentation is emoji (Unicode
/// `Emoji_Presentation=Yes`). Other BMP symbols stay text unless followed by U+FE0F.
fn bmp_default_emoji(c: char) -> bool {
    matches!(c as u32,
        0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE |
        0x2614..=0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB |
        0x26BD..=0x26BE | 0x26C4..=0x26C5 | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3 |
        0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E |
        0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B..=0x2B1C |
        0x2B50 | 0x2B55)
}

fn is_modifier(c: char) -> bool {
    matches!(c as u32, 0xFE0F | 0x20E3 | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F)
}

fn is_regional(c: char) -> bool {
    matches!(c as u32, 0x1F1E6..=0x1F1FF)
}

/// Whether `c` starts an emoji, given the character after it.
fn starts_emoji(c: char, next: Option<char>) -> bool {
    let explicit = matches!(next, Some('\u{FE0F}') | Some('\u{20E3}'));
    if c.is_ascii() {
        // Keycaps: `1️⃣`, `#️⃣` — only with an explicit sequence.
        return explicit && (c.is_ascii_digit() || c == '#' || c == '*');
    }
    if is_modifier(c) || c == '\u{200D}' || !coverage().contains(&c) {
        return false;
    }
    if (c as u32) >= 0x1F000 {
        return true;
    }
    explicit || bmp_default_emoji(c)
}

/// Splits text into runs; `true` marks an emoji run.
pub fn split(text: &str) -> Vec<(&str, bool)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out: Vec<(&str, bool)> = Vec::new();
    let mut run_start = 0;
    let mut run_emoji = false;
    let mut i = 0;
    while i < chars.len() {
        let (pos, c) = chars[i];
        let next = chars.get(i + 1).map(|x| x.1);
        if starts_emoji(c, next) {
            // Extend over the whole emoji sequence.
            let mut j = i + 1;
            if is_regional(c) && next.is_some_and(is_regional) {
                j += 1;
            }
            loop {
                match chars.get(j).map(|x| x.1) {
                    Some(m) if is_modifier(m) => j += 1,
                    Some('\u{200D}') if chars.get(j + 1).is_some_and(|x| coverage().contains(&x.1)) => j += 2,
                    _ => break,
                }
            }
            if !run_emoji && pos > run_start {
                out.push((&text[run_start..pos], false));
                run_start = pos;
            }
            run_emoji = true;
            i = j;
            continue;
        }
        if run_emoji {
            out.push((&text[run_start..pos], true));
            run_start = pos;
            run_emoji = false;
        }
        i += 1;
    }
    if run_start < text.len() {
        out.push((&text[run_start..], run_emoji));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_emoji_runs() {
        assert_eq!(split("hi 😀 there"), vec![("hi ", false), ("😀", true), (" there", false)]);
        assert_eq!(split("👍🏽👨‍👩‍👧!"), vec![("👍🏽👨‍👩‍👧", true), ("!", false)]);
        assert_eq!(split("🇵🇱"), vec![("🇵🇱", true)]);
        assert_eq!(split("a1#*©"), vec![("a1#*©", false)]);
        assert_eq!(split("1️⃣x"), vec![("1️⃣", true), ("x", false)]);
        assert_eq!(split("❤️"), vec![("❤️", true)]);
        assert_eq!(split("plain"), vec![("plain", false)]);
    }

    #[test]
    fn picker_data_loads() {
        let g = groups();
        assert_eq!(g.len(), 9);
        assert!(g[0].emojis.len() > 100);
        assert!(search("thumbs up").iter().any(|(e, _)| *e == "👍"));
    }
}

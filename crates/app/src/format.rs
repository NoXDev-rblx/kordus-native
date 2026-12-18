//! Message text formatting, ported from the web client's `applyFormatting`:
//! `**bold**`, `*italic*`, `_italic_`, `__underline__`, `\` escapes, and the
//! `%user%` / `%mention%` placeholders filled from `extra.users`.

use kordus_api::{User, UserId};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Piece {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Set for user links / mentions.
    pub user: Option<UserId>,
    pub mention: bool,
    /// A mention of the signed-in user (highlighted).
    pub mention_me: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fmt {
    Italic,     // *
    Bold,       // **
    ItalicU,    // _
    Underline,  // __
}

impl Fmt {
    fn marker(self) -> &'static str {
        match self {
            Fmt::Italic => "*",
            Fmt::Bold => "**",
            Fmt::ItalicU => "_",
            Fmt::Underline => "__",
        }
    }
    const ORDER: [Fmt; 4] = [Fmt::Italic, Fmt::Bold, Fmt::ItalicU, Fmt::Underline];
    fn idx(self) -> usize {
        Self::ORDER.iter().position(|f| *f == self).unwrap()
    }
}

#[derive(Debug, Clone)]
enum Tok {
    Text(String),
    Toggle(Fmt),
}

fn tokenize(src: &str) -> Vec<Tok> {
    let chars: Vec<char> = src.chars().collect();
    let mut toks: Vec<Tok> = Vec::new();
    let mut open = [false; 4];
    let push_text = |toks: &mut Vec<Tok>, s: &str| match toks.last_mut() {
        Some(Tok::Text(t)) => t.push_str(s),
        _ => toks.push(Tok::Text(s.to_owned())),
    };
    let mut last_out: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            i += 1;
            let Some(&next) = chars.get(i) else { continue };
            if !"*_/@\\".contains(next) || last_out == Some('¯') {
                push_text(&mut toks, "\\");
            }
            push_text(&mut toks, &next.to_string());
            last_out = Some(next);
            i += 1;
            continue;
        }
        if c == '*' || c == '_' {
            let next: String = chars.get(i..(i + 2).min(chars.len())).map(|s| s.iter().collect()).unwrap_or_default();
            let next_is_fmt = matches!(next.as_str(), "*" | "**" | "_" | "__");
            let mut found = None;
            for f in Fmt::ORDER {
                let k = f.marker();
                if (k.len() == 2 && next == k) || (!next_is_fmt && c.to_string() == k) {
                    found = Some(f);
                    break;
                }
            }
            if let Some(f) = found {
                open[f.idx()] = !open[f.idx()];
                toks.push(Tok::Toggle(f));
                i += f.marker().len();
                last_out = None;
                continue;
            }
        }
        push_text(&mut toks, &c.to_string());
        last_out = Some(c);
        i += 1;
    }
    // Unclosed formats: the last opening marker becomes literal text again.
    for f in Fmt::ORDER {
        if open[f.idx()] {
            if let Some(pos) = toks.iter().rposition(|t| matches!(t, Tok::Toggle(g) if *g == f)) {
                toks[pos] = Tok::Text(f.marker().to_owned());
            }
        }
    }
    toks
}

/// Formats a message into styled pieces.
pub fn format(text: &str, users: Option<&[User]>, me: UserId) -> Vec<Piece> {
    let mut state = [false; 4];
    let mut pieces: Vec<Piece> = Vec::new();
    for t in tokenize(text) {
        match t {
            Tok::Toggle(f) => state[f.idx()] = !state[f.idx()],
            Tok::Text(s) => {
                let base = Piece {
                    text: String::new(),
                    bold: state[Fmt::Bold.idx()],
                    italic: state[Fmt::Italic.idx()] || state[Fmt::ItalicU.idx()],
                    underline: state[Fmt::Underline.idx()],
                    ..Default::default()
                };
                pieces.push(Piece { text: s, ..base });
            }
        }
    }
    let Some(users) = users else { return merge(pieces) };
    // Replace placeholders in order of appearance.
    let mut queue = users.iter();
    let mut out = Vec::new();
    for p in pieces {
        let mut rest = p.text.as_str();
        loop {
            let u = rest.find("%user%").map(|i| (i, "%user%", false));
            let m = rest.find("%mention%").map(|i| (i, "%mention%", true));
            let next = match (u, m) {
                (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
                (a, b) => a.or(b),
            };
            let Some((i, tag, is_mention)) = next else {
                if !rest.is_empty() {
                    out.push(Piece { text: rest.to_owned(), ..p.clone() });
                }
                break;
            };
            if i > 0 {
                out.push(Piece { text: rest[..i].to_owned(), ..p.clone() });
            }
            match queue.next() {
                Some(user) => {
                    let name = user.name.clone().unwrap_or_default();
                    out.push(Piece {
                        text: if is_mention { format!("@{name}") } else { name },
                        user: user.id,
                        mention: is_mention,
                        mention_me: is_mention && user.id == Some(me),
                        ..p.clone()
                    });
                }
                None => out.push(Piece {
                    text: if is_mention { "@user".into() } else { tag.to_owned() },
                    ..p.clone()
                }),
            }
            rest = &rest[i + tag.len()..];
        }
    }
    merge(out)
}

fn merge(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::with_capacity(pieces.len());
    for p in pieces.into_iter().filter(|p| !p.text.is_empty()) {
        if let Some(last) = out.last_mut() {
            if last.user.is_none() && p.user.is_none() && last.bold == p.bold && last.italic == p.italic && last.underline == p.underline {
                last.text.push_str(&p.text);
                continue;
            }
        }
        out.push(p);
    }
    out
}

/// Splits a reply made by [`crate::app::reply_text`]: `*Reply to @name "quote"*`
/// on the first line, then the message. Returns (name, quote, rest).
pub fn split_reply(text: &str) -> Option<(&str, &str, &str)> {
    let (first, rest) = text.split_once('\n')?;
    let inner = first.trim().strip_prefix("*Reply to @")?.strip_suffix('*')?;
    let (name, quoted) = inner.split_once(' ')?;
    let quote = quoted.strip_prefix('"')?.strip_suffix('"')?;
    if name.is_empty() {
        return None;
    }
    Some((name, quote, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(v: &[Piece]) -> String {
        v.iter().map(|p| p.text.as_str()).collect()
    }

    #[test]
    fn bold_italic_underline() {
        let p = format("a **b** *c* _d_ __e__", None, 0);
        assert_eq!(plain(&p), "a b c d e");
        assert!(p.iter().any(|x| x.text == "b" && x.bold));
        assert!(p.iter().any(|x| x.text == "c" && x.italic));
        assert!(p.iter().any(|x| x.text == "d" && x.italic));
        assert!(p.iter().any(|x| x.text == "e" && x.underline));
    }

    #[test]
    fn unclosed_marker_stays_literal() {
        assert_eq!(plain(&format("2 * 3 = 6", None, 0)), "2 * 3 = 6");
        assert_eq!(plain(&format("snake_case", None, 0)), "snake_case");
    }

    #[test]
    fn escapes() {
        assert_eq!(plain(&format(r"\*not italic\*", None, 0)), "*not italic*");
        assert_eq!(plain(&format(r"¯\_(ツ)_/¯", None, 0)), r"¯\_(ツ)_/¯");
        assert_eq!(plain(&format(r"a\nb", None, 0)), r"a\nb");
    }

    #[test]
    fn placeholders() {
        let users = vec![
            User { id: Some(80), name: Some("San2244".into()), ..Default::default() },
        ];
        let p = format("%mention% i LOVE that actually.", Some(&users), 80);
        assert_eq!(p[0].text, "@San2244");
        assert!(p[0].mention_me);
        assert_eq!(plain(&p), "@San2244 i LOVE that actually.");
        let p = format("%user% adds a floor", Some(&users), 1);
        assert_eq!(p[0].text, "San2244");
        assert_eq!(p[0].user, Some(80));
        assert!(!p[0].mention_me);
    }

    #[test]
    fn missing_user_for_placeholder() {
        // Observed: "%user% shoots  - BANG!" with users [shooter, {}]
        let users = vec![User { id: Some(1), name: Some("KNOX".into()), ..Default::default() }, User::default()];
        assert_eq!(plain(&format("%user% shoots %user% - BANG!", Some(&users), 0)), "KNOX shoots  - BANG!");
    }

    #[test]
    fn reply_round_trip() {
        let t = crate::app::reply_text("Tester", "Hi bro how you do...", "good, you?");
        assert_eq!(t, "*Reply to @Tester \"Hi bro how you do...\"*\ngood, you?");
        assert_eq!(split_reply(&t), Some(("Tester", "Hi bro how you do...", "good, you?")));
        assert_eq!(split_reply("hello\nworld"), None);
        let long = "x".repeat(370);
        let r = crate::app::reply_text("a", &"q".repeat(40), &long);
        assert!(r.chars().count() <= 400 && r.starts_with("*Reply to @a"));
        assert_eq!(crate::app::reply_text("a", "q", &"y".repeat(399)), "y".repeat(399));
    }
}

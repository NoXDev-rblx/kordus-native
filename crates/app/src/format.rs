//! Message formatting lives in kordus-core, shared with the terminal client.
pub use kordus_core::format::*;

#[cfg(test)]
mod tests {
    use super::*;
    use kordus_api::User;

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

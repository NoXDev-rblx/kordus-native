//! Inline previews for imgur links. Only single images can be shown without
//! imgur's API (albums/galleries need an API key), so those stay plain links.
//! Images are downloaded straight from i.imgur.com, downscaled once and kept
//! in memory.

use iced::widget::image as iced_image;

/// Longest side of a stored preview, in pixels (2× the on-screen size, for HiDPI).
const STORE_MAX: u32 = 720;
/// Largest download accepted.
const MAX_BYTES: usize = 20 * 1024 * 1024;
/// At most this many previews per message.
const PER_MESSAGE: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Embed {
    /// The link as written in the message (opened on click).
    pub link: String,
    /// Direct image URL to fetch.
    pub image: String,
}

#[derive(Debug, Clone)]
pub enum State {
    Loading,
    Ready { handle: iced_image::Handle, width: u32, height: u32 },
    Failed,
}

fn is_id(s: &str) -> bool {
    (5..=10).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Maps one URL to a direct image URL, if it is a single imgur image.
pub fn direct_image(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let rest = rest.split(['?', '#']).next()?.trim_end_matches('/');
    let (host, path) = rest.split_once('/')?;
    match host {
        "i.imgur.com" => {
            let (id, ext) = path.rsplit_once('.')?;
            if !is_id(id) {
                return None;
            }
            match ext.to_ascii_lowercase().as_str() {
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => Some(format!("https://i.imgur.com/{id}.{ext}")),
                // Videos: use imgur's still thumbnail.
                "gifv" | "mp4" | "webm" => Some(format!("https://i.imgur.com/{id}l.jpg")),
                _ => None,
            }
        }
        "imgur.com" | "www.imgur.com" | "m.imgur.com" => {
            // Single-image page: imgur.com/<id>. Albums (/a/), galleries, tags and users are skipped.
            if path.contains('/') || !is_id(path) {
                return None;
            }
            Some(format!("https://i.imgur.com/{path}.jpg"))
        }
        _ => None,
    }
}

/// Imgur images linked in a message.
pub fn find(text: &str) -> Vec<Embed> {
    let mut out: Vec<Embed> = Vec::new();
    for word in text.split_whitespace() {
        let word = word.trim_matches(|c: char| matches!(c, '<' | '>' | '(' | ')' | '"' | '\'' | ',' | '!'));
        if let Some(image) = direct_image(word) {
            if !out.iter().any(|e| e.image == image) {
                out.push(Embed { link: word.to_owned(), image });
            }
            if out.len() == PER_MESSAGE {
                break;
            }
        }
    }
    out
}

/// Downloads and downscales one image.
pub async fn fetch(client: reqwest::Client, url: String) -> State {
    let resp = match client.get(&url).send().await {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!(%url, error = %e, "imgur fetch failed");
            return State::Failed;
        }
    };
    // Removed images redirect to imgur's "removed" placeholder; treat as missing.
    if !resp.status().is_success() {
        return State::Failed;
    }
    if resp.content_length().is_some_and(|n| n as usize > MAX_BYTES) {
        return State::Failed;
    }
    let Ok(bytes) = resp.bytes().await else { return State::Failed };
    if bytes.len() > MAX_BYTES {
        return State::Failed;
    }
    tokio::task::spawn_blocking(move || decode(&bytes)).await.unwrap_or(State::Failed)
}

fn decode(bytes: &[u8]) -> State {
    let Ok(img) = image::load_from_memory(bytes) else { return State::Failed };
    let img = if img.width() > STORE_MAX || img.height() > STORE_MAX { img.thumbnail(STORE_MAX, STORE_MAX) } else { img };
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    State::Ready { handle: iced_image::Handle::from_rgba(width, height, rgba.into_raw()), width, height }
}

/// On-screen size for a preview: at most `max_w`×`max_h`, never upscaled.
pub fn display_size(width: u32, height: u32, max_w: f32, max_h: f32) -> (f32, f32) {
    let (w, h) = (width as f32, height as f32);
    let scale = (max_w / w).min(max_h / h).min(1.0);
    (w * scale, h * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_imgur_links() {
        assert_eq!(direct_image("https://i.imgur.com/AbC123x.png").as_deref(), Some("https://i.imgur.com/AbC123x.png"));
        assert_eq!(direct_image("https://imgur.com/AbC123x").as_deref(), Some("https://i.imgur.com/AbC123x.jpg"));
        assert_eq!(direct_image("http://i.imgur.com/AbC123x.gifv").as_deref(), Some("https://i.imgur.com/AbC123xl.jpg"));
        assert_eq!(direct_image("https://imgur.com/a/AbC123x"), None);
        assert_eq!(direct_image("https://imgur.com/gallery/AbC123x"), None);
        assert_eq!(direct_image("https://example.com/AbC123x.png"), None);
        assert_eq!(direct_image("https://i.imgur.com/../x.png"), None);
    }

    #[test]
    fn finds_links_in_text() {
        let e = find("look (https://i.imgur.com/AbC123x.jpg) and https://imgur.com/ZZZZZ!");
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].link, "https://i.imgur.com/AbC123x.jpg");
        assert_eq!(e[1].image, "https://i.imgur.com/ZZZZZ.jpg");
    }

    #[test]
    fn sizes_fit_without_upscaling() {
        assert_eq!(display_size(100, 50, 360.0, 280.0), (100.0, 50.0));
        assert_eq!(display_size(720, 360, 360.0, 280.0), (360.0, 180.0));
    }
}

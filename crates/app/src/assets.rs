//! Runtime assets. Kordus's own artwork (logo, heading font, game icons, side
//! banner) is downloaded from kordusclient.com the same way the website loads
//! it, then cached on disk. Nothing of theirs is bundled in the executable.

use std::path::{Path, PathBuf};

use kordus_api::{avatar_url, GAMES};
use tracing::{debug, warn};

#[derive(Debug, Clone)]
pub struct Paths {
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Paths {
    pub fn discover() -> Self {
        let (root, root_cache) = Self::roots();
        let (data, cache) = match server_dir() {
            Some(d) => (root.join("servers").join(&d), root_cache.join("servers").join(&d)),
            None => (root, root_cache),
        };
        let _ = std::fs::create_dir_all(&data);
        let _ = std::fs::create_dir_all(cache.join("avatars"));
        let _ = std::fs::create_dir_all(cache.join("static"));
        Self { data, cache }
    }

    /// The data folder for kordusclient.com (and where server.txt lives).
    pub fn roots() -> (PathBuf, PathBuf) {
        match directories::ProjectDirs::from("", "", "Kordus Native") {
            Some(d) => (d.data_local_dir().to_path_buf(), d.cache_dir().to_path_buf()),
            None => (PathBuf::from("kordus-native-data"), PathBuf::from("kordus-native-data/cache")),
        }
    }

    pub fn database(&self) -> PathBuf {
        self.data.join("kordus.sqlite3")
    }

    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }
}

/// A folder name for a custom server's data (accounts, cache), or None for kordusclient.com.
pub fn server_dir() -> Option<String> {
    let s = kordus_api::server();
    (!s.is_official()).then(|| s.host.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect())
}

/// The server chosen in Settings (server.txt next to the main database), if any.
pub fn saved_server() -> Option<kordus_api::Server> {
    let text = std::fs::read_to_string(Paths::roots().0.join("server.txt")).ok()?;
    kordus_api::Server::parse(text.lines().next()?).ok().filter(|s| !s.is_official())
}

pub fn save_server(s: Option<&kordus_api::Server>) -> std::io::Result<()> {
    let p = Paths::roots().0.join("server.txt");
    match s.filter(|s| !s.is_official()) {
        Some(s) => std::fs::write(p, format!("{}\n", s.base_url)),
        None => match std::fs::remove_file(p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

#[derive(Debug, Clone, Default)]
pub struct AssetBytes {
    pub bank_font: Option<Vec<u8>>,
    pub logo_svg: Option<Vec<u8>>,
    pub banner: Option<Vec<u8>>,
    pub steam_button: Option<Vec<u8>>,
    pub game_icons: Vec<(i64, Vec<u8>)>,
}

async fn cached(client: &reqwest::Client, url: &str, file: &Path) -> Option<Vec<u8>> {
    if let Ok(b) = tokio::fs::read(file).await {
        if !b.is_empty() {
            return Some(b);
        }
    }
    match kordus_api::http::fetch_bytes(client, url).await {
        Ok(b) => {
            if let Err(e) = tokio::fs::write(file, &b).await {
                warn!(error = %e, "could not cache asset");
            }
            Some(b)
        }
        Err(e) => {
            debug!(%url, error = %e, "asset unavailable");
            None
        }
    }
}

pub async fn load_static(client: reqwest::Client, paths: Paths) -> AssetBytes {
    let dir = paths.cache.join("static");
    let (u1, f1) = (format!("{}/static/F25_Bank_Printer.ttf", kordus_api::base_url()), dir.join("F25_Bank_Printer.ttf"));
    let (u2, f2) = (format!("{}/static/banner.png", kordus_api::base_url()), dir.join("banner.png"));
    let (u3, f3) = (format!("{}/static/sits_small.png", kordus_api::base_url()), dir.join("sits_small.png"));
    let f4 = dir.join("logo.svg");
    let font = cached(&client, &u1, &f1);
    let banner = cached(&client, &u2, &f2);
    let steam = cached(&client, &u3, &f3);
    let logo = logo(&client, &f4);
    let (bank_font, banner, steam_button, logo_svg) = tokio::join!(font, banner, steam, logo);
    let mut game_icons = Vec::new();
    for (id, _, slug) in GAMES {
        if let Some(b) = cached(&client, &format!("{}/static/icons/{slug}.png", kordus_api::base_url()), &dir.join(format!("{slug}.png"))).await {
            game_icons.push((id, b));
        }
    }
    AssetBytes { bank_font, logo_svg, banner, steam_button, game_icons }
}

/// The KORDUS CLIENT logo is an inline SVG (CSS mask) on the login page.
async fn logo(client: &reqwest::Client, file: &Path) -> Option<Vec<u8>> {
    if let Ok(b) = tokio::fs::read(file).await {
        return Some(b);
    }
    let html = client.get(format!("{}/login", kordus_api::base_url())).send().await.ok()?.text().await.ok()?;
    let svg = extract_logo(&html)?;
    let _ = tokio::fs::write(file, &svg).await;
    Some(svg)
}

pub fn extract_logo(html: &str) -> Option<Vec<u8>> {
    let marker = "--logo:url('data:image/svg+xml,";
    let start = html.find(marker)? + marker.len();
    let end = start + html[start..].find("')")?;
    let raw = percent_encoding::percent_decode_str(&html[start..end]).decode_utf8().ok()?.into_owned();
    // The site paints the mask with a light-to-dark metallic gradient.
    let open_end = raw.find('>')? + 1;
    let (head, body) = raw.split_at(open_end);
    let close = body.rfind("</svg>")?;
    let svg = format!(
        "{head}<defs><linearGradient id=\"kn\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#f1f1f1\"/><stop offset=\"0.5\" stop-color=\"#b7b7b7\"/><stop offset=\"1\" stop-color=\"#575757\"/></linearGradient></defs><g fill=\"url(#kn)\" opacity=\"0.85\">{}</g></svg>",
        &body[..close]
    );
    Some(svg.into_bytes())
}

/// Reads the family name of a font so it can be selected by name.
pub fn font_family(bytes: &[u8]) -> Option<String> {
    let face = ttf_parser::Face::parse(bytes, 0).ok()?;
    face.names()
        .into_iter()
        .filter(|n| n.name_id == ttf_parser::name_id::FAMILY)
        .find_map(|n| n.to_string())
}

fn valid_hash(h: &str) -> bool {
    !h.is_empty() && h.len() <= 64 && h.chars().all(|c| c.is_ascii_hexdigit())
}

pub async fn avatar(client: reqwest::Client, paths: Paths, hash: String) -> Option<Vec<u8>> {
    if !valid_hash(&hash) {
        return None;
    }
    cached(&client, &avatar_url(&hash), &paths.cache.join("avatars").join(format!("{hash}.jpg"))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_logo_from_login_page() {
        let html = r#"<style>:root{--logo: linear-gradient(#0000,#0000);} .x{--logo:url('data:image/svg+xml,<svg version="1.1" viewBox="0 0 914 236" xmlns="http://www.w3.org/2000/svg"><path d="m0 0"/></svg>');}</style>"#;
        let svg = String::from_utf8(extract_logo(html).unwrap()).unwrap();
        assert!(svg.starts_with("<svg version=\"1.1\""));
        assert!(svg.contains("<g fill=\"url(#kn)\""));
        assert!(svg.ends_with("</g></svg>"));
    }

    #[test]
    fn rejects_bad_avatar_hashes() {
        assert!(valid_hash("958ed802a618f24d205697961e2a0f8fcbcde89e"));
        assert!(!valid_hash("../../etc"));
        assert!(!valid_hash(""));
    }
}

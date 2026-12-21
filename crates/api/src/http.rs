//! Plain HTTP calls the web client makes outside the socket:
//! loading `/` (session check + `me`), `/logout`, `/takeout` and static assets.

use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, COOKIE, LOCATION, SET_COOKIE};
use reqwest::redirect::Policy;
use tracing::debug;

use crate::models::{Me, Role};
use crate::{ApiError, Result, USER_AGENT};

/// Build the shared client. Redirects are not followed so a redirect to `/login`
/// can be recognised as an expired session.
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .expect("TLS backend available")
}

#[derive(Clone)]
pub struct KordusHttp {
    client: reqwest::Client,
    cookie: String,
}

impl std::fmt::Debug for KordusHttp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KordusHttp").field("cookie", &"<redacted>").finish()
    }
}

/// Result of loading the app page.
#[derive(Debug, Clone)]
pub struct SessionCheck {
    pub me: Me,
    /// Present when the server rotated cookies; must be persisted.
    pub updated_cookie: Option<String>,
}

impl KordusHttp {
    pub fn new(client: reqwest::Client, cookie: String) -> Self {
        Self { client, cookie }
    }

    pub fn cookie(&self) -> &str {
        &self.cookie
    }

    fn headers(&self) -> Result<HeaderMap> {
        let mut h = HeaderMap::new();
        h.insert(COOKIE, HeaderValue::from_str(&self.cookie).map_err(|_| ApiError::SessionExpired)?);
        Ok(h)
    }

    /// Loads `/`. A redirect (to `/login`) means the session is gone.
    pub async fn check_session(&mut self) -> Result<SessionCheck> {
        debug!("GET /");
        let resp = self.client.get(format!("{}/", crate::base_url())).headers(self.headers()?).send().await?;
        let status = resp.status();
        let updated = merge_set_cookies(&self.cookie, resp.headers());
        if status.is_redirection() {
            let loc = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()).unwrap_or("");
            debug!(location = loc, "redirected");
            return Err(ApiError::SessionExpired);
        }
        if !status.is_success() {
            return Err(ApiError::Http(status.as_u16()));
        }
        let body = resp.text().await?;
        let me = parse_me(&body).ok_or_else(|| ApiError::Protocol("signed-in page did not contain the user".into()))?;
        if let Some(c) = &updated {
            self.cookie = c.clone();
        }
        Ok(SessionCheck { me, updated_cookie: updated })
    }

    /// Ends the server session (same as the Log out button).
    pub async fn logout(&self) -> Result<()> {
        debug!("GET /logout");
        let resp = self.client.get(format!("{}/logout", crate::base_url())).headers(self.headers()?).send().await?;
        if resp.status().is_success() || resp.status().is_redirection() {
            Ok(())
        } else {
            Err(ApiError::Http(resp.status().as_u16()))
        }
    }

    /// Downloads the data takeout. Returns (suggested file name, bytes).
    pub async fn takeout(&self) -> Result<(String, Vec<u8>)> {
        debug!("GET /takeout");
        let resp = self.client.get(format!("{}/takeout", crate::base_url())).headers(self.headers()?).send().await?;
        if resp.status().is_redirection() {
            return Err(ApiError::SessionExpired);
        }
        if !resp.status().is_success() {
            return Err(ApiError::Http(resp.status().as_u16()));
        }
        let name = resp
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split("filename=").nth(1))
            .map(|s| s.trim_matches(|c| c == '"' || c == ';').replace(['/', '\\'], "_"))
            .unwrap_or_else(|| {
                let ext = match resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) {
                    Some(t) if t.contains("json") => "json",
                    Some(t) if t.contains("zip") => "zip",
                    Some(t) if t.contains("html") => "html",
                    _ => "bin",
                };
                format!("kordus-takeout.{ext}")
            });
        Ok((name, resp.bytes().await?.to_vec()))
    }
}

/// Fetches a public asset such as `/static/F25_Bank_Printer.ttf`.
pub async fn fetch_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        return Err(ApiError::Http(resp.status().as_u16()));
    }
    Ok(resp.bytes().await?.to_vec())
}

/// Applies `Set-Cookie` headers onto a `Cookie` header value.
/// Returns `None` if nothing changed.
pub fn merge_set_cookies(cookie: &str, headers: &HeaderMap) -> Option<String> {
    let mut jar: Vec<(String, String)> = cookie
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let mut changed = false;
    for sc in headers.get_all(SET_COOKIE).iter().filter_map(|v| v.to_str().ok()) {
        let first = sc.split(';').next().unwrap_or("");
        let Some((k, v)) = first.trim().split_once('=') else { continue };
        let expired = v.is_empty()
            || sc.to_ascii_lowercase().contains("max-age=0")
            || sc.to_ascii_lowercase().contains("expires=thu, 01 jan 1970");
        jar.retain(|(name, _)| name != k);
        if !expired {
            jar.push((k.to_owned(), v.to_owned()));
        }
        changed = true;
    }
    changed.then(|| jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "))
}

/// Extracts `const me = { id: …, name: "…", role: …, banned: … };` from the page.
pub fn parse_me(html: &str) -> Option<Me> {
    let start = html.find("const me = {")? + "const me = {".len();
    let end = start + html[start..].find('}')?;
    let body = &html[start..end];
    let (mut id, mut name, mut role, mut banned) = (None, None, Role::User, None);
    for line in body.split(['\n', ',']) {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim().trim_end_matches(',');
        let val: Option<serde_json::Value> = serde_json::from_str(v).ok();
        match k.trim() {
            "id" => id = val.and_then(|v| v.as_i64()),
            "name" => name = val.and_then(|v| v.as_str().map(str::to_owned)),
            "role" => role = val.and_then(|v| v.as_i64()).map(Role::from).unwrap_or_default(),
            "banned" => banned = val.and_then(|v| v.as_f64()),
            _ => {}
        }
    }
    Some(Me { id: id?, name: name?, role, banned })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_me_block_as_observed() {
        let html = r#"    const me = {
        id: 325,
        name: "wylotdev",
        role: 0,
        banned: 1793466807.76243,
    };"#;
        let me = parse_me(html).unwrap();
        assert_eq!(me.id, 325);
        assert_eq!(me.name, "wylotdev");
        assert_eq!(me.role, Role::User);
        assert_eq!(me.banned, Some(1793466807.76243));
    }

    #[test]
    fn parses_me_with_null_ban() {
        let me = parse_me("const me = {id: 7, name: \"a.b\", role: 2, banned: null};").unwrap();
        assert_eq!(me.role, Role::Administrator);
        assert_eq!(me.banned, None);
    }

    #[test]
    fn login_page_has_no_me() {
        assert!(parse_me("<html>Sign in through STEAM</html>").is_none());
    }

    #[test]
    fn merges_cookies() {
        let mut h = HeaderMap::new();
        h.append(SET_COOKIE, HeaderValue::from_static("session=new; HttpOnly; Path=/"));
        h.append(SET_COOKIE, HeaderValue::from_static("old=; Max-Age=0"));
        let out = merge_set_cookies("session=a; old=b; remember_token=c", &h).unwrap();
        assert_eq!(out, "remember_token=c; session=new");
        assert!(merge_set_cookies("a=b", &HeaderMap::new()).is_none());
    }
}

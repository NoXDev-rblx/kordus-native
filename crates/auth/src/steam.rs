//! Native "Sign in through Steam" for Kordus.
//!
//! 1. Steam QR sign-in (IAuthenticationService) — approved in the Steam mobile app.
//! 2. finalizelogin + token transfer → steamcommunity.com session cookie (in memory only).
//! 3. Kordus's OpenID request is opened and its confirmation form submitted,
//!    exactly like pressing "Sign In" on Steam's page.
//! 4. The `/callback` redirect yields the Kordus session cookie, which is then
//!    verified by loading `/`. Steam credentials are dropped afterwards.

use std::sync::Arc;
use std::time::Duration;

use kordus_api::http::{self as khttp, KordusHttp};
use kordus_api::{ApiError, Me, USER_AGENT};
use reqwest::cookie::Jar;
use reqwest::header::{HeaderMap, HeaderValue, LOCATION, ORIGIN, REFERER};
use reqwest::redirect::Policy;
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;
use tracing::{debug, info};

use crate::Secret;

const STEAM_API: &str = "https://api.steampowered.com/IAuthenticationService";
const COMMUNITY: &str = "https://steamcommunity.com";
const FINALIZE: &str = "https://login.steampowered.com/jwt/finalizelogin";

/// Kordus's own OpenID request, copied verbatim from its login page.
/// Steam's OpenID request for the Kordus server in use (realm and `/callback` on it).
pub fn kordus_openid_url() -> String {
    openid_url(kordus_api::base_url())
}

fn openid_url(base: &str) -> String {
    let enc = base.replace(':', "%3A");
    format!("https://steamcommunity.com/openid/login?openid.claimed_id=http://specs.openid.net/auth/2.0/identifier_select&openid.identity=http://specs.openid.net/auth/2.0/identifier_select&openid.mode=checkid_setup&openid.ns=http://specs.openid.net/auth/2.0&openid.realm={enc}&openid.return_to={enc}/callback")
}

#[derive(Debug, Error)]
pub enum LoginError {
    #[error("network error: {0}")]
    Network(String),
    #[error("Steam returned an error ({0})")]
    Steam(String),
    #[error("the QR code expired, a new one is needed")]
    Expired,
    #[error("Steam did not show the Kordus sign-in confirmation: {0}")]
    OpenId(String),
    #[error("Kordus refused the sign-in: {0}")]
    Kordus(String),
}

impl From<reqwest::Error> for LoginError {
    fn from(e: reqwest::Error) -> Self {
        LoginError::Network(e.without_url().to_string())
    }
}

#[derive(Debug, Clone)]
pub struct QrChallenge {
    pub client_id: String,
    pub request_id: String,
    pub challenge_url: String,
    pub interval: Duration,
}

#[derive(Debug, Clone)]
pub enum PollStatus {
    Waiting,
    /// Steam rotated the QR code; display this URL instead.
    NewChallenge(String),
    Approved { refresh_token: Secret, account_name: String },
}

/// Outcome of a full sign-in.
#[derive(Debug, Clone)]
pub struct KordusLogin {
    pub me: Me,
    /// `Cookie` header for kordusclient.com.
    pub cookie: Secret,
}

pub struct SteamQrLogin {
    steam: reqwest::Client,
    jar: Arc<Jar>,
}

impl Default for SteamQrLogin {
    fn default() -> Self {
        Self::new()
    }
}

fn as_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

impl SteamQrLogin {
    pub fn new() -> Self {
        let jar = Arc::new(Jar::default());
        let mut headers = HeaderMap::new();
        headers.insert(ORIGIN, HeaderValue::from_static(COMMUNITY));
        headers.insert(REFERER, HeaderValue::from_static("https://steamcommunity.com/"));
        let steam = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .cookie_provider(jar.clone())
            .default_headers(headers)
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .expect("TLS backend available");
        Self { steam, jar }
    }

    async fn api(&self, method: &str, form: &[(&str, &str)]) -> Result<Value, LoginError> {
        let resp = self.steam.post(format!("{STEAM_API}/{method}/v1")).form(form).send().await?;
        let eresult = resp.headers().get("x-eresult").and_then(|v| v.to_str().ok()).unwrap_or("1").to_owned();
        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if eresult == "9" || eresult == "27" {
            // FileNotFound / Expired: the auth session is gone.
            return Err(LoginError::Expired);
        }
        if eresult != "1" || !status.is_success() {
            return Err(LoginError::Steam(format!("{method}: EResult {eresult}, HTTP {}", status.as_u16())));
        }
        Ok(body.get("response").cloned().unwrap_or(Value::Null))
    }

    /// Starts a QR session. Show `challenge_url` as a QR code.
    pub async fn begin(&self) -> Result<QrChallenge, LoginError> {
        self.begin_as("Kordus Native").await
    }

    /// Like [`begin`](Self::begin), with the app name the Steam app shows
    /// when it asks to approve the sign-in.
    pub async fn begin_as(&self, device_name: &str) -> Result<QrChallenge, LoginError> {
        let r = self
            .api(
                "BeginAuthSessionViaQR",
                &[("device_friendly_name", device_name), ("platform_type", "2"), ("website_id", "Community")],
            )
            .await?;
        let field = |k: &str| r.get(k).and_then(as_string).ok_or_else(|| LoginError::Steam(format!("missing {k}")));
        Ok(QrChallenge {
            client_id: field("client_id")?,
            request_id: field("request_id")?,
            challenge_url: field("challenge_url")?,
            interval: Duration::from_secs_f64(r.get("interval").and_then(Value::as_f64).unwrap_or(5.0).clamp(1.0, 30.0)),
        })
    }

    pub async fn poll(&self, qr: &mut QrChallenge) -> Result<PollStatus, LoginError> {
        let r = self
            .api("PollAuthSessionStatus", &[("client_id", &qr.client_id), ("request_id", &qr.request_id)])
            .await?;
        if let Some(new_id) = r.get("new_client_id").and_then(as_string) {
            qr.client_id = new_id;
        }
        if let Some(token) = r.get("refresh_token").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            let account_name = r.get("account_name").and_then(Value::as_str).unwrap_or_default().to_owned();
            return Ok(PollStatus::Approved { refresh_token: Secret::new(token.to_owned()), account_name });
        }
        if let Some(url) = r.get("new_challenge_url").and_then(Value::as_str).filter(|u| !u.is_empty()) {
            qr.challenge_url = url.to_owned();
            return Ok(PollStatus::NewChallenge(url.to_owned()));
        }
        Ok(PollStatus::Waiting)
    }

    /// Turns an approved Steam sign-in into a verified Kordus session.
    pub async fn complete(&self, refresh_token: Secret) -> Result<KordusLogin, LoginError> {
        self.establish_community_session(&refresh_token).await?;
        drop(refresh_token);
        let callback = self.confirm_openid().await?;
        let cookie = exchange_callback(&callback).await?;
        // Steam cookies are discarded when the caller drops this `SteamQrLogin`.
        let mut http = KordusHttp::new(khttp::client(), cookie.expose().to_owned());
        match http.check_session().await {
            Ok(check) => {
                let cookie = Secret::new(check.updated_cookie.unwrap_or_else(|| http.cookie().to_owned()));
                info!(user = check.me.id, "signed in to Kordus");
                Ok(KordusLogin { me: check.me, cookie })
            }
            Err(ApiError::SessionExpired) => Err(LoginError::Kordus("the new session was not accepted".into())),
            Err(e) => Err(LoginError::Kordus(e.to_string())),
        }
    }

    async fn establish_community_session(&self, refresh_token: &Secret) -> Result<(), LoginError> {
        let sessionid: String = (0..12).map(|_| format!("{:02x}", rand::random::<u8>())).collect();
        let community: reqwest::Url = COMMUNITY.parse().expect("static url");
        self.jar.add_cookie_str(&format!("sessionid={sessionid}; Domain=steamcommunity.com; Path=/; Secure"), &community);

        let form = reqwest::multipart::Form::new()
            .text("nonce", refresh_token.expose().to_owned())
            .text("sessionid", sessionid)
            .text("redir", "https://steamcommunity.com/login/home/?goto=");
        let resp = self.steam.post(FINALIZE).multipart(form).send().await?;
        if !resp.status().is_success() {
            return Err(LoginError::Steam(format!("finalizelogin HTTP {}", resp.status().as_u16())));
        }
        #[derive(Deserialize)]
        struct Transfer {
            url: String,
            params: serde_json::Map<String, Value>,
        }
        #[derive(Deserialize)]
        struct Finalize {
            #[serde(rename = "steamID")]
            steam_id: Value,
            transfer_info: Vec<Transfer>,
        }
        let fin: Finalize = resp.json().await.map_err(|e| LoginError::Steam(format!("finalizelogin: {}", e.without_url())))?;
        let steam_id = as_string(&fin.steam_id).ok_or_else(|| LoginError::Steam("finalizelogin: no steamID".into()))?;
        let mut community_ok = false;
        for t in fin.transfer_info {
            let mut form: Vec<(String, String)> =
                t.params.iter().filter_map(|(k, v)| as_string(v).map(|v| (k.clone(), v))).collect();
            form.push(("steamID".into(), steam_id.clone()));
            let host = reqwest::Url::parse(&t.url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
            debug!(%host, "token transfer");
            match self.steam.post(&t.url).form(&form).send().await {
                Ok(r) if r.status().is_success() || r.status().is_redirection() => {
                    if host == "steamcommunity.com" {
                        community_ok = true;
                    }
                }
                Ok(r) => debug!(%host, status = r.status().as_u16(), "transfer failed"),
                Err(e) => debug!(%host, error = %e.without_url(), "transfer failed"),
            }
        }
        if !community_ok {
            return Err(LoginError::Steam("could not open a steamcommunity.com session".into()));
        }
        Ok(())
    }

    /// Opens Kordus's OpenID request and submits Steam's confirmation form.
    /// Returns the `/callback` URL Steam redirects to.
    async fn confirm_openid(&self) -> Result<String, LoginError> {
        let page = self.steam.get(kordus_openid_url()).send().await?;
        if let Some(loc) = redirect_target(&page) {
            // Steam may skip the confirmation page for an already-trusted realm.
            if loc.starts_with(&format!("{}/callback", kordus_api::base_url())) {
                return Ok(loc);
            }
            return Err(LoginError::OpenId(format!("unexpected redirect to {}", host_of(&loc))));
        }
        let html = page.text().await?;
        let params = input_value(&html, "openidparams").ok_or_else(|| LoginError::OpenId("sign-in form not found (Steam session missing)".into()))?;
        let nonce = input_value(&html, "nonce").ok_or_else(|| LoginError::OpenId("form nonce not found".into()))?;
        // Steam's form posts multipart data to the bare /openid/login URL (verified in the browser);
        // posting to the URL with the query string just re-renders the page.
        let action = form_action(&html, "openidForm").unwrap_or_else(|| OPENID_ACTION.to_owned());
        if !action.starts_with("https://steamcommunity.com/") {
            return Err(LoginError::OpenId(format!("unexpected form target {}", host_of(&action))));
        }
        let form = reqwest::multipart::Form::new()
            .text("action", "steam_openid_login")
            .text("openid.mode", "checkid_setup")
            .text("openidparams", params)
            .text("nonce", nonce);
        let resp = self.steam.post(&action).multipart(form).send().await?;
        match redirect_target(&resp) {
            Some(loc) if loc.starts_with(&format!("{}/callback", kordus_api::base_url())) => Ok(loc),
            Some(loc) => Err(LoginError::OpenId(format!("unexpected redirect to {}", host_of(&loc)))),
            None => Err(LoginError::OpenId(format!("Steam answered HTTP {} instead of redirecting", resp.status().as_u16()))),
        }
    }
}

fn redirect_target(resp: &reqwest::Response) -> Option<String> {
    if !resp.status().is_redirection() {
        return None;
    }
    resp.headers().get(LOCATION)?.to_str().ok().map(str::to_owned)
}

fn host_of(url: &str) -> String {
    reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| "?".into())
}

/// Follows `/callback` on kordusclient.com and collects the session cookies.
async fn exchange_callback(callback: &str) -> Result<Secret, LoginError> {
    let client = khttp::client();
    let resp = client.get(callback).send().await?;
    let status = resp.status();
    let cookie = khttp::merge_set_cookies("", resp.headers());
    match (status.is_redirection(), cookie) {
        (true, Some(c)) if !c.is_empty() => Ok(Secret::new(c)),
        _ => {
            let body = resp.text().await.unwrap_or_default();
            let text = strip_tags(&body);
            let reason = if text.is_empty() { format!("HTTP {}", status.as_u16()) } else { text.chars().take(200).collect() };
            Err(LoginError::Kordus(reason))
        }
    }
}

const OPENID_ACTION: &str = "https://steamcommunity.com/openid/login";

/// Reads the `action` attribute of the `<form>` with the given id.
pub fn form_action(html: &str, id: &str) -> Option<String> {
    let at = html.find(&format!("id=\"{id}\""))?;
    let start = html[..at].rfind("<form")?;
    let end = at + html[at..].find('>')?;
    let tag = &html[start..end];
    let v = tag.find("action=\"")? + 8;
    let e = v + tag[v..].find('"')?;
    Some(tag[v..e].replace("&amp;", "&")).filter(|a| !a.is_empty())
}

/// Reads `value="…"` of the `<input>` whose `name` is `name`.
pub fn input_value(html: &str, name: &str) -> Option<String> {
    let needle = format!("name=\"{name}\"");
    let at = html.find(&needle)?;
    let tag_start = html[..at].rfind('<')?;
    let tag_end = at + html[at..].find('>')?;
    let tag = &html[tag_start..tag_end];
    let v = tag.find("value=\"")? + 7;
    let end = v + tag[v..].find('"')?;
    Some(tag[v..end].replace("&amp;", "&").replace("&quot;", "\"").replace("&#61;", "="))
}

fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_openid_form_fields() {
        let html = r#"<form enctype="multipart/form-data" action="https://steamcommunity.com/openid/login" method="POST" name="loginForm" id="openidForm">
            <input type="hidden" name="action" value="steam_openid_login">
            <input type="hidden" name="openid.mode" value="checkid_setup">
            <input type="hidden" name="openidparams" value="eyJvcGVuaWQ=">
            <input type="hidden" name="nonce" value="abc123" />
            <input type="submit" class="btn_green_white_innerfade" id="imageLogin" value="Sign In"/></form>"#;
        assert_eq!(input_value(html, "openidparams").as_deref(), Some("eyJvcGVuaWQ="));
        assert_eq!(input_value(html, "nonce").as_deref(), Some("abc123"));
        assert_eq!(input_value(html, "missing"), None);
        assert_eq!(form_action(html, "openidForm").as_deref(), Some("https://steamcommunity.com/openid/login"));
    }

    #[test]
    fn strips_tags() {
        assert_eq!(strip_tags("<p>You have to <b>own</b> a game</p>"), "You have to own a game");
    }

    #[test]
    fn openid_url_targets_kordus_callback() {
        let u = openid_url("https://kordusclient.com");
        assert!(u.contains("openid.return_to=https%3A//kordusclient.com/callback"));
        assert!(u.ends_with("openid.realm=https%3A//kordusclient.com&openid.return_to=https%3A//kordusclient.com/callback"));
        assert!(openid_url("http://localhost:5000").contains("openid.realm=http%3A//localhost%3A5000&"));
    }
}

/// The SteamID64 inside a Steam refresh token (a JWT; its `sub` claim).
/// Only the public claim is read; the token is not checked or kept.
pub fn steam_id_from_refresh_token(token: &Secret) -> Option<String> {
    let payload = token.expose().split('.').nth(1)?;
    let bytes = base64_url_decode(payload)?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    let sub = v.get("sub").and_then(as_string)?;
    (sub.len() == 17 && sub.chars().all(|c| c.is_ascii_digit())).then_some(sub)
}

fn base64_url_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in s.as_bytes().iter().filter(|&&c| c != b'=') {
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'")
}

/// Text between `open` and `close` in `body`, trimmed, CDATA removed.
fn between<'a>(body: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = body.find(open)? + open.len();
    let end = start + body[start..].find(close)?;
    let raw = body[start..end].trim();
    let raw = raw.strip_prefix("<![CDATA[").and_then(|r| r.strip_suffix("]]>")).unwrap_or(raw).trim();
    (!raw.is_empty()).then_some(raw)
}

/// A Steam profile's public display name. Tries the community XML page,
/// then the profile page itself.
pub async fn persona_name(steam_id: &str) -> Result<String, LoginError> {
    let http = reqwest::Client::builder().user_agent(USER_AGENT).timeout(Duration::from_secs(15)).build()?;
    let mut last = String::from("no answer");
    for (url, open, close) in [
        (format!("{COMMUNITY}/profiles/{steam_id}/?xml=1"), "<steamID>", "</steamID>"),
        (format!("{COMMUNITY}/profiles/{steam_id}/"), "<span class=\"actual_persona_name\">", "</span>"),
        (format!("{COMMUNITY}/profiles/{steam_id}/"), "<meta property=\"og:title\" content=\"", "\""),
    ] {
        match http.get(&url).send().await {
            Ok(r) => {
                let status = r.status();
                let body = r.text().await.unwrap_or_default();
                if let Some(n) = between(&body, open, close) {
                    let n = unescape(n);
                    let n = n.strip_prefix("Steam Community :: ").unwrap_or(&n).trim().to_owned();
                    if !n.is_empty() && n != "Error" {
                        return Ok(n);
                    }
                }
                last = format!("HTTP {status}");
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(LoginError::Steam(format!("couldn't read the profile name ({last})")))
}

#[cfg(test)]
mod id_tests {
    use super::*;

    #[test]
    fn reads_steam_id_from_jwt() {
        // header.payload.signature with payload {"sub":"76561198000000001","aud":["web"]}
        let payload = "eyJzdWIiOiI3NjU2MTE5ODAwMDAwMDAwMSIsImF1ZCI6WyJ3ZWIiXX0";
        let t = Secret::new(format!("eyJhbGciOiJFZERTQSJ9.{payload}.sig"));
        assert_eq!(steam_id_from_refresh_token(&t).as_deref(), Some("76561198000000001"));
        assert_eq!(steam_id_from_refresh_token(&Secret::new("nope".into())), None);
    }

    #[test]
    fn finds_names_in_pages() {
        assert_eq!(between("<steamID><![CDATA[ al & bo ]]></steamID>", "<steamID>", "</steamID>"), Some("al & bo"));
        assert_eq!(between("<steamID></steamID>", "<steamID>", "</steamID>"), None);
        let html = r#"<span class="actual_persona_name">Bet&amp;on</span>"#;
        assert_eq!(unescape(between(html, "<span class=\"actual_persona_name\">", "</span>").unwrap()), "Bet&on");
    }
}

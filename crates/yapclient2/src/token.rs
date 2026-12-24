//! Where the bot token comes from, first match wins:
//!
//! 1. Baked into this exe by `YapClient2.exe --bake` (see [`bake`]).
//! 2. The system keychain (Windows Credential Manager, macOS Keychain,
//!    Secret Service on Linux).
//! 3. A `token.txt` next to the exe: moved into the keychain, then deleted.
//! 4. Typed into the setup screen (also saved to the keychain).
//!
//! The baked token is only scrambled, not encrypted: anyone who has the exe
//! and wants the token can get it. That's the trade-off of baking it in.

/// The slot marker, stored backwards so the only forward copy in the exe is
/// the slot itself (otherwise `--bake` could find this constant instead).
const MAGIC_REV: &[u8; 16] = b"1-TOLS-NEKOT-2CY";

fn magic() -> [u8; 16] {
    let mut m = *std::hint::black_box(MAGIC_REV);
    m.reverse();
    m
}
const SLOT: usize = 160;
const KEY: &[u8] = b"yapclient2-not-a-real-secret";

/// Filled in by `--bake` in a copy of the exe: MAGIC, length, scrambled token.
#[used]
static TOKEN_SLOT: [u8; 16 + 1 + SLOT] = {
    let mut s = [0u8; 16 + 1 + SLOT];
    let mut i = 0;
    while i < 16 {
        s[i] = MAGIC_REV[15 - i];
        i += 1;
    }
    s
};

fn scramble(data: &[u8]) -> Vec<u8> {
    data.iter().enumerate().map(|(i, b)| b ^ KEY[i % KEY.len()] ^ (i as u8).wrapping_mul(31)).collect()
}

pub fn baked() -> Option<String> {
    // Read through black_box so the compiler can't assume the slot is empty.
    let slot = std::hint::black_box(&TOKEN_SLOT);
    let len = slot[16] as usize;
    if len == 0 || len > SLOT {
        return None;
    }
    String::from_utf8(scramble(&slot[17..17 + len])).ok().filter(|t| looks_like_token(t))
}

/// A Discord bot token is three dot-separated base64 parts.
pub fn looks_like_token(t: &str) -> bool {
    let parts: Vec<&str> = t.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

pub fn clean(raw: &str) -> String {
    raw.trim().trim_start_matches("Bot ").trim().to_owned()
}

/// Writes `token` into a copy of `exe`'s bytes.
pub fn bake_bytes(exe: &[u8], token: &str) -> Result<Vec<u8>, String> {
    let token = clean(token);
    if !looks_like_token(&token) {
        return Err("that doesn't look like a Discord bot token".into());
    }
    if token.len() > SLOT {
        return Err("token is too long".into());
    }
    let magic = magic();
    let at = exe.windows(16).position(|w| w == magic).ok_or("token slot not found in the exe")?;
    let mut out = exe.to_vec();
    out[at + 16] = token.len() as u8;
    let body = scramble(token.as_bytes());
    out[at + 17..at + 17 + body.len()].copy_from_slice(&body);
    for b in &mut out[at + 17 + body.len()..at + 17 + SLOT] {
        *b = 0;
    }
    Ok(out)
}

/// `YapClient2.exe --bake [token.txt]`: makes `YapClient2-baked.exe` next to
/// this exe with the token inside, and deletes token.txt.
pub fn bake(token_file: Option<&str>) -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("no folder")?;
    let file = token_file.map(std::path::PathBuf::from).unwrap_or_else(|| dir.join("token.txt"));
    let token = std::fs::read_to_string(&file).map_err(|e| format!("couldn't read {}: {e}", file.display()))?;
    let bytes = std::fs::read(&exe).map_err(|e| e.to_string())?;
    let baked = bake_bytes(&bytes, &token)?;
    let stem = exe.file_stem().and_then(|s| s.to_str()).unwrap_or("YapClient2");
    let ext = exe.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    let out = dir.join(format!("{stem}-baked{ext}"));
    std::fs::write(&out, baked).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o755));
    }
    let _ = std::fs::remove_file(&file);
    Ok(out)
}

fn keyring() -> Option<keyring::Entry> {
    keyring::Entry::new("yapclient2", "bot-token").ok()
}

pub fn from_keychain() -> Option<String> {
    keyring()?.get_password().ok().filter(|t| looks_like_token(t))
}

pub fn save_to_keychain(t: &str) -> Result<(), String> {
    keyring().ok_or("no keychain")?.set_password(t).map_err(|e| e.to_string())
}

pub fn forget() {
    if let Some(k) = keyring() {
        let _ = k.delete_credential();
    }
}

/// `token.txt` next to the exe, moved into the keychain.
pub fn import_file() -> Option<String> {
    let path = std::env::current_exe().ok()?.parent()?.join("token.txt");
    let t = clean(&std::fs::read_to_string(&path).ok()?);
    if !looks_like_token(&t) {
        return None;
    }
    if save_to_keychain(&t).is_ok() {
        let _ = std::fs::remove_file(&path);
    }
    Some(t)
}

/// The token to use at start-up, if there is one, and whether it is baked in.
pub fn find() -> Option<(String, bool)> {
    if let Some(t) = baked() {
        return Some((t, true));
    }
    from_keychain().or_else(import_file).map(|t| (t, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bake_round_trip() {
        // A made-up token, assembled so secret scanners don't mistake it for a real one.
        let fake = ["MTIzNDU2Nzg5MDEyMzQ1Njc4", "GabCdE", "abcdefghijklmnopqrstuvwxyz0123456789-_"].join(".");
        let mut exe = b"....header....".to_vec();
        exe.extend_from_slice(&TOKEN_SLOT);
        exe.extend_from_slice(b"....tail....");
        let out = bake_bytes(&exe, &format!("Bot {fake}\n")).unwrap();
        let fake = fake.as_str();
        assert_eq!(out.len(), exe.len());
        let at = out.windows(16).position(|w| w == magic()).unwrap();
        let len = out[at + 16] as usize;
        assert_eq!(String::from_utf8(scramble(&out[at + 17..at + 17 + len])).unwrap(), fake);
        // The plain token is not in the file.
        assert!(!out.windows(fake.len()).any(|w| w == fake.as_bytes()));
        assert!(bake_bytes(&exe, "not a token").is_err());
        // The unbaked exe has no token.
        assert!(baked().is_none());
    }
}

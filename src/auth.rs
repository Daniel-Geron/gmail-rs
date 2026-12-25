//! Google OAuth 2.0 for installed apps: system browser + loopback redirect + PKCE.
//! No embedded browser. The refresh token is kept in Windows Credential Manager.

use crate::config::ClientCreds;
use base64::Engine;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
/// Full Gmail access (reading, sending, labels, and emptying Trash and Spam, which the narrower
/// gmail.modify scope can't do), changing filters and the vacation responder (which even full
/// access doesn't cover), the events in Google Calendar (answering invitations, and what else is
/// on that day), plus who the account is.
const SCOPE: &str = "https://mail.google.com/ https://www.googleapis.com/auth/gmail.settings.basic https://www.googleapis.com/auth/calendar.events openid email profile";
const KEYRING_SERVICE: &str = "gmail-rs";

/// Error text used when the refresh token is no longer valid; the UI returns to the sign-in screen.
pub const REAUTH: &str = "Your Google sign-in has expired. Please sign in again.";
/// The user gave up signing in, or began anew.
pub const CANCELLED: &str = "Sign-in cancelled.";
/// Google's page has a box for each permission, and the one for the mail wasn't ticked.
pub const NO_MAIL: &str = "gmail-rs wasn't allowed to read and send mail. Please sign in again, and tick the box for Gmail on Google's page.";
/// A filter or vacation change needs a permission accounts signed in before 0.4 didn't give.
pub const MORE_ACCESS: &str = "gmail-rs needs one more permission to change Gmail settings (filters, vacation responder) for this account. Sign in to it again to allow it.";
/// ... and so does looking into Google Calendar.
pub const CALENDAR_ACCESS: &str = "gmail-rs needs one more permission to use this account's Google Calendar.";
pub const CALENDAR_OFF: &str = "The Google Calendar API isn't enabled for your Google Cloud project.";

pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent("gmail-rs")
            // a connection per account stays open between two looks for new mail
            .max_idle_connections(16)
            .max_idle_connections_per_host(12)
            .max_idle_age(Duration::from_secs(40))
            .build()
            .into()
    })
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn random_b64(n: usize) -> String {
    let mut v = vec![0u8; n];
    getrandom::fill(&mut v).expect("OS random number generator unavailable");
    b64(&v)
}

/// Percent-encode everything except RFC 3986 unreserved characters.
pub fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn dec(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Tests don't put anything into the real Credential Manager, or take it out there.
#[cfg(test)]
static TOKENS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(vec![]);

/// The refresh token of one account (Credential Manager, keyed by the address).
pub fn stored_refresh_token(email: &str) -> Option<String> {
    #[cfg(test)]
    if let Some(t) = TOKENS.lock().unwrap().iter().find(|t| t.0 == email) {
        return Some(t.1.clone());
    }
    keyring::Entry::new(KEYRING_SERVICE, email).ok()?.get_password().ok().filter(|s| !s.is_empty())
}

pub fn store_refresh_token(email: &str, token: &str) -> Result<(), String> {
    #[cfg(test)]
    if true {
        clear_refresh_token(email);
        TOKENS.lock().unwrap().push((email.into(), token.into()));
        return Ok(());
    }
    keyring::Entry::new(KEYRING_SERVICE, email).and_then(|e| e.set_password(token)).map_err(|e| format!("Windows didn't keep the sign-in: {e}"))
}

pub fn clear_refresh_token(email: &str) {
    #[cfg(test)]
    if true {
        return TOKENS.lock().unwrap().retain(|t| t.0 != email);
    }
    if let Ok(e) = keyring::Entry::new(KEYRING_SERVICE, email) {
        let _ = e.delete_credential();
    }
}

pub struct Grant {
    pub refresh: String,
    pub access: String,
    pub expires_in: u64,
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Signed in</title>\
<body style=\"font-family:Segoe UI,sans-serif;display:flex;align-items:center;justify-content:center;height:90vh;color:#3c4043\">\
<div style=\"text-align:center\"><h2 style=\"font-weight:500\">You're signed in</h2><p>You can close this tab and go back to gmail-rs.</p></div>";

const FAIL_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Sign-in failed</title>\
<body style=\"font-family:Segoe UI,sans-serif;display:flex;align-items:center;justify-content:center;height:90vh;color:#3c4043\">\
<div style=\"text-align:center\"><h2 style=\"font-weight:500\">Sign-in didn't complete</h2><p>Go back to gmail-rs and try again.</p></div>";

/// Where one of Google's servers is.
fn at(client: &ClientCreds, url: &str) -> String {
    match &client.host {
        Some(h) => url.replacen("https:/", h, 1),
        None => url.into(),
    }
}

/// A connection that's gone for a moment isn't the end of it.
fn patient<T>(f: impl Fn() -> Result<T, String>) -> Result<T, String> {
    let mut tries = 0;
    loop {
        match f() {
            Err(e) if e.starts_with("Network error") && tries < 3 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(500 * tries));
            }
            r => return r,
        }
    }
}

/// Runs the full interactive sign-in. Blocks until the browser redirects back, the user
/// cancels, or 10 minutes pass. Call from a background thread.
pub fn sign_in(client: &ClientCreds, cancel: &AtomicBool, hint: Option<&str>) -> Result<Grant, String> {
    let listener =
        TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("Google's page has no way back to gmail-rs: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");

    let verifier = random_b64(48);
    let challenge = b64(&Sha256::digest(verifier.as_bytes()));
    let state = random_b64(16);

    let url = format!(
        "{}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}\
         &code_challenge_method=S256&state={}&access_type=offline&prompt={}&include_granted_scopes=true{}",
        at(client, AUTH_URL),
        enc(&client.id),
        enc(&redirect),
        enc(SCOPE),
        challenge,
        state,
        // (which account it's to be is known: Google doesn't have to ask)
        enc(if hint.is_some() { "consent" } else { "select_account consent" }),
        hint.map(|h| format!("&login_hint={}", enc(h))).unwrap_or_default()
    );
    crate::sys::try_launch(&url).map_err(|e| format!("Your browser didn't open: {e}"))?;

    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(600);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        if Instant::now() > deadline {
            return Err("Google's page wasn't finished within 10 minutes.".into());
        }
        let mut stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = vec![0u8; 16 * 1024];
        let mut n = 0;
        while n < buf.len() {
            match stream.read(&mut buf[n..]) {
                Ok(0) | Err(_) => break,
                Ok(k) => {
                    n += k;
                    if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
            }
        }
        let req = String::from_utf8_lossy(&buf[..n]);
        let target = req
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("");
        let query = target.split_once('?').map(|x| x.1).unwrap_or("");
        let params: HashMap<String, String> = query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (dec(k), dec(v)))
            .collect();

        if !params.contains_key("code") && !params.contains_key("error") {
            // favicon or a stray request
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            continue;
        }
        let ok = params.get("state") == Some(&state) && params.contains_key("code");
        let page = if ok { DONE_PAGE } else { FAIL_PAGE };
        let _ = stream.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            )
            .as_bytes(),
        );
        let _ = stream.flush();

        if let Some(err) = params.get("error") {
            return Err(if err == "access_denied" {
                "Access was denied on Google's page.".into()
            } else {
                format!("Google's answer was: {err}")
            });
        }
        if params.get("state") != Some(&state) {
            return Err("That answer wasn't for this sign-in. Please try again.".into());
        }
        let code = &params["code"];
        return patient(|| exchange_code(client, code, &verifier, &redirect));
    }
}

#[derive(serde::Deserialize)]
struct TokenResp {
    access_token: Option<String>,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
    scope: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

fn post_token(client: &ClientCreds, form: &[(&str, &str)]) -> Result<TokenResp, String> {
    let mut resp = agent()
        .post(at(client, TOKEN_URL))
        .send_form(form.iter().copied())
        .map_err(|e| format!("Network error: {e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Network error: {e}"))?;
    // (a hotel's sign-in page, say, instead of Google: as good as offline)
    serde_json::from_str(&body).map_err(|_| "Network error: that wasn't Google answering".to_string())
}

fn exchange_code(
    client: &ClientCreds,
    code: &str,
    verifier: &str,
    redirect: &str,
) -> Result<Grant, String> {
    let r = post_token(client, &[
        ("code", code),
        ("client_id", &client.id),
        ("client_secret", &client.secret),
        ("redirect_uri", redirect),
        ("grant_type", "authorization_code"),
        ("code_verifier", verifier),
    ])?;
    if let Some(e) = r.error {
        return Err(format!("Google didn't finish the sign-in ({e}: {}). Please try again.", r.error_description.unwrap_or_default()));
    }
    if r.scope.as_ref().is_some_and(|s| !s.split_whitespace().any(|x| x == "https://mail.google.com/")) {
        return Err(NO_MAIL.into());
    }
    let refresh = r
        .refresh_token
        .ok_or("Google did not return a refresh token. Remove the app's access at myaccount.google.com/permissions and try again.")?;
    Ok(Grant {
        refresh,
        access: r.access_token.ok_or("No access token in response")?,
        expires_in: r.expires_in.unwrap_or(3600),
    })
}

/// Returns (access_token, expires_in_secs).
pub fn refresh_access(client: &ClientCreds, refresh: &str) -> Result<(String, u64), String> {
    let r = post_token(client, &[
        ("client_id", &client.id),
        ("client_secret", &client.secret),
        ("refresh_token", refresh),
        ("grant_type", "refresh_token"),
    ])?;
    if let Some(e) = r.error {
        if e == "invalid_grant" || e == "unauthorized_client" || e == "invalid_client" {
            return Err(REAUTH.into());
        }
        // ("internal_failure" and the like: passes)
        return Err(format!("503 Google can't sign in right now: {e} {}", r.error_description.unwrap_or_default()));
    }
    Ok((
        r.access_token.ok_or("No access token in response")?,
        r.expires_in.unwrap_or(3600),
    ))
}

/// What an access token is good for.
#[cfg(test)]
pub fn scopes(access: &str) -> String {
    let answer = agent().get(format!("https://oauth2.googleapis.com/tokeninfo?access_token={}", enc(access))).call().ok().and_then(|mut r| r.body_mut().read_to_string().ok()).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&answer).unwrap_or_default();
    v["scope"].as_str().unwrap_or("").to_string()
}

/// Best-effort revoke on sign-out.
pub fn revoke(client: &ClientCreds, token: &str) {
    let _ = agent()
        .post(at(client, "https://oauth2.googleapis.com/revoke"))
        .send_form([("token", token)]);
}

#[derive(serde::Deserialize, Default, Clone)]
pub struct UserInfo {
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub picture: String,
}

/// Who signed in: address, name and profile picture.
pub fn user_info(client: &ClientCreds, access: &str) -> Result<UserInfo, String> {
    patient(|| who(client, access))
}

fn who(client: &ClientCreds, access: &str) -> Result<UserInfo, String> {
    let mut resp = agent()
        .get(at(client, "https://openidconnect.googleapis.com/v1/userinfo"))
        .header("Authorization", &format!("Bearer {access}"))
        .call()
        .map_err(|e| format!("Network error: {e}"))?;
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let u: UserInfo = serde_json::from_str(&body).map_err(|_| "Network error: that wasn't Google answering".to_string())?;
    if u.email.is_empty() {
        return Err("Google didn't say which account signed in.".into());
    }
    Ok(u)
}

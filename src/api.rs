//! The Gmail REST API for one account. Cheap to clone (the token is shared), so every request
//! can run on its own thread.

use crate::auth;
use crate::config::ClientCreds;
use crate::model::{Label, Thread, ThreadSummary};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BASE: &str = "https://gmail.googleapis.com/gmail/v1/users/me/";
const META_HEADERS: &str = "metadataHeaders=From&metadataHeaders=To&metadataHeaders=Subject&metadataHeaders=Content-Type";

/// Error text when the Gmail API isn't switched on in the user's Google Cloud project.
pub const API_OFF: &str = "The Gmail API isn't enabled for your Google Cloud project yet.";

struct Inner {
    client: ClientCreds,
    refresh: String,
    token: Mutex<Option<(String, Instant)>>,
    /// Gmail allows each user about 250 quota units a second (averaged); this spends them
    /// evenly instead of in one burst that gets "Quota exceeded" back: (units left, last refill)
    budget: Mutex<(f64, Instant)>,
}

const BUDGET_MAX: f64 = 450.0;
const BUDGET_PER_SEC: f64 = 200.0;

/// Rough quota cost of one call, from Gmail's published table.
fn cost(method: &str, path: &str) -> f64 {
    let p = path.trim_start_matches(BASE);
    if p.starts_with("messages/send") || p.starts_with("drafts/send") {
        100.0
    } else if p.starts_with("labels") || p.starts_with("profile") {
        1.0
    } else if p.starts_with("history") {
        2.0
    } else if p.starts_with("messages/") && method == "GET" {
        5.0
    } else if p.starts_with("drafts") {
        15.0
    } else if method == "DELETE" || p.contains("/trash") || p.contains("/untrash") || p.contains("modify") {
        10.0
    } else {
        10.0
    }
}

/// "Quota exceeded" / "Rate limit exceeded": wait and try again.
fn rate_limited(status: u16, body: &str) -> bool {
    status == 429 || status == 403 && (body.contains("ateLimitExceeded") || body.contains("Quota exceeded") || body.contains("RATE_LIMIT_EXCEEDED"))
}

#[derive(Clone)]
pub struct Api {
    inner: Arc<Inner>,
}

pub enum HistoryErr {
    /// the start point is too old; reload everything
    Expired,
    Other(String),
}

pub struct History {
    pub history_id: u64,
    /// (message id, labels) for every message added since
    pub added: Vec<(String, Vec<String>)>,
    pub changed: bool,
}

impl Api {
    pub fn new(client: ClientCreds, refresh: String) -> Api {
        Api { inner: Arc::new(Inner { client, refresh, token: Mutex::new(None), budget: Mutex::new((BUDGET_MAX, Instant::now())) }) }
    }

    /// Starts with a token we already have (straight after signing in).
    pub fn with_token(client: ClientCreds, refresh: String, access: String, expires_in: u64) -> Api {
        let api = Api::new(client, refresh);
        *api.inner.token.lock().unwrap() = Some((access, Instant::now() + Duration::from_secs(expires_in.saturating_sub(60))));
        api
    }

    pub fn token(&self) -> Result<String, String> {
        let mut g = self.inner.token.lock().unwrap();
        if let Some((t, exp)) = &*g {
            if Instant::now() < *exp {
                return Ok(t.clone());
            }
        }
        let (t, secs) = auth::refresh_access(&self.inner.client, &self.inner.refresh)?;
        *g = Some((t.clone(), Instant::now() + Duration::from_secs(secs.saturating_sub(60))));
        Ok(t)
    }

    /// Waits until `units` of this user's quota can be spent without tripping the rate limit.
    fn spend(&self, units: f64) {
        loop {
            let wait = {
                let mut b = self.inner.budget.lock().unwrap();
                let now = Instant::now();
                b.0 = (b.0 + now.duration_since(b.1).as_secs_f64() * BUDGET_PER_SEC).min(BUDGET_MAX);
                b.1 = now;
                if b.0 >= units.min(BUDGET_MAX) {
                    b.0 -= units;
                    return;
                }
                (units.min(BUDGET_MAX) - b.0) / BUDGET_PER_SEC
            };
            std::thread::sleep(Duration::from_secs_f64(wait.clamp(0.02, 5.0)));
        }
    }

    fn invalidate(&self) {
        *self.inner.token.lock().unwrap() = None;
    }

    fn request(&self, method: &str, url: &str, body: Option<&Value>) -> Result<Value, String> {
        trace(&format!("{method} {url}"));
        let mut tries = 0;
        let sends = url.ends_with("messages/send");
        loop {
            tries += 1;
            self.spend(cost(method, url));
            let token = self.token()?;
            let auth = format!("Bearer {token}");
            let agent = auth::agent();
            // mail with big files needs longer than the usual 30 s on a slow connection
            let time = Some(match (method, body.map_or(0, big)) {
                ("GET", _) if url.contains("/attachments/") => Duration::from_secs(600),
                (_, n) => Duration::from_secs(30 + n as u64 / 50_000),
            });
            let resp = match (method, body) {
                ("GET", _) => agent.get(url).config().timeout_global(time).build().header("Authorization", &auth).call(),
                ("DELETE", _) => agent.delete(url).header("Authorization", &auth).call(),
                ("POST", Some(b)) => agent.post(url).config().timeout_global(time).build().header("Authorization", &auth).send_json(b),
                ("POST", None) => agent.post(url).header("Authorization", &auth).header("Content-Length", "0").send_empty(),
                ("PUT", Some(b)) => agent.put(url).config().timeout_global(time).build().header("Authorization", &auth).send_json(b),
                ("PATCH", Some(b)) => agent.patch(url).header("Authorization", &auth).send_json(b),
                _ => return Err(format!("bad request {method}")),
            };
            let mut resp = match resp {
                Ok(r) => r,
                // sending isn't repeated once the request may have arrived: it could go out twice
                Err(e) if tries < 3 && (!sends || matches!(e, ureq::Error::HostNotFound | ureq::Error::ConnectionFailed)) => {
                    std::thread::sleep(Duration::from_millis(400 * tries));
                    let _ = e;
                    continue;
                }
                Err(e) => {
                    trace(&format!("  failed: {e}"));
                    return Err(format!("Network error: {e}"));
                }
            };
            trace(&format!("  {} {}", resp.status().as_u16(), url.rsplit('/').next().unwrap_or("")));
            let status = resp.status().as_u16();
            let text = resp.body_mut().with_config().limit(64 * 1024 * 1024).read_to_string().unwrap_or_default();
            if status == 401 && tries < 2 {
                self.invalidate();
                continue;
            }
            if rate_limited(status, &text) && tries < 7 {
                // 1, 2, 4, 8, 8, 8 s
                std::thread::sleep(Duration::from_millis(1000 * (1u64 << (tries - 1).min(3))));
                continue;
            }
            if status >= 500 && tries < 4 && !sends {
                std::thread::sleep(Duration::from_millis(600 * tries));
                continue;
            }
            if !(200..300).contains(&status) {
                return Err(api_error(status, &text));
            }
            if text.trim().is_empty() {
                return Ok(Value::Null);
            }
            return serde_json::from_str(&text).map_err(|e| format!("Bad answer from Gmail: {e}"));
        }
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        self.request("GET", &format!("{BASE}{path}"), None)
    }

    fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.request("POST", &format!("{BASE}{path}"), Some(body))
    }

    /// Several GETs in one HTTP request (Gmail's batch endpoint). Answers come back in order;
    /// a part that failed is `None`.
    fn batch(&self, paths: &[String]) -> Result<Vec<Option<Value>>, String> {
        let mut out: Vec<Option<Value>> = vec![None; paths.len()];
        let mut todo: Vec<usize> = (0..paths.len()).collect();
        for round in 0..7 {
            if todo.is_empty() {
                break;
            }
            if round > 0 {
                // 1, 2, 4, 8, 8, 8 s
                std::thread::sleep(Duration::from_millis(1000 * (1u64 << (round - 1).min(3))));
            }
            let mut retry = vec![];
            for chunk in todo.chunks(25) {
                self.spend(chunk.iter().map(|&i| cost("GET", &paths[i])).sum());
                trace(&format!("BATCH {} round {round}: {}", chunk.len(), paths[chunk[0]]));
                let boundary = "batch_gmailrs";
                let mut body = String::new();
                for &i in chunk {
                    body += &format!("--{boundary}\r\nContent-Type: application/http\r\nContent-ID: <item{i}>\r\n\r\nGET /gmail/v1/users/me/{}\r\n\r\n", paths[i]);
                }
                body += &format!("--{boundary}--\r\n");
                let token = self.token()?;
                let resp = auth::agent()
                    .post("https://www.googleapis.com/batch/gmail/v1")
                    .header("Authorization", &format!("Bearer {token}"))
                    .header("Content-Type", &format!("multipart/mixed; boundary={boundary}"))
                    .send(body.as_bytes());
                let mut resp = match resp {
                    Ok(r) => r,
                    Err(_) => {
                        retry.extend_from_slice(chunk);
                        continue;
                    }
                };
                let status = resp.status().as_u16();
                let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                let text = resp.body_mut().with_config().limit(256 * 1024 * 1024).read_to_string().unwrap_or_default();
                if status == 401 {
                    self.invalidate();
                    retry.extend_from_slice(chunk);
                    continue;
                }
                if !(200..300).contains(&status) {
                    if rate_limited(status, &text) || status >= 500 {
                        retry.extend_from_slice(chunk);
                        continue;
                    }
                    return Err(api_error(status, &text));
                }
                let b = crate::mime::param(&ct, "boundary");
                let mut got = vec![false; paths.len()];
                for part in text.split(&format!("--{b}")) {
                    let Some(cid) = part.find("Content-ID:").or_else(|| part.find("content-id:")) else { continue };
                    let rest = &part[cid..];
                    let Some(n) = rest.find("item").map(|p| &rest[p + 4..]) else { continue };
                    let idx: usize = n.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(usize::MAX);
                    if idx >= paths.len() {
                        continue;
                    }
                    let Some(http) = rest.find("HTTP/") else { continue };
                    let inner = &rest[http..];
                    let code: u16 = inner.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
                    let json_start = inner.find("\r\n\r\n").map(|p| p + 4).or_else(|| inner.find("\n\n").map(|p| p + 2)).unwrap_or(inner.len());
                    if code == 200 {
                        out[idx] = serde_json::from_str(inner[json_start..].trim()).ok();
                        got[idx] = true;
                    } else if code >= 500 || rate_limited(code, inner) {
                        // retried below
                    } else {
                        got[idx] = true; // a real error (deleted meanwhile): leave it empty
                    }
                }
                retry.extend(chunk.iter().filter(|&&i| !got[i]));
            }
            todo = retry;
        }
        Ok(out)
    }

    // ------------------------------------------------------------------ reading

    pub fn profile(&self) -> Result<(String, u64), String> {
        let v = self.get("profile")?;
        Ok((
            v.get("emailAddress").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            v.get("historyId").and_then(|x| x.as_str()).and_then(|s| s.parse().ok()).unwrap_or(0),
        ))
    }

    /// All labels, with unread and total counts.
    pub fn labels(&self) -> Result<Vec<Label>, String> {
        let v = self.get("labels")?;
        let list = v.get("labels").and_then(|l| l.as_array()).cloned().unwrap_or_default();
        let ids: Vec<String> = list.iter().filter_map(|l| l.get("id")?.as_str().map(String::from)).collect();
        let paths: Vec<String> = ids.iter().map(|id| format!("labels/{}", auth::enc(id))).collect();
        let full = self.batch(&paths)?;
        let mut out = vec![];
        for (i, l) in list.iter().enumerate() {
            let src = full[i].as_ref().unwrap_or(l);
            let n = |k: &str| src.get(k).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            out.push(Label {
                id: src.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                name: src.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                system: src.get("type").and_then(|x| x.as_str()) == Some("system"),
                threads_unread: n("threadsUnread"),
                threads_total: n("threadsTotal"),
                messages_total: n("messagesTotal"),
                color: src.get("color").and_then(|c| Some((c.get("backgroundColor")?.as_str()?.to_string(), c.get("textColor")?.as_str()?.to_string()))),
                list_visibility: src.get("labelListVisibility").and_then(|x| x.as_str()).unwrap_or("labelShow").to_string(),
            });
        }
        Ok(out)
    }

    /// Unread conversations in one label (for the account switcher's badges).
    pub fn unread_count(&self, label: &str) -> Result<u32, String> {
        let v = self.get(&format!("labels/{}", auth::enc(label)))?;
        Ok(v.get("threadsUnread").and_then(|x| x.as_u64()).unwrap_or(0) as u32)
    }

    /// One page of conversations: summaries, the next page's token and Gmail's estimate of
    /// how many there are.
    pub fn threads(&self, labels: &[&str], q: &str, page: Option<&str>, max: u32) -> Result<(Vec<ThreadSummary>, Option<String>, u32), String> {
        let mut path = format!("threads?maxResults={max}");
        for l in labels {
            path += &format!("&labelIds={}", auth::enc(l));
        }
        if !q.is_empty() {
            path += &format!("&q={}", auth::enc(q));
        }
        if let Some(p) = page {
            path += &format!("&pageToken={}", auth::enc(p));
        }
        // Spam and Trash only list when asked for
        if labels.iter().any(|l| *l == "SPAM" || *l == "TRASH") || q.contains("in:spam") || q.contains("in:trash") || q.contains("in:anywhere") {
            path += "&includeSpamTrash=true";
        }
        let v = self.get(&path)?;
        let ids: Vec<String> = v.get("threads").and_then(|t| t.as_array()).map(|a| a.iter().filter_map(|t| t.get("id")?.as_str().map(String::from)).collect()).unwrap_or_default();
        let next = v.get("nextPageToken").and_then(|x| x.as_str()).map(String::from);
        let est = v.get("resultSizeEstimate").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        Ok((self.summaries(&ids)?, next, est))
    }

    pub fn summaries(&self, ids: &[String]) -> Result<Vec<ThreadSummary>, String> {
        let paths: Vec<String> = ids.iter().map(|id| format!("threads/{id}?format=metadata&{META_HEADERS}")).collect();
        Ok(self.batch(&paths)?.into_iter().flatten().filter_map(|v| crate::mime::summary(&v)).collect())
    }

    pub fn thread(&self, id: &str) -> Result<Thread, String> {
        let v = self.get(&format!("threads/{id}?format=full"))?;
        let messages: Vec<_> = v.get("messages").and_then(|m| m.as_array()).map(|a| a.iter().map(crate::mime::message).collect()).unwrap_or_default();
        let subject = messages.iter().map(|m: &crate::model::Message| m.subject.clone()).find(|s| !s.is_empty()).unwrap_or_default();
        Ok(Thread { id: id.to_string(), subject, messages })
    }

    pub fn message_meta(&self, id: &str) -> Result<Value, String> {
        self.get(&format!("messages/{id}?format=metadata&metadataHeaders=From&metadataHeaders=Subject"))
    }

    pub fn attachment(&self, msg: &str, att: &str) -> Result<Vec<u8>, String> {
        let v = self.get(&format!("messages/{msg}/attachments/{att}"))?;
        Ok(crate::mime::b64url_decode(v.get("data").and_then(|d| d.as_str()).unwrap_or("")))
    }

    /// The raw message, for "Download message" / "Show original".
    pub fn raw(&self, msg: &str) -> Result<Vec<u8>, String> {
        let v = self.get(&format!("messages/{msg}?format=raw"))?;
        Ok(crate::mime::b64url_decode(v.get("raw").and_then(|d| d.as_str()).unwrap_or("")))
    }

    /// What changed since `start`.
    pub fn history(&self, start: u64) -> Result<History, HistoryErr> {
        let mut page: Option<String> = None;
        let mut h = History { history_id: start, added: vec![], changed: false };
        loop {
            let mut path = format!("history?startHistoryId={start}&maxResults=500");
            if let Some(p) = &page {
                path += &format!("&pageToken={}", auth::enc(p));
            }
            let v = match self.get(&path) {
                Ok(v) => v,
                Err(e) if e.starts_with("404") || e.contains("Requested entity was not found") => return Err(HistoryErr::Expired),
                Err(e) => return Err(HistoryErr::Other(e)),
            };
            if let Some(id) = v.get("historyId").and_then(|x| x.as_str()).and_then(|s| s.parse().ok()) {
                h.history_id = id;
            }
            for rec in v.get("history").and_then(|x| x.as_array()).into_iter().flatten() {
                h.changed = true;
                for a in rec.get("messagesAdded").and_then(|x| x.as_array()).into_iter().flatten() {
                    if let Some(m) = a.get("message") {
                        let id = m.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let labels = m.get("labelIds").and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                        h.added.push((id, labels));
                    }
                }
            }
            page = v.get("nextPageToken").and_then(|x| x.as_str()).map(String::from);
            if page.is_none() {
                return Ok(h);
            }
        }
    }

    // ------------------------------------------------------------------ changing

    pub fn modify_threads(&self, ids: &[String], add: &[&str], remove: &[&str]) -> Result<(), String> {
        for id in ids {
            self.post(&format!("threads/{id}/modify"), &json!({ "addLabelIds": add, "removeLabelIds": remove }))?;
        }
        Ok(())
    }

    pub fn modify_message(&self, id: &str, add: &[&str], remove: &[&str]) -> Result<(), String> {
        self.post(&format!("messages/{id}/modify"), &json!({ "addLabelIds": add, "removeLabelIds": remove })).map(|_| ())
    }

    /// Adds a message to the inbox without sending it. Returns its conversation.
    #[cfg(test)]
    pub fn put_in_inbox(&self, raw: &[u8]) -> Result<String, String> {
        let v = self.post("messages", &serde_json::json!({ "raw": crate::mime::b64url(raw), "labelIds": ["INBOX"] }))?;
        Ok(v.get("threadId").and_then(|x| x.as_str()).unwrap_or("").to_string())
    }

    pub fn trash_threads(&self, ids: &[String], undo: bool) -> Result<(), String> {
        for id in ids {
            self.request("POST", &format!("{BASE}threads/{id}/{}", if undo { "untrash" } else { "trash" }), None)?;
        }
        Ok(())
    }

    /// Gone for good (from Trash or Spam).
    pub fn delete_threads(&self, ids: &[String]) -> Result<(), String> {
        for id in ids {
            self.request("DELETE", &format!("{BASE}threads/{id}"), None)?;
        }
        Ok(())
    }

    pub fn send(&self, raw: &[u8], thread: Option<&str>) -> Result<String, String> {
        let mut body = json!({ "raw": crate::mime::b64url(raw) });
        if let Some(t) = thread {
            body["threadId"] = json!(t);
        }
        let v = self.post("messages/send", &body)?;
        Ok(v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string())
    }

    /// Creates or replaces a draft; returns its id.
    pub fn save_draft(&self, draft_id: Option<&str>, raw: &[u8], thread: Option<&str>) -> Result<String, String> {
        let mut msg = json!({ "raw": crate::mime::b64url(raw) });
        if let Some(t) = thread {
            msg["threadId"] = json!(t);
        }
        let body = json!({ "message": msg });
        let v = match draft_id {
            // deleted somewhere else meanwhile: save it as a new one
            Some(id) => match self.request("PUT", &format!("{BASE}drafts/{id}"), Some(&body)) {
                Err(e) if e.starts_with("404") => self.post("drafts", &body)?,
                r => r?,
            },
            None => self.post("drafts", &body)?,
        };
        Ok(v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string())
    }

    pub fn delete_draft(&self, id: &str) -> Result<(), String> {
        self.request("DELETE", &format!("{BASE}drafts/{id}"), None).map(|_| ())
    }

    /// The draft id belonging to a message in the Drafts label.
    pub fn draft_for_message(&self, msg_id: &str) -> Result<Option<String>, String> {
        let mut page: Option<String> = None;
        loop {
            let mut path = "drafts?maxResults=500".to_string();
            if let Some(p) = &page {
                path += &format!("&pageToken={}", auth::enc(p));
            }
            let v = self.get(&path)?;
            for d in v.get("drafts").and_then(|x| x.as_array()).into_iter().flatten() {
                if d.pointer("/message/id").and_then(|x| x.as_str()) == Some(msg_id) {
                    return Ok(d.get("id").and_then(|x| x.as_str()).map(String::from));
                }
            }
            page = v.get("nextPageToken").and_then(|x| x.as_str()).map(String::from);
            if page.is_none() {
                return Ok(None);
            }
        }
    }

    pub fn create_label(&self, name: &str) -> Result<Label, String> {
        let v = self.post("labels", &json!({ "name": name, "labelListVisibility": "labelShow", "messageListVisibility": "show" }))?;
        Ok(Label {
            id: v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            name: name.to_string(),
            system: false,
            list_visibility: "labelShow".into(),
            ..Default::default()
        })
    }

    /// Renames a label, or changes its color or whether it's in the label list.
    pub fn update_label(&self, id: &str, body: &Value) -> Result<(), String> {
        self.request("PATCH", &format!("{BASE}labels/{}", auth::enc(id)), Some(body)).map(|_| ())
    }

    /// Deletes a label (the mail keeps everything else).
    pub fn delete_label(&self, id: &str) -> Result<(), String> {
        self.request("DELETE", &format!("{BASE}labels/{}", auth::enc(id)), None).map(|_| ())
    }

    /// Every message id matching a search (for "Select all conversations that match").
    /// Exactly how many threads match, up to 500 (one id-only request; Gmail's own
    /// resultSizeEstimate is often just "201").
    pub fn count_threads(&self, labels: &[&str]) -> Result<u32, String> {
        let mut path = "threads?maxResults=500&fields=threads/id".to_string();
        for l in labels {
            path += &format!("&labelIds={}", auth::enc(l));
        }
        let v = self.get(&path)?;
        Ok(v.get("threads").and_then(|t| t.as_array()).map_or(0, |a| a.len() as u32))
    }

    pub fn all_thread_ids(&self, labels: &[&str], q: &str) -> Result<Vec<String>, String> {
        let mut out = vec![];
        let mut page: Option<String> = None;
        loop {
            let mut path = "threads?maxResults=500".to_string();
            for l in labels {
                path += &format!("&labelIds={}", auth::enc(l));
            }
            if !q.is_empty() {
                path += &format!("&q={}", auth::enc(q));
            }
            if let Some(p) = &page {
                path += &format!("&pageToken={}", auth::enc(p));
            }
            let v = self.get(&path)?;
            out.extend(v.get("threads").and_then(|t| t.as_array()).into_iter().flatten().filter_map(|t| t.get("id")?.as_str().map(String::from)));
            page = v.get("nextPageToken").and_then(|x| x.as_str()).map(String::from);
            if page.is_none() || out.len() > 20_000 {
                return Ok(out);
            }
        }
    }
}

fn api_error(status: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or(body).to_string();
    let reason = v.pointer("/error/details/0/reason").and_then(|m| m.as_str()).unwrap_or("");
    if reason == "SERVICE_DISABLED" || msg.contains("has not been used in project") || msg.contains("it is disabled") {
        return API_OFF.to_string();
    }
    if status == 403 && (reason == "ACCESS_TOKEN_SCOPE_INSUFFICIENT" || msg.contains("insufficient")) {
        return auth::REAUTH.to_string();
    }
    format!("{status} {msg}")
}

/// The Cloud Console page that switches the Gmail API on for this OAuth client's project.
pub fn enable_url(client: &ClientCreds) -> String {
    let project = client.id.split('-').next().unwrap_or("");
    format!("https://console.cloud.google.com/apis/library/gmail.googleapis.com?project={project}")
}

/// The size of the mail in a request.
fn big(body: &Value) -> usize {
    body.get("raw").or_else(|| body.pointer("/message/raw")).and_then(|r| r.as_str()).map_or(0, str::len)
}

/// `GM_API_LOG=path` logs every request (to find what uses up the API quota).
fn trace(what: &str) {
    if let Some(p) = std::env::var_os("GM_API_LOG") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(f, "{} {}", chrono::Local::now().format("%H:%M:%S%.3f"), what.chars().take(160).collect::<String>());
        }
    }
}

use crate::sources::{sender_label, RawMessage};
use crate::time_util::{iso_utc, parse_unix};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::net::TcpStream;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

pub fn is_beeper_desktop(port: u16) -> bool {
    let lsof = Command::new("/usr/sbin/lsof")
        .args(["-nP", "-t", &format!("-iTCP@127.0.0.1:{port}"), "-sTCP:LISTEN"])
        .output();
    let Ok(out) = lsof else { return false };
    let pid = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if pid.is_empty() || !pid.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let ps = Command::new("/bin/ps")
        .args(["-p", &pid, "-o", "comm="])
        .output();
    let Ok(pout) = ps else { return false };
    String::from_utf8_lossy(&pout.stdout).trim()
        == "/Applications/Beeper Desktop.app/Contents/MacOS/Beeper Desktop"
}

fn introspect(port: u16, token: &str) -> Result<Value, String> {
    if !is_beeper_desktop(port) {
        return Err("port not owned by Beeper Desktop".to_string());
    }
    let url = format!("http://127.0.0.1:{port}/oauth/introspect");
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent();
    let mut resp = agent
        .post(&url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send_form([("token", token), ("token_type_hint", "access_token")])
        .map_err(|e| format!("beeper introspect: {e}"))?;
    resp.body_mut()
        .read_json::<Value>()
        .map_err(|e| format!("beeper introspect json: {e}"))
}

fn search_page(port: u16, token: &str, params: &[(String, String)]) -> Result<Value, String> {
    if !is_beeper_desktop(port) {
        return Err("port not owned by Beeper Desktop".to_string());
    }
    let query = params
        .iter()
        .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let url = format!("http://127.0.0.1:{port}/v1/messages/search?{query}");
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent();
    let mut resp = agent
        .get(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| format!("beeper search: {e}"))?;
    resp.body_mut()
        .read_json::<Value>()
        .map_err(|e| format!("beeper search json: {e}"))
}

pub fn check_read_only_scope(grant: &Value) -> Result<(), String> {
    let active = grant.get("active").and_then(Value::as_bool) == Some(true);
    let scope_ok = match grant.get("scope") {
        Some(Value::String(s)) => s == "read",
        Some(Value::Array(arr)) => arr.len() == 1 && arr[0].as_str() == Some("read"),
        _ => false,
    };
    if !active || !scope_ok {
        return Err("Beeper token is not active read-only".to_string());
    }
    Ok(())
}

pub fn access(root: &Path) -> Result<(u16, String), String> {
    let raw = fs::read_to_string(root.join("beeper-read.json"))
        .map_err(|e| format!("read beeper-read.json: {e}"))?;
    let cfg: Value = serde_json::from_str(&raw).map_err(|e| format!("parse beeper-read.json: {e}"))?;
    let token = cfg
        .get("token")
        .and_then(Value::as_str)
        .ok_or("missing beeper token")?
        .to_string();
    let port = [23373u16, 23374u16]
        .into_iter()
        .find(|&p| is_beeper_desktop(p))
        .ok_or("Beeper Desktop not listening on 23373/23374")?;
    let grant = introspect(port, &token)?;
    check_read_only_scope(&grant)?;
    Ok((port, token))
}

pub fn messages(root: &Path, a: i64, b: i64, _w: &mut BTreeSet<String>) -> Result<Vec<RawMessage>, String> {
    let (port, token) = access(root)?;
    let mut cursor: Option<String> = None;
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    for _ in 0..200 {
        let mut params = vec![
            ("dateAfter".to_string(), iso_utc(a - 1)),
            ("dateBefore".to_string(), iso_utc(b)),
            ("limit".to_string(), "20".to_string()),
            ("includeMuted".to_string(), "true".to_string()),
            ("excludeLowPriority".to_string(), "false".to_string()),
        ];
        if let Some(cur) = &cursor {
            params.push(("cursor".to_string(), cur.clone()));
            params.push(("direction".to_string(), "before".to_string()));
        }
        let data = search_page(port, &token, &params)?;
        let Some(items) = data.get("items").and_then(Value::as_array) else {
            return Err("beeper search missing items".to_string());
        };
        for m in items {
            if m.get("isDeleted").and_then(Value::as_bool) == Some(true)
                || m.get("isHidden").and_then(Value::as_bool) == Some(true)
            {
                continue;
            }
            let Some(text) = m.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Some(ts_str) = m.get("timestamp").and_then(Value::as_str) else {
                continue;
            };
            let ts = parse_unix(ts_str)?;
            if ts < a || ts >= b {
                continue;
            }
            let acct = m.get("accountID").and_then(Value::as_str).unwrap_or("");
            let chat = m.get("chatID").and_then(Value::as_str).unwrap_or("");
            let who = if m.get("isSender").and_then(Value::as_bool) == Some(true) {
                "me".to_string()
            } else {
                sender_label(
                    m.get("senderName")
                        .or_else(|| m.get("sender"))
                        .or_else(|| m.get("senderID")),
                )
            };
            rows.push(RawMessage {
                ts,
                thread: format!("{acct}:{chat}"),
                sender: who,
                body: text.to_string(),
            });
        }
        if data.get("hasMore").and_then(Value::as_bool) != Some(true) {
            return Ok(rows);
        }
        let next = data
            .get("oldestCursor")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or("beeper missing oldestCursor")?
            .to_string();
        if !seen.insert(next.clone()) {
            return Err("beeper repeated cursor".to_string());
        }
        cursor = Some(next);
    }
    Err("beeper exceeded 200 pages".to_string())
}

/// Fetch up to `limit` recent messages in one Beeper thread strictly before `before_ts`.
/// `thread_key` is formatted as `"{accountID}:{chatID}"`.
pub fn recent_thread_messages(
    root: &Path,
    thread_key: &str,
    before_ts: i64,
    limit: usize,
) -> Result<Vec<RawMessage>, String> {
    let chat_id = thread_key
        .split_once(':')
        .map(|(_, c)| c)
        .unwrap_or(thread_key)
        .trim();
    if chat_id.is_empty() {
        return Ok(Vec::new());
    }
    let (port, token) = access(root)?;
    let lim = limit.clamp(1, 50).to_string();
    let params = vec![
        ("chatIDs".to_string(), chat_id.to_string()),
        ("dateBefore".to_string(), iso_utc(before_ts)),
        ("limit".to_string(), lim),
        ("includeMuted".to_string(), "true".to_string()),
        ("excludeLowPriority".to_string(), "false".to_string()),
    ];
    let data = search_page(port, &token, &params)?;
    let Some(items) = data.get("items").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    for m in items {
        if m.get("isDeleted").and_then(Value::as_bool) == Some(true)
            || m.get("isHidden").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let Some(text) = m.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(ts_str) = m.get("timestamp").and_then(Value::as_str) else {
            continue;
        };
        let Ok(ts) = parse_unix(ts_str) else {
            continue;
        };
        if ts >= before_ts {
            continue;
        }
        let who = if m.get("isSender").and_then(Value::as_bool) == Some(true) {
            "me".to_string()
        } else {
            sender_label(
                m.get("senderName")
                    .or_else(|| m.get("sender"))
                    .or_else(|| m.get("senderID")),
            )
        };
        rows.push(RawMessage {
            ts,
            thread: thread_key.to_string(),
            sender: who,
            body: text.to_string(),
        });
    }
    rows.sort_by_key(|r| r.ts);
    Ok(rows)
}

/// Broad read-only search across Beeper message history.
pub fn search_messages(
    root: &Path,
    query: &str,
    days_back: i64,
    limit: usize,
    now: i64,
) -> Result<Vec<RawMessage>, String> {
    let q = query.trim();
    if q.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let (port, token) = access(root)?;
    let since = now - days_back.clamp(1, 365) * 86_400;
    let params = vec![
        ("query".to_string(), q.to_string()),
        ("dateAfter".to_string(), iso_utc(since)),
        ("dateBefore".to_string(), iso_utc(now)),
        ("limit".to_string(), limit.clamp(1, 25).to_string()),
        ("includeMuted".to_string(), "true".to_string()),
        ("excludeLowPriority".to_string(), "false".to_string()),
    ];
    let data = search_page(port, &token, &params)?;
    let Some(items) = data.get("items").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    for m in items {
        if m.get("isDeleted").and_then(Value::as_bool) == Some(true)
            || m.get("isHidden").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let Some(text) = m.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(ts_str) = m.get("timestamp").and_then(Value::as_str) else {
            continue;
        };
        let Ok(ts) = parse_unix(ts_str) else {
            continue;
        };
        if ts < since || ts > now {
            continue;
        }
        let acct = m.get("accountID").and_then(Value::as_str).unwrap_or("");
        let chat = m.get("chatID").and_then(Value::as_str).unwrap_or("");
        let who = if m.get("isSender").and_then(Value::as_bool) == Some(true) {
            "me".to_string()
        } else {
            sender_label(
                m.get("senderName")
                    .or_else(|| m.get("sender"))
                    .or_else(|| m.get("senderID")),
            )
        };
        rows.push(RawMessage {
            ts,
            thread: format!("{acct}:{chat}"),
            sender: who,
            body: text.to_string(),
        });
    }
    rows.sort_by_key(|r| r.ts);
    Ok(rows)
}

pub fn subscribe(root: &Path) -> Result<WebSocket<MaybeTlsStream<TcpStream>>, String> {
    let (port, token) = access(root)?;
    let url = format!("ws://127.0.0.1:{port}/v1/ws");
    let mut req = url
        .into_client_request()
        .map_err(|e| format!("beeper ws req: {e}"))?;
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|e| format!("beeper auth header: {e}"))?,
    );
    let stream = TcpStream::connect_timeout(
        &format!("127.0.0.1:{port}").parse().unwrap(),
        Duration::from_secs(10),
    )
    .map_err(|e| format!("beeper ws connect: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let (mut ws, _) = tungstenite::client::client(req, MaybeTlsStream::Plain(stream))
        .map_err(|e| format!("beeper ws handshake: {e}"))?;
    let sub = json!({"type": "subscriptions.set", "requestID": "review", "chatIDs": ["*"]}).to_string();
    ws.send(Message::Text(sub.into()))
        .map_err(|e| format!("beeper ws send: {e}"))?;
    for _ in 0..5 {
        let msg = ws.read().map_err(|e| format!("beeper ws read: {e}"))?;
        if let Message::Text(txt) = msg
            && let Ok(packet) = serde_json::from_str::<Value>(&txt)
            && packet.get("type").and_then(Value::as_str) == Some("subscriptions.updated")
            && packet.get("chatIDs").and_then(Value::as_array).is_some_and(|a| {
                a.len() == 1 && a[0].as_str() == Some("*")
            })
        {
            return Ok(ws);
        }
    }
    let _ = ws.close(None);
    Err("beeper ws subscription not acknowledged".to_string())
}

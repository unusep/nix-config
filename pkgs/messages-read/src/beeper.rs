use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Deserialize)]
pub struct ChatsReq {
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct SearchReq {
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub chat_id: Option<String>,
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default)]
    pub since_hours: Option<f64>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct ChatSummary {
    pub chat_id: String,
    pub network: String,
    pub account_id: String,
    pub title: String,
    pub chat_type: String,
    pub last_activity: String,
    pub unread_count: u64,
    pub participant_count: usize,
}

#[derive(Debug, Serialize)]
pub struct MsgSummary {
    pub chat_id: String,
    pub chat_title: String,
    pub network: String,
    pub account_id: String,
    pub timestamp: String,
    pub sender: String,
    pub is_from_me: bool,
    pub text: String,
}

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

fn access(root: &Path) -> Result<(u16, String), String> {
    let raw = fs::read_to_string(root.join("beeper-read.json"))
        .map_err(|e| format!("read beeper-read.json: {e}"))?;
    let cfg: Value = serde_json::from_str(&raw).map_err(|e| format!("parse beeper-read.json: {e}"))?;
    let token = cfg
        .get("token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or("missing beeper token")?
        .to_string();
    let port = [23373u16, 23374u16]
        .into_iter()
        .find(|&p| is_beeper_desktop(p))
        .ok_or("Beeper Desktop not listening on 23373/23374")?;
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .new_agent();
    let mut resp = agent
        .post(&format!("http://127.0.0.1:{port}/oauth/introspect"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send_form([("token", token.as_str()), ("token_type_hint", "access_token")])
        .map_err(|e| format!("beeper introspect: {e}"))?;
    let grant: Value = resp
        .body_mut()
        .read_json()
        .map_err(|e| format!("beeper introspect json: {e}"))?;
    check_read_only_scope(&grant)?;
    Ok((port, token))
}

fn get_json(port: u16, token: &str, path: &str, params: &[(String, String)]) -> Result<Value, String> {
    if !is_beeper_desktop(port) {
        return Err("port not owned by Beeper Desktop".to_string());
    }
    let query = params
        .iter()
        .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let url = if query.is_empty() {
        format!("http://127.0.0.1:{port}{path}")
    } else {
        format!("http://127.0.0.1:{port}{path}?{query}")
    };
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent();
    let mut resp = agent
        .get(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| format!("beeper GET {path}: {e}"))?;
    resp.body_mut()
        .read_json()
        .map_err(|e| format!("beeper JSON {path}: {e}"))
}

pub fn network_matches(filter: &str, account_id: &str, network: &str) -> bool {
    let f = filter.trim().to_ascii_lowercase();
    if f.is_empty() {
        return true;
    }
    let acct = account_id.to_ascii_lowercase();
    let net = network.to_ascii_lowercase();
    // Friendly alias: "messenger" or "fb" matches Beeper's "facebookgo" / "facebook".
    if matches!(f.as_str(), "messenger" | "fb" | "fb messenger" | "facebook messenger") {
        return acct.contains("facebook") || net.contains("facebook") || net.contains("messenger");
    }
    acct.contains(&f) || net.contains(&f)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

pub fn list_chats(root: &Path, req: &ChatsReq) -> Result<Vec<ChatSummary>, String> {
    let (port, token) = access(root)?;
    let want = req.limit.unwrap_or(30).clamp(1, 100);
    let q_lower = req
        .query
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let net_filter = req.network.as_deref().unwrap_or("");

    let mut cursor: Option<String> = None;
    let mut out = Vec::new();
    for _ in 0..10 {
        let mut params = vec![("limit".to_string(), "50".to_string())];
        if let Some(ref c) = cursor {
            params.push(("cursor".to_string(), c.clone()));
            params.push(("direction".to_string(), "before".to_string()));
        }
        let data = get_json(port, &token, "/v1/chats", &params)?;
        let items = data
            .get("items")
            .and_then(Value::as_array)
            .ok_or("beeper chats missing items")?;
        for c in items {
            let account_id = c.get("accountID").and_then(Value::as_str).unwrap_or("");
            let network = c.get("network").and_then(Value::as_str).unwrap_or("");
            if !network_matches(net_filter, account_id, network) {
                continue;
            }
            let title = c.get("title").and_then(Value::as_str).unwrap_or("");
            let participants = c
                .get("participants")
                .and_then(|p| p.get("items").and_then(Value::as_array).or_else(|| p.as_array()));
            let pcount = participants.map(|a| a.len()).unwrap_or(0);
            if let Some(ref ql) = q_lower {
                let title_hit = title.to_ascii_lowercase().contains(ql);
                let part_hit = participants.is_some_and(|arr| {
                    arr.iter().any(|p| {
                        p.get("fullName")
                            .or_else(|| p.get("username"))
                            .and_then(Value::as_str)
                            .is_some_and(|n| n.to_ascii_lowercase().contains(ql))
                    })
                });
                if !title_hit && !part_hit {
                    continue;
                }
            }
            out.push(ChatSummary {
                chat_id: c.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                network: network.to_string(),
                account_id: account_id.to_string(),
                title: title.to_string(),
                chat_type: c.get("type").and_then(Value::as_str).unwrap_or("").to_string(),
                last_activity: c.get("lastActivity").and_then(Value::as_str).unwrap_or("").to_string(),
                unread_count: c.get("unreadCount").and_then(Value::as_u64).unwrap_or(0),
                participant_count: pcount,
            });
            if out.len() >= want {
                return Ok(out);
            }
        }
        if data.get("hasMore").and_then(Value::as_bool) != Some(true) {
            break;
        }
        match data.get("oldestCursor").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            Some(next) => cursor = Some(next.to_string()),
            None => break,
        }
    }
    Ok(out)
}

pub fn search_messages(root: &Path, req: &SearchReq) -> Result<Vec<MsgSummary>, String> {
    let (port, token) = access(root)?;
    let want = req.limit.unwrap_or(40).clamp(1, 100);
    let since_hours = req.since_hours.unwrap_or(48.0).clamp(0.1, 24.0 * 90.0);
    let now_ts = Utc::now().timestamp();
    let after_ts = now_ts - (since_hours * 3600.0) as i64;
    let after_iso = DateTime::<Utc>::from_timestamp(after_ts, 0)
        .expect("valid timestamp")
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();

    let net_filter = req.network.as_deref().unwrap_or("");
    let q_lower = req
        .query
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let mut cursor: Option<String> = None;
    let mut out = Vec::new();
    for _ in 0..10 {
        let mut params = vec![
            ("limit".to_string(), "20".to_string()),
            ("includeMuted".to_string(), "true".to_string()),
            ("excludeLowPriority".to_string(), "false".to_string()),
        ];
        // When querying a specific chat_id without an explicit since_hours, don't clip too aggressively.
        if req.chat_id.is_none() || req.since_hours.is_some() {
            params.push(("dateAfter".to_string(), after_iso.clone()));
        }
        if let Some(ref cid) = req.chat_id.as_deref().filter(|s| !s.trim().is_empty()) {
            params.push(("chatIDs".to_string(), cid.trim().to_string()));
        }
        if let Some(ref q) = req.query.as_deref().filter(|s| !s.trim().is_empty()) {
            params.push(("query".to_string(), q.trim().to_string()));
        }
        if let Some(ref c) = cursor {
            params.push(("cursor".to_string(), c.clone()));
            params.push(("direction".to_string(), "before".to_string()));
        }
        let data = get_json(port, &token, "/v1/messages/search", &params)?;
        let chats_map = data.get("chats").and_then(Value::as_object);
        let items = data
            .get("items")
            .and_then(Value::as_array)
            .ok_or("beeper search missing items")?;
        for m in items {
            if m.get("isDeleted").and_then(Value::as_bool) == Some(true)
                || m.get("isHidden").and_then(Value::as_bool) == Some(true)
            {
                continue;
            }
            let text = m.get("text").and_then(Value::as_str).unwrap_or("");
            if text.is_empty() {
                continue;
            }
            let account_id = m.get("accountID").and_then(Value::as_str).unwrap_or("");
            let chat_id = m.get("chatID").and_then(Value::as_str).unwrap_or("");
            let chat_meta = chats_map.and_then(|cm| cm.get(chat_id));
            let network = chat_meta
                .and_then(|cm| cm.get("network"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if !network_matches(net_filter, account_id, network) {
                continue;
            }
            let chat_title = chat_meta
                .and_then(|cm| cm.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let is_from_me = m.get("isSender").and_then(Value::as_bool) == Some(true);
            let sender = if is_from_me {
                "me".to_string()
            } else {
                m.get("senderName")
                    .or_else(|| m.get("senderID"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string()
            };
            if let Some(ref ql) = q_lower {
                // Beeper server already filters `query`, keep a soft guard just in case.
                if !text.to_ascii_lowercase().contains(ql)
                    && !sender.to_ascii_lowercase().contains(ql)
                    && !chat_title.to_ascii_lowercase().contains(ql)
                {
                    continue;
                }
            }
            out.push(MsgSummary {
                chat_id: chat_id.to_string(),
                chat_title: chat_title.to_string(),
                network: network.to_string(),
                account_id: account_id.to_string(),
                timestamp: m.get("timestamp").and_then(Value::as_str).unwrap_or("").to_string(),
                sender,
                is_from_me,
                text: truncate_chars(text, 1000),
            });
            if out.len() >= want {
                return Ok(out);
            }
        }
        if data.get("hasMore").and_then(Value::as_bool) != Some(true) {
            break;
        }
        match data.get("oldestCursor").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            Some(next) => cursor = Some(next.to_string()),
            None => break,
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn messenger_alias_matches_facebookgo() {
        assert!(network_matches("messenger", "facebookgo.123", ""));
        assert!(network_matches("fb", "facebookgo.123", "Facebook"));
        assert!(network_matches("facebook messenger", "facebookgo.123", ""));
        assert!(!network_matches("messenger", "instagramgo.456", "Instagram"));
        assert!(network_matches("", "instagramgo.456", "Instagram"));
    }

    #[test]
    fn read_only_scope_check_enforced() {
        assert!(check_read_only_scope(&json!({"active": true, "scope": "read"})).is_ok());
        assert!(check_read_only_scope(&json!({"active": true, "scope": "read write"})).is_err());
        assert!(check_read_only_scope(&json!({"active": false, "scope": "read"})).is_err());
    }
}

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Deserialize)]
pub struct ImsgChatsReq {
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct ImsgHistoryReq {
    pub chat_id: i64,
    #[serde(default)]
    pub since_hours: Option<f64>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct ImsgChat {
    pub chat_id: i64,
    pub name: String,
    pub identifier: String,
    pub is_group: bool,
    pub last_message_at: String,
    pub unread_count: u64,
    pub participants: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ImsgMessage {
    pub created_at: String,
    pub sender: String,
    pub is_from_me: bool,
    pub text: String,
}

fn imsg_path() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let user = std::env::var("USER").unwrap_or_else(|_| "deshunc".to_string());
    let candidates = [
        home.join(".nix-profile/bin/imsg"),
        PathBuf::from(format!("/etc/profiles/per-user/{user}/bin/imsg")),
        home.join(".hermes/tools/imsg-nix/bin/imsg"),
    ];
    candidates
        .iter()
        .find(|p| p.is_file())
        .cloned()
        .unwrap_or_else(|| candidates[0].clone())
}

fn imsg_call(cmd: &str, extra_args: &[String]) -> Result<Vec<Value>, String> {
    if !matches!(cmd, "chats" | "history") {
        return Err(format!("disallowed imsg subcommand: {cmd}"));
    }
    let path = imsg_path();
    if !path.is_file() {
        return Err(format!("imsg not found at {}", path.display()));
    }
    let out = Command::new(&path)
        .arg(cmd)
        .args(extra_args)
        .arg("--json")
        .env("IMSG_CONTACTS_SOURCE", "addressbook")
        .output()
        .map_err(|e| format!("exec imsg: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let brief = stderr.lines().next().unwrap_or("non-zero exit");
        return Err(format!("imsg {cmd} failed: {brief}"));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut items = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let obj: Value =
            serde_json::from_str(trimmed).map_err(|e| format!("imsg {cmd} bad json: {e}"))?;
        if obj.get("error").is_some_and(|v| !v.is_null()) {
            return Err(format!("imsg {cmd} returned error object"));
        }
        items.push(obj);
    }
    Ok(items)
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

pub fn list_chats(req: &ImsgChatsReq) -> Result<Vec<ImsgChat>, String> {
    let want = req.limit.unwrap_or(25).clamp(1, 100);
    let q_lower = req
        .query
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let fetch_lim = if q_lower.is_some() { 200 } else { want };
    let raw = imsg_call("chats", &["--limit".to_string(), fetch_lim.to_string()])?;
    let mut out = Vec::new();
    for c in raw {
        let chat_id = match c.get("id").and_then(Value::as_i64) {
            Some(id) => id,
            None => continue,
        };
        let name = c
            .get("display_name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| c.get("name").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        let identifier = c.get("identifier").and_then(Value::as_str).unwrap_or("").to_string();
        let participants: Vec<String> = c
            .get("participants")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default();
        if let Some(ref ql) = q_lower {
            let hit = name.to_ascii_lowercase().contains(ql)
                || identifier.to_ascii_lowercase().contains(ql)
                || participants.iter().any(|p| p.to_ascii_lowercase().contains(ql));
            if !hit {
                continue;
            }
        }
        out.push(ImsgChat {
            chat_id,
            name,
            identifier,
            is_group: c.get("is_group").and_then(Value::as_bool).unwrap_or(false),
            last_message_at: c
                .get("last_message_at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            unread_count: c.get("unread_count").and_then(Value::as_u64).unwrap_or(0),
            participants,
        });
        if out.len() >= want {
            break;
        }
    }
    Ok(out)
}

pub fn chat_history(req: &ImsgHistoryReq) -> Result<Vec<ImsgMessage>, String> {
    if req.chat_id <= 0 {
        return Err("chat_id must be a positive integer".to_string());
    }
    let want = req.limit.unwrap_or(30).clamp(1, 100);
    let mut args = vec![
        "--chat-id".to_string(),
        req.chat_id.to_string(),
        "--limit".to_string(),
        want.to_string(),
    ];
    if let Some(hours) = req.since_hours {
        let clamped = hours.clamp(0.1, 24.0 * 90.0);
        let start_ts = Utc::now().timestamp() - (clamped * 3600.0) as i64;
        let start_iso = DateTime::<Utc>::from_timestamp(start_ts, 0)
            .expect("valid timestamp")
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        args.push("--start".to_string());
        args.push(start_iso);
    }
    let raw = imsg_call("history", &args)?;
    let mut out = Vec::new();
    for m in raw {
        if m.get("is_unsent").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let text = match m.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            Some(t) => t,
            None => continue,
        };
        let is_from_me = m.get("is_from_me").and_then(Value::as_bool).unwrap_or(false);
        let sender = if is_from_me {
            "me".to_string()
        } else {
            m.get("sender_name")
                .or_else(|| m.get("sender"))
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string()
        };
        out.push(ImsgMessage {
            created_at: m.get("created_at").and_then(Value::as_str).unwrap_or("").to_string(),
            sender,
            is_from_me,
            text: truncate_chars(text, 1000),
        });
    }
    Ok(out)
}

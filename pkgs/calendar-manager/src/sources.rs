use crate::time_util::{iso_utc, parse_unix};
use crate::validate::CalEvent;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

pub const TARGET: &str = "deshunc@gmail.com";

#[derive(Debug, Clone)]
pub struct RawMessage {
    pub ts: i64,
    pub thread: String,
    pub sender: String,
    pub body: String,
}

pub fn home_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME set"))
}

pub fn imsg_path() -> PathBuf {
    let home = home_dir();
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
        .unwrap_or_else(|| candidates[2].clone())
}

pub fn hermes_cli() -> PathBuf {
    home_dir().join(".local/bin/hermes")
}

pub fn sender_label(v: Option<&Value>) -> String {
    let raw = match v {
        Some(Value::Object(map)) => map
            .get("name")
            .or_else(|| map.get("email"))
            .or_else(|| map.get("address"))
            .and_then(|x| x.as_str())
            .unwrap_or("other"),
        Some(Value::String(s)) => s.as_str(),
        _ => "other",
    };
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let clipped: String = collapsed.chars().take(90).collect();
    if clipped.is_empty() {
        "other".to_string()
    } else {
        clipped
    }
}

pub fn google_call(tool: &str, args: Value) -> Result<Value, String> {
    let connector = match tool {
        "GMAIL_GET_PROFILE" | "GMAIL_FETCH_EMAILS" => "gmail",
        "GOOGLECALENDAR_GET_CALENDAR" | "GOOGLECALENDAR_EVENTS_LIST" => "googlecalendar",
        _ => return Err(format!("disallowed Google tool: {tool}")),
    };
    let args_json = serde_json::to_string(&args).map_err(|e| format!("encode args: {e}"))?;
    let out = Command::new(hermes_cli())
        .args(["--profile", "default", "connectors", "call", connector, tool, "--args", &args_json])
        .env("HERMES_HOME", home_dir().join(".hermes"))
        .output()
        .map_err(|e| format!("exec hermes connectors: {e}"))?;
    if !out.status.success() {
        let code = out.status.code().unwrap_or(-1);
        return Err(format!("hermes connectors {tool} exited {code}"));
    }
    let doc: Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("parse {tool} json: {e}"))?;
    if doc.get("tool").and_then(Value::as_str) != Some(tool)
        || doc.pointer("/data/successful").and_then(Value::as_bool) != Some(true)
    {
        let err = doc
            .pointer("/data/error")
            .and_then(Value::as_str)
            .unwrap_or("unsuccessful response");
        return Err(format!("{tool} failed: {err}"));
    }
    doc.pointer("/data/data")
        .cloned()
        .ok_or_else(|| format!("{tool} missing data field"))
}

fn google_pages(tool: &str, cursor_key: &str, mut args: Value) -> Result<Vec<Value>, String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for _ in 0..50 {
        let data = google_call(tool, args.clone())?;
        let cursor = data
            .get("nextPageToken")
            .or_else(|| data.get("next_page_token"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        out.push(data);
        match cursor {
            None => return Ok(out),
            Some(c) => {
                if !seen.insert(c.clone()) {
                    return Err(format!("{tool} repeated page cursor"));
                }
                if let Some(obj) = args.as_object_mut() {
                    obj.insert(cursor_key.to_string(), Value::String(c));
                }
            }
        }
    }
    Err(format!("{tool} exceeded 50 pages"))
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

pub fn gmail(a: i64, b: i64, warnings: &mut BTreeSet<String>) -> Result<Vec<RawMessage>, String> {
    let profile = google_call("GMAIL_GET_PROFILE", json!({}))?;
    let email = profile
        .get("emailAddress")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !email.eq_ignore_ascii_case(TARGET) {
        return Err("unexpected Gmail account".to_string());
    }
    let pages = google_pages(
        "GMAIL_FETCH_EMAILS",
        "page_token",
        json!({
            "user_id": TARGET,
            "query": format!("after:{} before:{b} -in:drafts", a - 1),
            "max_results": 50,
            "include_payload": false,
            "include_spam_trash": false,
            "verbose": false,
        }),
    )?;
    let mut rows = Vec::new();
    for page in pages {
        let Some(msgs) = page.get("messages").and_then(Value::as_array) else {
            continue;
        };
        for m in msgs {
            let parsed = (|| -> Result<Option<RawMessage>, String> {
                let ts = if let Some(ms_str) = m.get("internalDate").and_then(Value::as_str) {
                    ms_str.parse::<i64>().map_err(|e| e.to_string())? / 1000
                } else if let Some(ms) = m.get("internalDate").and_then(Value::as_i64) {
                    ms / 1000
                } else {
                    let d = m
                        .get("messageTimestamp")
                        .or_else(|| m.get("date"))
                        .and_then(Value::as_str)
                        .ok_or("missing date")?;
                    parse_unix(d)?
                };
                if ts < a || ts >= b {
                    return Ok(None);
                }
                let labels: Vec<&str> = m
                    .get("labelIds")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                if labels.iter().any(|l| matches!(*l, "DRAFT" | "SPAM" | "TRASH")) {
                    return Ok(None);
                }
                let preview = match m.get("snippet").or_else(|| m.get("preview")) {
                    Some(Value::Object(obj)) => obj.get("body").and_then(Value::as_str).unwrap_or(""),
                    Some(Value::String(s)) => s.as_str(),
                    _ => "",
                };
                if preview.is_empty() {
                    warnings.insert("Gmail missing previews".to_string());
                }
                let subj = m.get("subject").and_then(Value::as_str).unwrap_or("");
                let text = format!("{subj}\n{}", html_unescape(preview))
                    .trim()
                    .to_string();
                if text.is_empty() {
                    return Ok(None);
                }
                let thread = m
                    .get("threadId")
                    .or_else(|| m.get("messageId"))
                    .or_else(|| m.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                let who = if labels.contains(&"SENT") {
                    "me".to_string()
                } else {
                    sender_label(m.get("sender").or_else(|| m.get("from")))
                };
                Ok(Some(RawMessage {
                    ts,
                    thread,
                    sender: who,
                    body: text,
                }))
            })();
            match parsed {
                Ok(Some(row)) => rows.push(row),
                Ok(None) => {}
                Err(_) => {
                    warnings.insert("Gmail incomplete".to_string());
                }
            }
        }
    }
    Ok(rows)
}

pub fn has_other_attendees(event: &Value) -> bool {
    event
        .get("attendees")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .any(|a| a.get("self").and_then(Value::as_bool) != Some(true))
        })
}

pub fn calendar_events(a: i64, b: i64) -> Result<Vec<CalEvent>, String> {
    let cal = google_call("GOOGLECALENDAR_GET_CALENDAR", json!({"calendar_id": "primary"}))?;
    let cid = cal
        .pointer("/calendar_data/id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !cid.eq_ignore_ascii_case(TARGET) {
        return Err("unexpected primary calendar".to_string());
    }
    let pages = google_pages(
        "GOOGLECALENDAR_EVENTS_LIST",
        "pageToken",
        json!({
            "calendarId": TARGET,
            "timeMin": iso_utc(a),
            "timeMax": iso_utc(b),
            "fields": "items(id,status,start,end,summary,recurringEventId,attendeesOmitted,attendees(self)),nextPageToken",
            "singleEvents": true,
            "showDeleted": false,
            "maxResults": 250,
        }),
    )?;
    let mut out = Vec::new();
    for page in pages {
        let Some(items) = page.get("items").and_then(Value::as_array) else {
            continue;
        };
        for e in items {
            if e.get("status").and_then(Value::as_str) == Some("cancelled") {
                continue;
            }
            let start_str = e
                .pointer("/start/dateTime")
                .or_else(|| e.pointer("/start/date"))
                .and_then(Value::as_str)
                .ok_or("event missing start")?;
            let end_str = e
                .pointer("/end/dateTime")
                .or_else(|| e.pointer("/end/date"))
                .and_then(Value::as_str)
                .ok_or("event missing end")?;
            let start = parse_unix(start_str)?;
            let end = parse_unix(end_str)?;
            if end <= start {
                return Err("event end <= start".to_string());
            }
            let blocked = e.get("recurringEventId").is_some_and(|v| !v.is_null())
                || has_other_attendees(e)
                || e.get("attendeesOmitted").and_then(Value::as_bool) == Some(true)
                || e.pointer("/start/date").is_some();
            let summary = e
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let id = e.get("id").and_then(Value::as_str).map(str::to_string);
            out.push((summary, start, end, blocked, id));
        }
    }
    Ok(out)
}

pub fn calendar(now: i64) -> Result<(String, Vec<CalEvent>), String> {
    // Include the past 7 days so same-day/recent meetings remain visible for reschedule/delete context.
    Ok((
        TARGET.to_string(),
        calendar_events(now - 7 * 86_400, now + 92 * 86_400)?,
    ))
}

/// Broad read-only Gmail search across history (no drafts/spam/trash, previews only).
pub fn gmail_search(
    keyword: &str,
    days_back: i64,
    limit: usize,
    now: i64,
) -> Result<Vec<RawMessage>, String> {
    let kw = keyword.trim();
    if kw.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let profile = google_call("GMAIL_GET_PROFILE", json!({}))?;
    let email = profile
        .get("emailAddress")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !email.eq_ignore_ascii_case(TARGET) {
        return Err("unexpected Gmail account".to_string());
    }
    let after = now - days_back.clamp(1, 365) * 86_400;
    let max_results = limit.clamp(1, 25);
    let safe_kw = kw.replace('"', " ");
    let data = google_call(
        "GMAIL_FETCH_EMAILS",
        json!({
            "user_id": TARGET,
            "query": format!("\"{safe_kw}\" after:{after} -in:drafts"),
            "max_results": max_results,
            "include_payload": false,
            "include_spam_trash": false,
            "verbose": false,
        }),
    )?;
    let mut rows = Vec::new();
    let Some(msgs) = data.get("messages").and_then(Value::as_array) else {
        return Ok(rows);
    };
    for m in msgs {
        let ts = if let Some(ms_str) = m.get("internalDate").and_then(Value::as_str) {
            ms_str.parse::<i64>().unwrap_or(0) / 1000
        } else if let Some(ms) = m.get("internalDate").and_then(Value::as_i64) {
            ms / 1000
        } else if let Some(d) = m
            .get("messageTimestamp")
            .or_else(|| m.get("date"))
            .and_then(Value::as_str)
        {
            parse_unix(d).unwrap_or(0)
        } else {
            0
        };
        if ts == 0 {
            continue;
        }
        let labels: Vec<&str> = m
            .get("labelIds")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if labels.iter().any(|l| matches!(*l, "DRAFT" | "SPAM" | "TRASH")) {
            continue;
        }
        let preview = match m.get("snippet").or_else(|| m.get("preview")) {
            Some(Value::Object(obj)) => obj.get("body").and_then(Value::as_str).unwrap_or(""),
            Some(Value::String(s)) => s.as_str(),
            _ => "",
        };
        let subj = m.get("subject").and_then(Value::as_str).unwrap_or("");
        let text = format!("{subj}\n{}", html_unescape(preview))
            .trim()
            .to_string();
        if text.is_empty() {
            continue;
        }
        let thread = m
            .get("threadId")
            .or_else(|| m.get("messageId"))
            .or_else(|| m.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let who = if labels.contains(&"SENT") {
            "me".to_string()
        } else {
            sender_label(m.get("sender").or_else(|| m.get("from")))
        };
        rows.push(RawMessage {
            ts,
            thread,
            sender: who,
            body: text,
        });
    }
    rows.sort_by_key(|r| r.ts);
    Ok(rows)
}

pub fn imsg_call(cmd: &str, extra_args: &[&str], contacts_source: Option<&str>) -> Result<Vec<Value>, String> {
    if !matches!(cmd, "chats" | "history") {
        return Err(format!("disallowed imsg subcommand: {cmd}"));
    }
    let path = imsg_path();
    if !path.is_file() {
        return Err(format!("imsg not found at {}", path.display()));
    }
    let mut c = Command::new(&path);
    c.arg(cmd).args(extra_args).arg("--json");
    if let Some(src) = contacts_source {
        c.env("IMSG_CONTACTS_SOURCE", src);
    }
    let out = c.output().map_err(|e| format!("exec imsg: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let reason = if stderr.to_lowercase().contains("authorization denied")
            || stderr.to_lowercase().contains("permission")
        {
            "authorization denied (Full Disk Access)"
        } else {
            "non-zero exit"
        };
        return Err(format!("imsg {cmd} failed: {reason}"));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut items = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let obj: Value =
            serde_json::from_str(line).map_err(|e| format!("imsg {cmd} bad json: {e}"))?;
        if !obj.is_object() || obj.get("error").is_some_and(|v| !v.is_null()) {
            return Err(format!("imsg {cmd} returned error object"));
        }
        items.push(obj);
    }
    Ok(items)
}

fn chat_updated(chat: &Value) -> Option<&str> {
    chat.get("last_message_at")
        .or_else(|| chat.get("last_message_date"))
        .and_then(Value::as_str)
}

pub fn imessage(a: i64, b: i64, warnings: &mut BTreeSet<String>) -> Result<Vec<RawMessage>, String> {
    let mut limit = 500usize;
    let chats = loop {
        let lim_str = limit.to_string();
        let list = imsg_call("chats", &["--limit", &lim_str], Some("addressbook"))?;
        let done = list.len() < limit
            || list
                .last()
                .and_then(chat_updated)
                .and_then(|s| parse_unix(s).ok())
                .is_some_and(|ts| ts < a);
        if done {
            break list;
        }
        if limit >= 8000 {
            warnings.insert("iMessage partial".to_string());
            break list;
        }
        limit *= 2;
    };

    let mut rows = Vec::new();
    for chat in chats {
        if chat.get("service").and_then(Value::as_str) != Some("iMessage") {
            continue;
        }
        if let Some(upd) = chat_updated(&chat)
            && parse_unix(upd).is_ok_and(|ts| ts < a)
        {
            continue;
        }
        let Some(cid_num) = chat.get("id").and_then(Value::as_i64) else {
            continue;
        };
        let cid = cid_num.to_string();
        let start_iso = iso_utc(a);
        let end_iso = iso_utc(b);
        let history = imsg_call(
            "history",
            &["--chat-id", &cid, "--start", &start_iso, "--end", &end_iso, "--limit", "1000"],
            Some("addressbook"),
        )?;
        let count = history.len();
        for msg in history {
            if msg
                .get("service")
                .and_then(Value::as_str)
                .unwrap_or("iMessage")
                != "iMessage"
            {
                continue;
            }
            if msg.get("is_unsent").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let Some(body) = msg.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Some(created) = msg.get("created_at").and_then(Value::as_str) else {
                continue;
            };
            let ts = parse_unix(created)?;
            if ts < a || ts >= b {
                continue;
            }
            let is_from_me = msg.get("is_from_me").and_then(Value::as_bool).unwrap_or(false);
            let who = if is_from_me {
                "me".to_string()
            } else {
                let direct = chat.get("is_group").and_then(Value::as_bool) == Some(false)
                    && msg.get("is_group").and_then(Value::as_bool) != Some(true);
                let name_val = msg
                    .get("sender_name")
                    .filter(|v| !v.is_null() && v.as_str() != Some(""))
                    .or_else(|| {
                        if direct {
                            chat.get("contact_name")
                                .filter(|v| !v.is_null() && v.as_str() != Some(""))
                        } else {
                            None
                        }
                    })
                    .or_else(|| msg.get("sender"));
                sender_label(name_val)
            };
            rows.push(RawMessage {
                ts,
                thread: cid.clone(),
                sender: who,
                body: body.to_string(),
            });
        }
        if count >= 1000 {
            warnings.insert("iMessage partial".to_string());
        }
    }
    Ok(rows)
}

/// Broad read-only search across iMessage chats in the last `days_back` days.
pub fn imessage_search(
    keyword: &str,
    days_back: i64,
    limit: usize,
    now: i64,
) -> Result<Vec<RawMessage>, String> {
    let needle = keyword.trim().to_lowercase();
    if needle.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let since = now - days_back.clamp(1, 365) * 86_400;
    let cap = limit.clamp(1, 25);
    let chats = imsg_call("chats", &["--limit", "500"], Some("addressbook"))?;
    let start_iso = iso_utc(since);
    let end_iso = iso_utc(now);
    let mut matches = Vec::new();
    for chat in chats {
        if chat.get("service").and_then(Value::as_str) != Some("iMessage") {
            continue;
        }
        if let Some(upd) = chat_updated(&chat)
            && parse_unix(upd).is_ok_and(|ts| ts < since)
        {
            continue;
        }
        let Some(cid_num) = chat.get("id").and_then(Value::as_i64) else {
            continue;
        };
        let cid = cid_num.to_string();
        let contact_name = chat
            .get("contact_name")
            .and_then(Value::as_str)
            .unwrap_or("");
        let direct = chat.get("is_group").and_then(Value::as_bool) == Some(false);
        let contact_matches = contact_name.to_lowercase().contains(&needle);
        let history = match imsg_call(
            "history",
            &["--chat-id", &cid, "--start", &start_iso, "--end", &end_iso, "--limit", "200"],
            Some("addressbook"),
        ) {
            Ok(h) => h,
            Err(_) => continue,
        };
        for msg in history {
            if msg.get("is_unsent").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let Some(body) = msg.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Some(created) = msg.get("created_at").and_then(Value::as_str) else {
                continue;
            };
            let Ok(ts) = parse_unix(created) else {
                continue;
            };
            if ts < since || ts > now {
                continue;
            }
            let is_from_me = msg.get("is_from_me").and_then(Value::as_bool).unwrap_or(false);
            let who = if is_from_me {
                "me".to_string()
            } else {
                let name_val = msg
                    .get("sender_name")
                    .filter(|v| !v.is_null() && v.as_str() != Some(""))
                    .or_else(|| {
                        if direct && !contact_name.is_empty() {
                            chat.get("contact_name")
                        } else {
                            None
                        }
                    })
                    .or_else(|| msg.get("sender"));
                sender_label(name_val)
            };
            if body.to_lowercase().contains(&needle)
                || who.to_lowercase().contains(&needle)
                || contact_matches
            {
                matches.push(RawMessage {
                    ts,
                    thread: cid.clone(),
                    sender: who,
                    body: body.to_string(),
                });
            }
        }
    }
    matches.sort_by(|a, b| b.ts.cmp(&a.ts));
    matches.truncate(cap);
    matches.sort_by_key(|r| r.ts);
    Ok(matches)
}

/// Fetch up to `limit` recent messages in one iMessage chat strictly before `before_ts`.
pub fn recent_imessage_thread_messages(
    chat_id: &str,
    before_ts: i64,
    limit: usize,
) -> Result<Vec<RawMessage>, String> {
    let cid = chat_id.trim();
    if cid.is_empty() || !cid.chars().all(|c| c.is_ascii_digit()) {
        return Ok(Vec::new());
    }
    let lim = limit.clamp(1, 50).to_string();
    let end_iso = iso_utc(before_ts);
    let fallback_contact = imsg_call("chats", &["--limit", "200"], Some("addressbook"))
        .ok()
        .and_then(|chats| {
            chats.into_iter().find(|c| {
                c.get("id").and_then(Value::as_i64).map(|i| i.to_string()).as_deref() == Some(cid)
                    && c.get("is_group").and_then(Value::as_bool) == Some(false)
            })
        })
        .and_then(|c| c.get("contact_name").and_then(Value::as_str).map(str::to_string))
        .filter(|s| !s.is_empty());
    let history = imsg_call(
        "history",
        &["--chat-id", cid, "--end", &end_iso, "--limit", &lim],
        Some("addressbook"),
    )?;
    let mut rows = Vec::new();
    for msg in history {
        if msg.get("is_unsent").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(body) = msg.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(created) = msg.get("created_at").and_then(Value::as_str) else {
            continue;
        };
        let Ok(ts) = parse_unix(created) else {
            continue;
        };
        if ts >= before_ts {
            continue;
        }
        let is_from_me = msg.get("is_from_me").and_then(Value::as_bool).unwrap_or(false);
        let who = if is_from_me {
            "me".to_string()
        } else {
            let name_val = msg
                .get("sender_name")
                .filter(|v| !v.is_null() && v.as_str() != Some(""));
            if let Some(v) = name_val {
                sender_label(Some(v))
            } else if let Some(ref c) = fallback_contact {
                c.clone()
            } else {
                sender_label(msg.get("sender"))
            }
        };
        rows.push(RawMessage {
            ts,
            thread: cid.to_string(),
            sender: who,
            body: body.to_string(),
        });
    }
    rows.sort_by_key(|r| r.ts);
    Ok(rows)
}

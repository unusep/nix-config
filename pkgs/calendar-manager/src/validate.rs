use crate::presentation::Proposal;
use crate::time_util::stamp;
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

pub type Row = [String; 3]; // [formatted_time, sender, body]
pub type CalEvent = (String, i64, i64, bool, Option<String>); // (summary, start, end, blocked, id)

fn de_flexible_bool<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match v {
        Some(serde_json::Value::Bool(b)) => b,
        Some(serde_json::Value::String(s)) => matches!(s.trim().to_lowercase().as_str(), "true" | "1" | "yes"),
        Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    })
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Candidate {
    pub action: String,
    pub title: String,
    #[serde(default)]
    pub start: String,
    #[serde(default)]
    pub end: String,
    #[serde(default)]
    pub previous: String,
    #[serde(default)]
    pub event_id: String,
    #[serde(default, deserialize_with = "de_flexible_bool")]
    pub tentative: bool,
    pub evidence: String,
    #[serde(default)]
    pub reason: String,
}

pub fn strip_tentative_prefix(title: &str) -> String {
    static TENTATIVE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^\s*\[tentative\]\s*[-:]?\s*").unwrap());
    TENTATIVE_RE.replace(title.trim(), "").trim().to_string()
}

pub fn tag_tentative(title: &str, tentative: bool) -> String {
    let base = strip_tentative_prefix(title);
    if tentative {
        format!("[Tentative] {base}")
    } else {
        base
    }
}

fn clean_control(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn normalize_title(title: &str) -> String {
    strip_tentative_prefix(title)
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn identity(p: &Proposal) -> String {
    let norm_title = normalize_title(&p.title);
    let payload = match p.effective_action() {
        "delete" => serde_json::json!(["delete", norm_title, p.old, p.event_id]).to_string(),
        "move" => serde_json::json!(["move", norm_title, p.start, p.old, p.tentative]).to_string(),
        _ if p.tentative => serde_json::json!([norm_title, p.start, p.old, true]).to_string(),
        _ => serde_json::json!([norm_title, p.start, p.old]).to_string(),
    };
    let digest = Sha256::digest(payload.as_bytes());
    hex::encode(digest)[..32].to_string()
}

fn find_evidence_excerpt(body: &str, evidence: &str) -> Option<String> {
    let ev_trim = evidence.trim();
    if ev_trim.chars().count() < 3 {
        return None;
    }
    let body_chars: Vec<char> = body.chars().collect();
    let pos_chars = if let Some(byte_pos) = body.find(ev_trim) {
        body[..byte_pos].chars().count()
    } else {
        let lower_body = body.to_lowercase();
        let lower_ev = ev_trim.to_lowercase();
        let byte_pos = lower_body.find(&lower_ev)?;
        // Guard against case-folding length mismatches by validating char boundary.
        if !lower_body.is_char_boundary(byte_pos) {
            return None;
        }
        lower_body[..byte_pos].chars().count().min(body_chars.len())
    };
    let ev_chars = ev_trim.chars().count();
    let left_pad = 65usize.min(140usize.saturating_sub(ev_chars));
    let mut left_char = pos_chars.saturating_sub(left_pad);
    if let Some(nl_offset) = body_chars[..pos_chars]
        .iter()
        .rposition(|&c| c == '\n')
        .map(|i| i + 1)
    {
        if nl_offset > left_char {
            left_char = nl_offset;
        }
    }
    let mut right_char = (left_char + 140).min(body_chars.len());
    if let Some(rel_nl) = body_chars[pos_chars..].iter().position(|&c| c == '\n') {
        right_char = right_char.min(pos_chars + rel_nl);
    }
    Some(
        body_chars[left_char..right_char]
            .iter()
            .collect::<String>()
            .trim()
            .to_string(),
    )
}

fn find_existing_event<'a>(
    events: &'a [CalEvent],
    event_id: &str,
    title: &str,
    previous: &str,
    now: i64,
    allow_title_only: bool,
) -> Option<&'a CalEvent> {
    let eid = event_id.trim();
    let base_title = normalize_title(title);
    let matches: Vec<&CalEvent> = if !eid.is_empty() {
        events
            .iter()
            .filter(|e| e.4.as_deref() == Some(eid))
            .collect()
    } else if !previous.trim().is_empty() {
        let old = stamp(previous.trim()).ok()?;
        events
            .iter()
            .filter(|e| normalize_title(&e.0) == base_title && e.1 == old)
            .collect()
    } else if allow_title_only {
        events
            .iter()
            .filter(|e| normalize_title(&e.0) == base_title && e.2 > now - 86_400)
            .collect()
    } else {
        return None;
    };
    if matches.len() != 1 {
        return None;
    }
    let ev = matches[0];
    // Blocked events (recurring, all-day, omitted or OTHER attendees) cannot be moved/deleted automatically.
    // Allow same-day events that started within the past 24h (e.g. moving/cancelling a missed afternoon meeting).
    if ev.3 || ev.2 <= now - 86_400 {
        return None;
    }
    Some(ev)
}

fn is_all_day_event(start: i64, end: i64) -> bool {
    if end - start < 23 * 3600 {
        return false;
    }
    let s_day = crate::time_util::ny_date(start);
    let e_day = crate::time_util::ny_date(end);
    let (s0, _) = crate::time_util::day_bounds_ny(s_day);
    let (e0, _) = crate::time_util::day_bounds_ny(e_day);
    start == s0 && end == e0 && e_day > s_day
}

pub fn validate(
    x: &Candidate,
    rows: &[Row],
    events: &[CalEvent],
    now: i64,
) -> Option<Proposal> {
    static BAD_TITLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)[@<>/\\]|www\.|https?:").unwrap());
    static RECEIVED_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[^ ]+ \d{4}-\d{2}-\d{2} \d{2}:\d{2}$").unwrap());

    let action = x.action.trim().to_lowercase();
    if !matches!(action.as_str(), "create" | "move" | "delete") {
        return None;
    }

    let ev_text = x.evidence.trim();
    if ev_text.chars().count() < 3 {
        return None;
    }

    // Match evidence verbatim (exact case preferred, case-insensitive fallback) across any row
    // the agent actually saw (thread batch + retrieved history/search results).
    // If the model joined two message quotes with " / ", match any real segment (>= 6 chars) so
    // the card excerpt always shows an actual verbatim quote from a real message.
    let mut ev_candidates: Vec<&str> = vec![ev_text];
    if ev_text.contains(" / ") {
        for seg in ev_text.split(" / ").map(str::trim) {
            if seg.chars().count() >= 6 {
                ev_candidates.push(seg);
            }
        }
    }
    let (matched, excerpt) = ev_candidates
        .into_iter()
        .find_map(|cand| {
            let cand_lower = cand.to_lowercase();
            let row = rows
                .iter()
                .rev()
                .find(|m| m[2].contains(cand))
                .or_else(|| rows.iter().rev().find(|m| m[2].to_lowercase().contains(&cand_lower)))?;
            let ex = find_evidence_excerpt(&row[2], cand)?;
            Some((row, ex))
        })?;

    let received = if RECEIVED_RE.is_match(&matched[0]) {
        Some(matched[0][matched[0].len() - 16..].to_string())
    } else {
        None
    };

    let reason = {
        let r = clean_control(x.reason.trim());
        let clipped: String = r.chars().take(160).collect();
        if clipped.is_empty() {
            None
        } else {
            Some(clipped)
        }
    };

    if action == "delete" {
        let ev = find_existing_event(events, &x.event_id, &x.title, &x.previous, now, true)?;
        let mut bytes = [0u8; 16];
        rand::fill(&mut bytes);
        return Some(Proposal {
            id: hex::encode(bytes),
            source: String::new(),
            action: "delete".to_string(),
            title: ev.0.clone(),
            start: ev.1,
            end: ev.2,
            old: ev.1,
            old_end: ev.2,
            event_id: ev.4.clone(),
            tentative: false,
            conflict: false,
            reason,
            received,
            sender: Some(clean_control(&matched[1])),
            excerpt: Some(clean_control(&excerpt)),
            expires: None,
        });
    }

    let a = stamp(x.start.trim()).ok()?;
    let b = stamp(x.end.trim()).ok()?;
    if !(now < a && a < b && b <= now + 90 * 86_400) || b - a > 12 * 3600 {
        return None;
    }

    let out_title: String;
    let mut old = 0i64;
    let mut old_end = 0i64;
    let mut event_id = None;

    if action == "move" {
        let ev = find_existing_event(events, &x.event_id, &x.title, &x.previous, now, false)?;
        out_title = tag_tentative(&ev.0, x.tentative);
        old = ev.1;
        old_end = ev.2;
        event_id = ev.4.clone();
        // Skip true no-op moves (same time AND same tentative tag/title).
        if old == a && old_end == b && ev.0 == out_title {
            return None;
        }
    } else {
        if !x.previous.trim().is_empty() {
            return None;
        }
        let raw_title = x.title.trim();
        let base_title = strip_tentative_prefix(raw_title);
        let len = base_title.chars().count();
        if !(2..=72).contains(&len)
            || base_title.chars().any(char::is_control)
            || BAD_TITLE.is_match(&base_title)
        {
            return None;
        }
        out_title = tag_tentative(&base_title, x.tentative);
        // Prevent duplicates regardless of `[Tentative]` prefix at the same start time.
        let norm_new = normalize_title(&out_title);
        if events
            .iter()
            .any(|e| normalize_title(&e.0) == norm_new && e.1 == a)
        {
            return None;
        }
    }

    let conflict = events.iter().any(|e| {
        if is_all_day_event(e.1, e.2) {
            return false;
        }
        let is_self = action == "move"
            && ((event_id.is_some() && e.4 == event_id)
                || (e.1 == old && normalize_title(&e.0) == normalize_title(&out_title)));
        e.1 < b && e.2 > a && !is_self
    });

    let mut bytes = [0u8; 16];
    rand::fill(&mut bytes);

    Some(Proposal {
        id: hex::encode(bytes),
        source: String::new(),
        action,
        title: out_title,
        start: a,
        end: b,
        old,
        old_end,
        event_id,
        tentative: x.tentative,
        conflict,
        reason,
        received,
        sender: Some(clean_control(&matched[1])),
        excerpt: Some(clean_control(&excerpt)),
        expires: None,
    })
}

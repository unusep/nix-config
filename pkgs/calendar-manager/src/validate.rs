use crate::presentation::Proposal;
use crate::time_util::stamp;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

pub type Row = [String; 3]; // [formatted_time, sender, body]
pub type CalEvent = (String, i64, i64, bool, Option<String>); // (summary, start, end, blocked, id)

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Candidate {
    pub action: String,
    pub title: String,
    pub start: String,
    pub end: String,
    #[serde(default)]
    pub previous: String,
    pub evidence: String,
}

fn clean_control(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

pub fn identity(p: &Proposal) -> String {
    let norm_title = p
        .title
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let payload = serde_json::json!([norm_title, p.start, p.old]).to_string();
    let digest = Sha256::digest(payload.as_bytes());
    hex::encode(digest)[..32].to_string()
}

pub fn validate(
    x: &Candidate,
    rows: &[Row],
    events: &[CalEvent],
    now: i64,
) -> Option<Proposal> {
    let title = x.title.trim();
    let title_len = title.chars().count();
    static BAD_TITLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)[@<>/\\]|www\.|https?:").unwrap());
    static HAS_TIME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\d|noon|midnight").unwrap());
    static RECEIVED_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[^ ]+ \d{4}-\d{2}-\d{2} \d{2}:\d{2}$").unwrap());

    if !(2..=72).contains(&title_len)
        || title.chars().any(char::is_control)
        || BAD_TITLE.is_match(title)
    {
        return None;
    }
    if !HAS_TIME.is_match(&x.evidence) {
        return None;
    }
    let title_lower = title.to_lowercase();
    let matched = rows.iter().rev().find(|m| {
        m[2].to_lowercase().contains(&title_lower) && m[2].contains(&x.evidence)
    })?;

    let received = if RECEIVED_RE.is_match(&matched[0]) {
        Some(matched[0][matched[0].len() - 16..].to_string())
    } else {
        None
    };

    let a = stamp(&x.start).ok()?;
    let b = stamp(&x.end).ok()?;
    if !(now < a && a < b && b <= now + 90 * 86_400) || b - a > 12 * 3600 {
        return None;
    }

    // Build contiguous excerpt (<= 140 chars) around verified scheduling evidence.
    let body = &matched[2];
    let pos = body.find(&x.evidence)?;
    let ev_chars = x.evidence.chars().count();
    let pos_chars = body[..pos].chars().count();
    let left_pad = 65usize.min(140usize.saturating_sub(ev_chars));
    let mut left_char = pos_chars.saturating_sub(left_pad);
    let body_chars: Vec<char> = body.chars().collect();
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
    let excerpt: String = body_chars[left_char..right_char]
        .iter()
        .collect::<String>()
        .trim()
        .to_string();

    let mut out_title = title.to_string();
    let mut old = 0i64;
    let mut old_end = 0i64;
    let mut event_id = None;

    if x.action == "move" {
        old = stamp(&x.previous).ok()?;
        let matches: Vec<&CalEvent> = events
            .iter()
            .filter(|e| e.0.to_lowercase() == title_lower && e.1 == old)
            .collect();
        if matches.len() != 1 || matches[0].3 || old <= now {
            return None;
        }
        out_title = matches[0].0.clone();
        old_end = matches[0].2;
        event_id = matches[0].4.clone();
    } else if x.action != "create" || !x.previous.is_empty() {
        return None;
    }

    if events
        .iter()
        .any(|e| e.0.to_lowercase() == out_title.to_lowercase() && e.1 == a)
    {
        return None;
    }

    let conflict = events
        .iter()
        .any(|e| e.1 < b && e.2 > a && !(e.1 == old && e.0 == out_title));

    let mut bytes = [0u8; 16];
    rand::fill(&mut bytes);

    Some(Proposal {
        id: hex::encode(bytes),
        source: String::new(),
        title: out_title,
        start: a,
        end: b,
        old,
        old_end,
        event_id,
        conflict,
        received,
        sender: Some(clean_control(&matched[1])),
        excerpt: Some(clean_control(&excerpt)),
        expires: None,
    })
}

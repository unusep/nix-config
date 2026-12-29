use chrono::{DateTime, NaiveDateTime, Timelike, Utc};
use chrono_tz::America::New_York;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub action: String,
    pub title: String,
    pub start: i64,
    pub end: i64,
    #[serde(default)]
    pub old: i64,
    #[serde(default, rename = "oldEnd")]
    pub old_end: i64,
    #[serde(default)]
    pub event_id: Option<String>,
    #[serde(default)]
    pub tentative: bool,
    #[serde(default)]
    pub conflict: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub received: Option<String>,
    #[serde(default)]
    pub sender: Option<String>,
    #[serde(default)]
    pub excerpt: Option<String>,
    #[serde(default)]
    pub expires: Option<i64>,
}

impl Proposal {
    pub fn effective_action(&self) -> &str {
        match self.action.as_str() {
            "create" | "move" | "delete" => &self.action,
            _ if self.old != 0 => "move",
            _ => "create",
        }
    }

    pub fn expiry_anchor(&self) -> i64 {
        if self.effective_action() == "delete" {
            self.old_end.max(self.end) + 86_400
        } else {
            self.start
        }
    }
}

fn local(ts: i64) -> DateTime<chrono_tz::Tz> {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .expect("valid unix timestamp")
        .with_timezone(&New_York)
}

fn fmt_12h(dt: &DateTime<chrono_tz::Tz>, include_ampm: bool) -> String {
    let h = dt.hour();
    let h12 = match h % 12 {
        0 => 12,
        v => v,
    };
    let m = dt.minute();
    if include_ampm {
        let ap = if h < 12 { "AM" } else { "PM" };
        format!("{h12}:{m:02} {ap}")
    } else {
        format!("{h12}:{m:02}")
    }
}

pub fn span(start: i64, end: i64) -> String {
    let a = local(start);
    let b = local(end);
    let a_date = a.format("%a, %b %-d, %Y").to_string();
    let b_date = b.format("%a, %b %-d, %Y").to_string();
    if a.date_naive() != b.date_naive() || a.offset() != b.offset() {
        format!(
            "{a_date} · {} {}\nto {b_date} · {} {}",
            fmt_12h(&a, true),
            a.format("%Z"),
            fmt_12h(&b, true),
            b.format("%Z")
        )
    } else {
        let same_half = (a.hour() / 12) == (b.hour() / 12);
        let left = fmt_12h(&a, !same_half);
        let right = fmt_12h(&b, true);
        format!("{a_date}\n{left}–{right} {}", b.format("%Z"))
    }
}

pub fn origin(p: &Proposal) -> String {
    let mut src = p.source.clone();
    match p.sender.as_deref() {
        Some(who) if !who.is_empty() && who != "other" => {
            let label = if who == "me" { "You" } else { who };
            src.push_str(" · ");
            src.push_str(label);
        }
        _ if p.source != "Synthetic test" => {
            src.push_str(" · Sender unavailable");
        }
        _ => {}
    }
    if let Some(rec) = p.received.as_deref()
        && let Ok(ndt) = NaiveDateTime::parse_from_str(rec, "%Y-%m-%d %H:%M")
    {
        let h = ndt.hour();
        let h12 = match h % 12 {
            0 => 12,
            v => v,
        };
        let ap = if h < 12 { "AM" } else { "PM" };
        src.push_str(&format!(
            " · {} {h12}:{:02} {ap} ET",
            ndt.format("%b %-d,"),
            ndt.minute()
        ));
    }
    if let Some(ex) = p.excerpt.as_deref()
        && !ex.is_empty()
    {
        format!("{src}\n“{ex}”")
    } else {
        format!("{src}\nNo excerpt available for this earlier proposal.")
    }
}

pub fn heading(p: &Proposal) -> &'static str {
    match (p.effective_action(), p.tentative) {
        ("delete", _) => "Remove this event from your calendar?",
        ("move", true) => "Move this event (tentative)?",
        ("move", false) => "Move this event?",
        (_, true) => "Add tentative event to your calendar?",
        (_, false) => "Add to your calendar?",
    }
}

pub fn details(p: &Proposal, target: &str) -> String {
    let action = p.effective_action();
    let (s, e) = if action == "delete" && p.old != 0 {
        (p.old, p.old_end)
    } else {
        (p.start, p.end)
    };
    let mins = (e - s) / 60;
    let h = mins / 60;
    let m = mins % 60;
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{h} hr"));
    }
    if m > 0 {
        parts.push(format!("{m} min"));
    }
    let duration = parts.join(" ");
    let mut when = format!("{} · {duration}", span(s, e));
    let meta = match (action, p.tentative) {
        ("delete", _) => "No other guests · Removes this event",
        ("move", true) => {
            when = format!("From  {}\nTo    {when}", span(p.old, p.old_end));
            "Tentative · No other guests · Updates time and tag"
        }
        ("move", false) => {
            when = format!("From  {}\nTo    {when}", span(p.old, p.old_end));
            "No other guests · Only the time changes"
        }
        (_, true) => "Tentative · No guests · No location or Meet link",
        (_, false) => "No guests · No location or Meet link",
    };
    format!("{when}\n{target}\n{meta}")
}

pub fn card(p: &Proposal, target: &str) -> String {
    let kind = match (p.effective_action(), p.tentative) {
        ("delete", _) => "Remove",
        ("move", true) => "Move (Tentative)",
        ("move", false) => "Move",
        (_, true) => "Add (Tentative)",
        (_, false) => "Add",
    };
    let conflict = if p.conflict && p.effective_action() != "delete" {
        "\nSchedule conflict"
    } else {
        ""
    };
    let reason = p
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|r| format!("\n{r}"))
        .unwrap_or_default();
    format!(
        "{kind} · {}\n{}\n\n{}{reason}{conflict}",
        p.title,
        details(p, target),
        origin(p)
    )
}

pub fn notice(items: &[Proposal]) -> String {
    if items.len() != 1 {
        return format!("Calendar review · {} suggestions from your messages", items.len());
    }
    let p = &items[0];
    let kind = match (p.effective_action(), p.tentative) {
        ("delete", _) => "Remove event",
        ("move", true) => "Tentative move",
        ("move", false) => "Time change",
        (_, true) => "Tentative event",
        (_, false) => "New event",
    };
    let ts = if p.effective_action() == "delete" && p.old != 0 {
        p.old
    } else {
        p.start
    };
    let dt = local(ts);
    format!(
        "Calendar review · {} · {kind} · {} {} {}",
        p.source,
        dt.format("%b %-d,"),
        fmt_12h(&dt, true),
        dt.format("%Z")
    )
}

pub fn receipt(p: &Proposal, target: &str, status: &str) -> String {
    let title = format!("“{}”", p.title);
    let lead = if status == "Created" {
        format!("I added {title} to your calendar.")
    } else if status == "Moved" {
        format!("I rescheduled {title}.")
    } else if status == "Deleted" {
        format!("I removed {title} from your calendar.")
    } else if status == "Not approved" {
        format!("I left your calendar unchanged. {title} wasn’t approved.")
    } else if status.starts_with("Unconfirmed") {
        format!("I couldn’t verify the change to {title}. Please check Google Calendar before trying again.")
    } else {
        format!("I didn’t change {title}. {status}")
    };
    format!("{lead}\n\n{}\n\nWhat prompted this\n{}", details(p, target), origin(p))
}

pub fn markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '<' | '>' | '[' | ']' | '#' | '|' | '~') {
            out.push('\\');
        }
        if c == '\n' {
            out.push_str("  \n");
        } else {
            out.push(c);
        }
    }
    out
}

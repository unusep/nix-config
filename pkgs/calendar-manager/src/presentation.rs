use chrono::{DateTime, NaiveDateTime, Timelike, Utc};
use chrono_tz::America::New_York;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub source: String,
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
    pub conflict: bool,
    #[serde(default)]
    pub received: Option<String>,
    #[serde(default)]
    pub sender: Option<String>,
    #[serde(default)]
    pub excerpt: Option<String>,
    #[serde(default)]
    pub expires: Option<i64>,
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
    if p.old != 0 {
        "Move this event?"
    } else {
        "Add to your calendar?"
    }
}

pub fn details(p: &Proposal, target: &str) -> String {
    let mins = (p.end - p.start) / 60;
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
    let mut when = format!("{} · {duration}", span(p.start, p.end));
    let meta = if p.old != 0 {
        when = format!("From  {}\nTo    {when}", span(p.old, p.old_end));
        "No guests · Only the time changes"
    } else {
        "No guests · No location or Meet link"
    };
    format!("{when}\n{target}\n{meta}")
}

pub fn card(p: &Proposal, target: &str) -> String {
    let kind = if p.old != 0 { "Move" } else { "Add" };
    let conflict = if p.conflict {
        "\nSchedule conflict"
    } else {
        ""
    };
    format!(
        "{kind} · {}\n{}\n\n{}{conflict}",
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
    let kind = if p.old != 0 { "Time change" } else { "New event" };
    let dt = local(p.start);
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

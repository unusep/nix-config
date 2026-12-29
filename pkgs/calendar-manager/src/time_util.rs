use chrono::{DateTime, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::America::New_York;
use regex::Regex;
use std::sync::LazyLock;

pub fn iso_utc(ts: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .expect("valid unix timestamp")
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

pub fn iso_ny(ts: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .expect("valid unix timestamp")
        .with_timezone(&New_York)
        .format("%Y-%m-%dT%H:%M:%S%:z")
        .to_string()
}

pub fn format_row_time(ts: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .expect("valid unix timestamp")
        .with_timezone(&New_York)
        .format("%a %Y-%m-%d %H:%M")
        .to_string()
}

pub fn parse_unix(s: &str) -> Result<i64, String> {
    let trimmed = s.trim();
    if trimmed.len() == 10 {
        let d = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
            .map_err(|e| format!("bad date '{trimmed}': {e}"))?;
        let dt = d.and_time(NaiveTime::MIN);
        return match New_York.from_local_datetime(&dt) {
            LocalResult::Single(z) => Ok(z.timestamp()),
            LocalResult::Ambiguous(a, _) => Ok(a.timestamp()),
            LocalResult::None => Err(format!("nonexistent local date '{trimmed}'")),
        };
    }
    // Truncate Apple nanosecond fractions to 6 digits (or keep RFC3339 compatible).
    static FRAC_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\.(\d+)(Z|[+-]\d\d:\d\d)$").unwrap());
    let norm = FRAC_RE.replace(trimmed, |caps: &regex::Captures| {
        let mut digits = caps[1].to_string();
        if digits.len() > 6 {
            digits.truncate(6);
        }
        format!(".{digits}{}", &caps[2])
    });
    if let Ok(dt) = DateTime::parse_from_rfc3339(&norm) {
        return Ok(dt.timestamp());
    }
    // Try RFC2822 (Gmail date header fallback).
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        return Ok(dt.timestamp());
    }
    Err(format!("invalid timestamp '{trimmed}'"))
}

/// Parses local America/New_York `YYYY-MM-DDTHH:MM`, `YYYY-MM-DDTHH:MM:00`,
/// or RFC3339 timestamps with explicit offset/`Z` and zero seconds (e.g. `2026-12-30T15:00:00-05:00`).
/// Rejects nonexistent or ambiguous DST times and non-zero seconds.
pub fn stamp(s: &str) -> Result<i64, String> {
    static SEC00_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:00$").unwrap());
    static MIN_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$").unwrap());
    static RFC3339_SEC00_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:00(?:Z|[+-]\d{2}:\d{2})$").unwrap());
    if RFC3339_SEC00_RE.is_match(s) {
        let dt = DateTime::parse_from_rfc3339(s)
            .map_err(|e| format!("invalid RFC3339 time '{s}': {e}"))?;
        return Ok(dt.timestamp());
    }
    let clean = if SEC00_RE.is_match(s) {
        &s[..s.len() - 3]
    } else if MIN_RE.is_match(s) {
        s
    } else {
        return Err(format!("invalid local time format '{s}'"));
    };
    let naive = NaiveDateTime::parse_from_str(clean, "%Y-%m-%dT%H:%M")
        .map_err(|e| format!("invalid local time '{s}': {e}"))?;
    match New_York.from_local_datetime(&naive) {
        LocalResult::Single(z) => Ok(z.timestamp()),
        LocalResult::Ambiguous(_, _) => Err(format!("ambiguous DST time '{s}'")),
        LocalResult::None => Err(format!("nonexistent DST time '{s}'")),
    }
}

pub fn ny_date(ts: i64) -> NaiveDate {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .expect("valid unix timestamp")
        .with_timezone(&New_York)
        .date_naive()
}

pub fn day_bounds_ny(day: NaiveDate) -> (i64, i64) {
    let start_naive = day.and_time(NaiveTime::MIN);
    let end_naive = day.succ_opt().expect("next day").and_time(NaiveTime::MIN);
    let start = match New_York.from_local_datetime(&start_naive) {
        LocalResult::Single(z) => z.timestamp(),
        LocalResult::Ambiguous(a, _) => a.timestamp(),
        LocalResult::None => New_York
            .from_local_datetime(&(start_naive + chrono::Duration::hours(1)))
            .earliest()
            .expect("valid after spring forward")
            .timestamp(),
    };
    let end = match New_York.from_local_datetime(&end_naive) {
        LocalResult::Single(z) => z.timestamp(),
        LocalResult::Ambiguous(a, _) => a.timestamp(),
        LocalResult::None => New_York
            .from_local_datetime(&(end_naive + chrono::Duration::hours(1)))
            .earliest()
            .expect("valid after spring forward")
            .timestamp(),
    };
    (start, end)
}

pub fn yesterday_8am_ny(now: i64) -> i64 {
    let today = ny_date(now);
    let yesterday = today.pred_opt().expect("prev day");
    let naive = yesterday.and_time(NaiveTime::from_hms_opt(8, 0, 0).unwrap());
    match New_York.from_local_datetime(&naive) {
        LocalResult::Single(z) => z.timestamp(),
        LocalResult::Ambiguous(a, _) => a.timestamp(),
        LocalResult::None => naive.and_utc().timestamp() + 5 * 3600,
    }
}

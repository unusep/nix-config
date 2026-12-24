use calendar_manager::beeper::check_read_only_scope;
use calendar_manager::live::{due_sources, next_flush};
use calendar_manager::presentation::{card, heading, markdown, notice, origin, receipt, span, Proposal};
use calendar_manager::review_agent::{review_with, ToolCall};
use calendar_manager::scan::{collect_with, scan_live_or_daily, triage_with, ALL_SOURCES};
use calendar_manager::sources::{RawMessage, TARGET};
use calendar_manager::state::{active_proposals, publish, read_state, read_stamp, stampfile};
use calendar_manager::time_util::{iso_ny, stamp};
use calendar_manager::validate::{identity, validate, Candidate, Row};
use serde_json::json;
use std::collections::{BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cm-test-{tag}-{}", rand::random::<u32>()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample_row(text: &str) -> Row {
    ["Thu 2026-12-24 07:45".to_string(), "private sender".to_string(), text.to_string()]
}

fn sample_cand() -> Candidate {
    Candidate {
        action: "create".to_string(),
        title: "Piano lesson".to_string(),
        start: "2026-12-25T16:00".to_string(),
        end: "2026-12-25T17:00".to_string(),
        previous: String::new(),
        evidence: "tomorrow at 4pm".to_string(),
    }
}

#[test]
fn duplicates_and_conflicts() {
    let now = stamp("2026-12-24T08:00").unwrap();
    let rows = vec![sample_row("Piano lesson tomorrow at 4pm confirmed")];
    let c = sample_cand();
    let p = validate(&c, &rows, &[], now).unwrap();
    assert!(!p.conflict);
    assert!(validate(&c, &rows, &[(p.title.clone(), p.start, p.end, false, None)], now).is_none());
    assert!(validate(&c, &rows, &[("Dinner".to_string(), p.start, p.end, false, None)], now).unwrap().conflict);
}

#[test]
fn rejects_fabrication_and_bad_titles() {
    let now = stamp("2026-12-24T08:00").unwrap();
    let rows = vec![sample_row("Piano lesson tomorrow at 4pm confirmed")];
    let mut c = sample_cand();
    c.title = "Not in message".to_string();
    assert!(validate(&c, &rows, &[], now).is_none());
    c.title = "https://evil.test".to_string();
    assert!(validate(&c, &rows, &[], now).is_none());
}

#[test]
fn move_requires_unique_unblocked_future_event() {
    let now = stamp("2026-12-24T08:00").unwrap();
    let rows = vec![sample_row("Piano lesson tomorrow at 4pm confirmed")];
    let mut c = sample_cand();
    c.action = "move".to_string();
    c.previous = "2026-12-25T15:00".to_string();
    assert!(validate(&c, &rows, &[], now).is_none());
    let prev_ts = stamp(&c.previous).unwrap();
    let new_ts = stamp(&c.start).unwrap();
    assert!(validate(&c, &rows, &[("Piano lesson".to_string(), prev_ts, new_ts, true, None)], now).is_none());
    let p = validate(&c, &rows, &[("Piano lesson".to_string(), prev_ts, new_ts, false, Some("evt1".to_string()))], now).unwrap();
    assert_eq!(p.old, prev_ts);
    assert_eq!(p.event_id.as_deref(), Some("evt1"));
}

#[test]
fn rejects_dst_and_nonzero_seconds() {
    assert!(stamp("2027-03-14T02:30").is_err());
    assert!(stamp("2027-11-07T01:30").is_err());
    assert!(stamp("2026-12-26T16:00:45").is_err());
    assert_eq!(stamp("2026-12-26T16:00:00").unwrap(), stamp("2026-12-26T16:00").unwrap());
}

#[test]
fn excerpt_capped_at_140_chars() {
    let now = stamp("2026-12-24T07:00").unwrap();
    let body = format!("{} Piano lesson tomorrow at 4pm {}", "a".repeat(300), "b".repeat(300));
    let rows = vec![sample_row(&body)];
    let p = validate(&sample_cand(), &rows, &[], now).unwrap();
    let ex = p.excerpt.unwrap();
    assert!(ex.chars().count() <= 140);
    assert!(body.contains(&ex));
    assert!(ex.contains("tomorrow at 4pm"));
}

#[test]
fn card_notice_receipt_and_overnight_formatting() {
    let now = stamp("2026-12-24T07:00").unwrap();
    let rows = vec![sample_row("Piano lesson tomorrow at 4pm confirmed.\nPrivate extra text.")];
    let mut p = validate(&sample_cand(), &rows, &[], now).unwrap();
    p.source = "iMessage".to_string();

    let c = card(&p, TARGET);
    for needle in ["Add · Piano lesson", "Fri, Dec 25, 2026", "4:00–5:00 PM EST · 1 hr", TARGET, "iMessage", "7:45 AM", "private sender", "tomorrow at 4pm", "No guests"] {
        assert!(c.contains(needle), "missing {needle:?} in {c}");
    }
    assert!(!c.contains("Private extra"));
    assert!(!c.contains(&p.id));
    assert!(notice(&[p.clone()]).contains("4:00 PM"));
    assert_eq!(heading(&p), "Add to your calendar?");
    assert_eq!(iso_ny(p.start), "2026-12-25T16:00:00-05:00");

    let mut moved = p.clone();
    moved.old = p.start - 7200;
    moved.old_end = p.end - 7200;
    let mc = card(&moved, TARGET);
    assert!(mc.contains("Move · Piano lesson") && mc.contains("From") && mc.contains("2:00–3:00"));

    let ov = span(stamp("2026-12-25T23:30").unwrap(), stamp("2026-12-26T00:30").unwrap());
    assert!(ov.contains("Dec 25") && ov.contains("Dec 26") && ov.contains("11:30 PM") && ov.contains("12:30 AM"));

    assert!(origin(&p).contains("tomorrow at 4pm"));
    assert!(receipt(&p, TARGET, "Created").contains("I added"));
    assert!(receipt(&p, TARGET, "Moved").contains("I rescheduled"));
    assert!(receipt(&p, TARGET, "Not approved").contains("unchanged"));
    assert!(receipt(&p, TARGET, "Unconfirmed").contains("couldn’t verify"));
    assert!(receipt(&p, TARGET, "Unavailable").contains("didn’t change"));
    assert!(markdown("a_b*c\nd").contains("\\_"));
}

#[test]
fn beeper_rejects_write_scope() {
    assert!(check_read_only_scope(&json!({"active": true, "scope": "read"})).is_ok());
    assert!(check_read_only_scope(&json!({"active": true, "scope": ["read"]})).is_ok());
    assert!(check_read_only_scope(&json!({"active": true, "scope": "read write"})).is_err());
    assert!(check_read_only_scope(&json!({"active": false, "scope": "read"})).is_err());
}

#[test]
fn burst_coalescing_schedule() {
    let dirty = Mutex::new(BTreeSet::new());
    for t in 1..300 {
        dirty.lock().unwrap().insert("iMessage".to_string());
        dirty.lock().unwrap().insert("Beeper".to_string());
        assert_eq!(next_flush(t), 300);
        assert!(due_sources(300, t, &dirty).is_empty());
    }
    let due = due_sources(300, 300, &dirty);
    assert_eq!(due, ["iMessage", "Beeper", "Gmail preview"].into_iter().map(String::from).collect());
    assert!(dirty.lock().unwrap().is_empty());
    assert_eq!(next_flush(300), 600);
    let due600 = due_sources(600, 600, &dirty);
    assert_eq!(due600, ALL_SOURCES.into_iter().map(String::from).collect());
}

#[test]
fn concurrent_publish_dedupes_and_respects_rejected() {
    let dir = tmp_dir("dedup");
    let now = 1_800_000_000;
    let p = Proposal {
        id: String::new(),
        source: "iMessage".to_string(),
        title: "Test Event".to_string(),
        start: now + 80_000,
        end: now + 80_900,
        old: 0,
        old_end: 0,
        event_id: None,
        conflict: false,
        received: None,
        sender: None,
        excerpt: None,
        expires: None,
    };
    let mut handles = Vec::new();
    for i in 0..8 {
        let d = dir.clone();
        let item = p.clone();
        handles.push(std::thread::spawn(move || {
            publish(&d, &[item], Some("verified"), now, &BTreeSet::new(), i % 2 == 1, &[]).unwrap()
        }));
    }
    let added: usize = handles.into_iter().map(|h| h.join().unwrap().len()).sum();
    assert_eq!(added, 1);
    assert_eq!(read_state(&dir).items.len(), 1);

    // Rejected item stays rejected.
    let dir2 = tmp_dir("rej");
    fs::write(dir2.join(format!("decision-{}", identity(&p))), "not-approved").unwrap();
    assert!(publish(&dir2, &[p], Some("verified"), now, &BTreeSet::new(), false, &[]).unwrap().is_empty());
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&dir2);
}

#[test]
fn live_publish_clears_stale_source_warnings() {
    let dir = tmp_dir("warn");
    let now = 1_800_000_000;
    let old_w: BTreeSet<String> = [
        "Gmail preview unavailable".to_string(),
        "Local review incomplete".to_string(),
    ]
    .into_iter()
    .collect();
    publish(&dir, &[], Some(TARGET), now, &old_w, false, &[]).unwrap();
    assert_eq!(read_state(&dir).warnings.len(), 2);

    // Live run where Gmail preview succeeded and review had no errors clears both stale warnings.
    publish(&dir, &[], None, now + 300, &BTreeSet::new(), true, &["Gmail preview".to_string()]).unwrap();
    assert!(read_state(&dir).warnings.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn source_failure_does_not_advance_checkpoint() {
    let dir = tmp_dir("fail-cp");
    let now = 1_800_000_000;
    let mut w = BTreeSet::new();
    let selected = vec!["Gmail preview".to_string(), "iMessage".to_string()];
    let (_, cps, ok) = collect_with(&dir, &selected, true, now, &mut w, |src, _, _, _| {
        if src == "Gmail preview" {
            Err("simulated timeout".to_string())
        } else {
            Ok(Vec::new())
        }
    });
    assert!(w.contains("Gmail preview unavailable"));
    assert!(!cps.contains_key("Gmail preview"));
    assert!(cps.contains_key("iMessage"));
    assert_eq!(ok, vec!["iMessage".to_string()]);
    assert!(read_stamp(&stampfile(&dir, "Gmail preview", true)).unwrap() < now);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn review_loop_enforces_calendar_check_and_blocks_tool_escape() {
    let dir = tmp_dir("agent");
    let now = stamp("2026-12-24T08:00").unwrap();
    let rows = vec![sample_row("Piano lesson tomorrow at 4pm confirmed")];

    // Escaping tool is ignored.
    let mut step = 0;
    let mut w = BTreeSet::new();
    let out = review_with(&dir, &rows, &rows, &[], now, &mut w, Instant::now() + Duration::from_secs(10), 6, |_| {
        step += 1;
        if step == 1 {
            Ok(vec![ToolCall { id: "x".to_string(), name: "send_message".to_string(), arguments: "{}".to_string() }])
        } else {
            Ok(Vec::new())
        }
    }).unwrap();
    assert!(out.is_empty());

    // Valid read_calendar -> propose_change flow works.
    let mut step2 = 0;
    let mut w2 = BTreeSet::new();
    let cand_json = serde_json::to_string(&sample_cand()).unwrap();
    let out2 = review_with(&dir, &rows, &rows, &[], now, &mut w2, Instant::now() + Duration::from_secs(10), 6, |_| {
        step2 += 1;
        match step2 {
            1 => Ok(vec![ToolCall { id: "1".to_string(), name: "read_calendar".to_string(), arguments: r#"{"day":"2026-12-25"}"#.to_string() }]),
            2 => Ok(vec![ToolCall { id: "2".to_string(), name: "propose_change".to_string(), arguments: cand_json.clone() }]),
            _ => Ok(Vec::new()),
        }
    }).unwrap();
    assert_eq!(out2.len(), 1);
    assert!(w2.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn triage_collects_and_active_proposals_filters_decided() {
    let dir = tmp_dir("triage");
    let now = stamp("2026-12-24T08:00").unwrap();
    let mut w = BTreeSet::new();
    let (mut threads, mut cps, ok) = collect_with(&dir, &["iMessage".to_string()], false, now, &mut w, |_, _, _, _| {
        Ok(vec![RawMessage {
            ts: now - 10,
            thread: "22".to_string(),
            sender: "me".to_string(),
            body: "Piano lesson tomorrow at 4pm confirmed".to_string(),
        }])
    });
    let (items, uid) = triage_with(
        &dir,
        &mut threads,
        now,
        &mut w,
        &mut cps,
        None,
        |_| Ok((TARGET.to_string(), Vec::new())),
        |_, batch, _, events, t, _, _| Ok(validate(&sample_cand(), batch, events, t).into_iter().collect()),
    );
    assert_eq!(items.len(), 1);
    let added = publish(&dir, &items, uid.as_deref(), now, &w, false, &ok).unwrap();
    assert_eq!(added.len(), 1);
    assert_eq!(active_proposals(&dir, now).0.len(), 1);
    fs::write(dir.join(format!("decision-{}", added[0])), "not-approved").unwrap();
    assert!(active_proposals(&dir, now).0.is_empty());
    // Ensure daily marker check prevents double-running (no external calls).
    let today_file = dir.join("run-2026-12-24");
    fs::write(&today_file, "").unwrap();
    let (dup, _) = scan_live_or_daily(&dir, None, None, calendar_manager::review_agent::Engine::Glimmer, now).unwrap();
    assert!(dup.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

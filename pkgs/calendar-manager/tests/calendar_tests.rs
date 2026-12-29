use calendar_manager::beeper::check_read_only_scope;
use calendar_manager::live::{due_sources, next_flush};
use calendar_manager::presentation::{card, heading, markdown, notice, origin, receipt, span, Proposal};
use calendar_manager::review_agent::{review_with, review_with_hooks, ReadHooks, ThreadContext, ToolCall};
use calendar_manager::scan::{collect_with, scan_live_or_daily, triage_with, ALL_SOURCES};
use calendar_manager::sources::{has_other_attendees, RawMessage, TARGET};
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
        event_id: String::new(),
        tentative: false,
        evidence: "tomorrow at 4pm".to_string(),
        reason: String::new(),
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
fn rejects_bad_evidence_and_bad_titles() {
    let now = stamp("2026-12-24T08:00").unwrap();
    let rows = vec![sample_row("Piano lesson tomorrow at 4pm confirmed")];
    let mut c = sample_cand();
    c.evidence = "not in any message".to_string();
    assert!(validate(&c, &rows, &[], now).is_none());
    c.evidence = "tomorrow at 4pm".to_string();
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
    assert_eq!(stamp("2026-12-26T16:00:00-05:00").unwrap(), stamp("2026-12-26T16:00").unwrap());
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
    moved.action = "move".to_string();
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
        action: "create".to_string(),
        title: "Test Event".to_string(),
        start: now + 80_000,
        end: now + 80_900,
        old: 0,
        old_end: 0,
        event_id: None,
        tentative: false,
        conflict: false,
        reason: None,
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

#[test]
fn validate_accepts_multi_turn_title_and_time_across_messages() {
    let now = stamp("2026-12-27T17:05").unwrap();
    let rows = vec![
        [
            "Fri 2026-12-25 14:27".to_string(),
            "me".to_string(),
            "Do you wanna get dinner on Tuesday".to_string(),
        ],
        [
            "Sun 2026-12-27 07:41".to_string(),
            "Jonatan Yucra".to_string(),
            "Works for me! Does 7pm work?".to_string(),
        ],
        [
            "Sun 2026-12-27 17:03".to_string(),
            "me".to_string(),
            "Yup".to_string(),
        ],
    ];
    let cand = Candidate {
        action: "create".to_string(),
        title: "dinner".to_string(),
        start: "2026-12-29T19:00".to_string(),
        end: "2026-12-29T20:00".to_string(),
        previous: String::new(),
        event_id: String::new(),
        tentative: false,
        evidence: "Does 7pm work?".to_string(),
        reason: String::new(),
    };
    let p = validate(&cand, &rows, &[], now).expect("multi-turn proposal should validate");
    assert_eq!(p.title, "dinner");
    assert_eq!(p.sender.as_deref(), Some("Jonatan Yucra"));
    assert!(p.excerpt.as_deref().unwrap_or("").contains("7pm"));

    // Invented evidence not present anywhere in the seen messages must still be rejected.
    let bad = Candidate {
        evidence: "skydiving at midnight".to_string(),
        ..cand
    };
    assert!(validate(&bad, &rows, &[], now).is_none());
}

#[test]
fn self_only_attendee_is_not_blocked() {
    assert!(!has_other_attendees(&json!({"attendees": null})));
    assert!(!has_other_attendees(&json!({"attendees": []})));
    assert!(!has_other_attendees(&json!({"attendees": [{"email": "me@x.com", "self": true}]})));
    assert!(has_other_attendees(&json!({"attendees": [{"email": "me@x.com", "self": true}, {"email": "other@x.com"}]})));
}

#[test]
fn tentative_and_delete_proposals_and_chronological_sort() {
    let dir = tmp_dir("tent-del");
    let now = stamp("2026-12-28T14:20").unwrap();
    let mon_s = stamp("2026-12-28T15:00").unwrap();
    let mon_e = stamp("2026-12-28T16:00").unwrap();
    let events = vec![("Leon".to_string(), mon_s, mon_e, false, Some("leon-evt".to_string()))];
    let rows = vec![
        ["Mon 2026-12-28 14:03".to_string(), "Leon Harary".to_string(), "Or Wednesday".to_string()],
        ["Mon 2026-12-28 14:03".to_string(), "me".to_string(), "Wednesday works better. Same time?".to_string()],
        ["Mon 2026-12-28 14:13".to_string(), "Leon Harary".to_string(), "Should be fine. Can we confirm that morning that I’ll be in?".to_string()],
    ];

    // Tentative create with non-digit evidence works.
    let t_cand = Candidate {
        action: "create".to_string(),
        title: "Leon".to_string(),
        start: "2026-12-30T15:00".to_string(),
        end: "2026-12-30T16:00".to_string(),
        previous: String::new(),
        event_id: String::new(),
        tentative: true,
        evidence: "Should be fine. Can we confirm that morning".to_string(),
        reason: "Needs morning confirmation".to_string(),
    };
    let tp = validate(&t_cand, &rows, &events, now).expect("tentative proposal valid");
    assert_eq!(tp.title, "[Tentative] Leon");
    assert!(tp.tentative);
    assert!(card(&tp, TARGET).contains("Add (Tentative) · [Tentative] Leon"));
    assert!(heading(&tp).contains("tentative"));

    // Duplicate check strips [Tentative] prefix.
    assert!(validate(&t_cand, &rows, &[("Leon".to_string(), tp.start, tp.end, false, None)], now).is_none());

    // Delete existing event by event_id works even without title in message body.
    let d_cand = Candidate {
        action: "delete".to_string(),
        title: "Leon".to_string(),
        start: String::new(),
        end: String::new(),
        previous: String::new(),
        event_id: "leon-evt".to_string(),
        tentative: false,
        evidence: "Or Wednesday".to_string(),
        reason: "Postponed from Monday".to_string(),
    };
    let dp = validate(&d_cand, &rows, &events, now).expect("delete proposal valid");
    assert_eq!(dp.effective_action(), "delete");
    assert_eq!(dp.event_id.as_deref(), Some("leon-evt"));
    assert!(card(&dp, TARGET).contains("Remove · Leon"));
    assert!(receipt(&dp, TARGET, "Deleted").contains("I removed"));

    // Tentative move preserves event_id and updates title tag.
    let m_cand = Candidate {
        action: "move".to_string(),
        title: "Leon".to_string(),
        start: "2026-12-30T15:00".to_string(),
        end: "2026-12-30T16:00".to_string(),
        previous: String::new(),
        event_id: "leon-evt".to_string(),
        tentative: true,
        evidence: "Wednesday works better. Same time?".to_string(),
        reason: "Confirm Wednesday morning".to_string(),
    };
    let mp = validate(&m_cand, &rows, &events, now).expect("tentative move valid");
    assert_eq!(mp.title, "[Tentative] Leon");
    assert_eq!(mp.event_id.as_deref(), Some("leon-evt"));
    assert_eq!(mp.old, mon_s);
    assert!(mp.tentative);
    assert!(card(&mp, TARGET).contains("Move (Tentative)"));

    // Slash-joined multi-message evidence matches the real verbatim segment and RFC3339 offset times.
    let joined_cand = Candidate {
        start: "2026-12-30T15:00:00-05:00".to_string(),
        end: "2026-12-30T16:00:00-05:00".to_string(),
        evidence: "Wednesday works better. Same time? / paraphrased second half".to_string(),
        ..m_cand.clone()
    };
    let jp = validate(&joined_cand, &rows, &events, now).expect("joined evidence + RFC3339 valid");
    assert_eq!(jp.excerpt.as_deref(), Some("Wednesday works better. Same time?"));

    // All-day events (e.g. "Soya flea medication") must NOT trigger timed conflicts.
    let allday = (
        "Soya flea medication".to_string(),
        stamp("2026-12-30T00:00").unwrap(),
        stamp("2026-12-31T00:00").unwrap(),
        true,
        Some("soya".to_string()),
    );
    let no_conflict_events = vec![events[0].clone(), allday];
    let nc = validate(&m_cand, &rows, &no_conflict_events, now).expect("valid move");
    assert!(!nc.conflict);

    // Chronological sorting uses true Unix timestamp even across Fri/Mon and same-minute messages.
    fs::write(dir.join("live-iMessage-timestamp"), stamp("2026-12-25T00:00").unwrap().to_string()).unwrap();
    let mut w = BTreeSet::new();
    let (threads, _, _) = collect_with(&dir, &["iMessage".to_string()], true, now, &mut w, |_, _, _, _| {
        Ok(vec![
            RawMessage { ts: mon_s - 3400, thread: "20".to_string(), sender: "me".to_string(), body: "second".to_string() },
            RawMessage { ts: mon_s - 3500, thread: "20".to_string(), sender: "Leon".to_string(), body: "first".to_string() },
            RawMessage { ts: stamp("2026-12-25T10:00").unwrap(), thread: "20".to_string(), sender: "me".to_string(), body: "friday".to_string() },
        ])
    });
    let ordered: Vec<&str> = threads.get(&("iMessage".to_string(), "20".to_string())).unwrap().iter().map(|r| r[2].as_str()).collect();
    assert_eq!(ordered, vec!["friday", "first", "second"]);

    // Broad read_thread_history makes historical evidence eligible for validation.
    struct MockHooks;
    impl ReadHooks for MockHooks {
        fn thread_history(&mut self, _s: &str, _t: &str, _l: usize, _n: i64) -> Result<Vec<RawMessage>, String> {
            Ok(vec![RawMessage {
                ts: stamp("2026-12-23T14:12").unwrap(),
                thread: "20".to_string(),
                sender: "me".to_string(),
                body: "Let’s do Monday at 3".to_string(),
            }])
        }
        fn search_messages(&mut self, _k: &str, _s: &str, _d: i64, _l: usize, _n: i64) -> Result<Vec<RawMessage>, String> {
            Ok(Vec::new())
        }
    }
    let mut step = 0;
    let mut w2 = BTreeSet::new();
    let hist_cand = serde_json::to_string(&Candidate {
        evidence: "Let’s do Monday at 3".to_string(),
        ..m_cand
    }).unwrap();
    let out = review_with_hooks(
        &dir,
        &rows,
        &rows,
        &events,
        now,
        &mut w2,
        Instant::now() + Duration::from_secs(10),
        6,
        Some(ThreadContext { source: "iMessage", thread_id: "20" }),
        &mut MockHooks,
        |_| {
            step += 1;
            match step {
                1 => Ok(vec![ToolCall { id: "1".to_string(), name: "read_thread_history".to_string(), arguments: "{}".to_string() }]),
                2 => Ok(vec![ToolCall { id: "2".to_string(), name: "propose_change".to_string(), arguments: hist_cand.clone() }]),
                _ => Ok(Vec::new()),
            }
        },
    ).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].title, "[Tentative] Leon");
    let _ = fs::remove_dir_all(&dir);
}

use crate::beeper;
use crate::presentation::Proposal;
use crate::review_agent::{ask, review_with, Engine};
use crate::sources::{calendar, gmail, imessage, RawMessage};
use crate::state::{atomic_write, publish, read_stamp, stampfile};
use crate::time_util::{format_row_time, ny_date, yesterday_8am_ny};
use crate::validate::{CalEvent, Row};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const ALL_SOURCES: [&str; 3] = ["Beeper", "Gmail preview", "iMessage"];

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_secs() as i64
}

pub type ContextMap = BTreeMap<(String, String), Vec<Row>>;
pub type ThreadsMap = BTreeMap<(String, String), Vec<Row>>;

pub fn collect_with<F>(
    root: &Path,
    selected: &[String],
    live: bool,
    now: i64,
    warnings: &mut BTreeSet<String>,
    mut reader: F,
) -> (ThreadsMap, BTreeMap<String, PathBuf>, Vec<String>)
where
    F: FnMut(&str, i64, i64, &mut BTreeSet<String>) -> Result<Vec<RawMessage>, String>,
{
    let default_since = if live {
        now - 30
    } else {
        read_stamp(&root.join("last-trigger")).unwrap_or_else(|| yesterday_8am_ny(now))
    };
    let mut threads: ThreadsMap = BTreeMap::new();
    let mut checkpoints: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut succeeded_sources = Vec::new();

    for source in selected {
        let sf = stampfile(root, source, live);
        if !sf.exists() {
            let _ = atomic_write(&sf, &default_since.to_string());
        }
        let since = read_stamp(&sf).unwrap_or(default_since);
        if since >= now {
            succeeded_sources.push(source.clone());
            continue;
        }
        let mut local = BTreeSet::new();
        match reader(source, since, now, &mut local) {
            Ok(msgs) => {
                for m in msgs {
                    if m.ts < since || m.ts >= now {
                        continue;
                    }
                    let body = if m.body.chars().count() > 4000 {
                        local.insert(format!("{source} truncated"));
                        m.body.chars().take(4000).collect()
                    } else {
                        m.body
                    };
                    let row = [format_row_time(m.ts), m.sender, body];
                    threads
                        .entry((source.clone(), m.thread))
                        .or_default()
                        .push(row);
                }
                if !local
                    .iter()
                    .any(|v| v.contains("incomplete") || v.contains("partial"))
                {
                    checkpoints.insert(source.clone(), sf);
                    succeeded_sources.push(source.clone());
                }
            }
            Err(err) => {
                eprintln!("Calendar Manager: {source} error: {err}");
                local.insert(format!("{source} unavailable"));
            }
        }
        warnings.extend(local);
    }
    (threads, checkpoints, succeeded_sources)
}

pub fn triage_with<C, R>(
    root: &Path,
    threads: &mut ThreadsMap,
    now: i64,
    warnings: &mut BTreeSet<String>,
    checkpoints: &mut BTreeMap<String, PathBuf>,
    context: Option<&ContextMap>,
    calendar_fn: C,
    mut review_fn: R,
) -> (Vec<Proposal>, Option<String>)
where
    C: FnOnce(i64) -> Result<(String, Vec<CalEvent>), String>,
    R: FnMut(&Path, &[Row], &[Row], &[CalEvent], i64, &mut BTreeSet<String>, Instant) -> Result<Vec<Proposal>, String>,
{
    let (uid, events) = match calendar_fn(now) {
        Ok(res) => res,
        Err(err) => {
            eprintln!("Calendar Manager: Google Calendar error: {err}");
            warnings.insert("Google Calendar unavailable. Changes blocked.".to_string());
            return (Vec::new(), None);
        }
    };
    let all_rows: Vec<Row> = threads.values().flat_map(|v| v.iter().cloned()).collect();
    let deadline = Instant::now() + Duration::from_secs(3060);
    let mut result = Vec::new();
    for (key, rows) in threads.iter_mut() {
        let source = &key.0;
        rows.sort_by(|a, b| a[0].cmp(&b[0]));
        let history = context.and_then(|c| c.get(key)).map(Vec::as_slice).unwrap_or(&[]);
        let mut i = 0;
        while i < rows.len() {
            if Instant::now() > deadline {
                warnings.insert("Time limit reached".to_string());
                checkpoints.remove(source);
                break;
            }
            let end = (i + 16).min(rows.len());
            let mut prefix: Vec<Row> = history.iter().cloned().chain(rows[..i].iter().cloned()).collect();
            if prefix.len() > 5 {
                prefix.drain(..prefix.len() - 5);
            }
            let mut batch = prefix;
            batch.extend(rows[i..end].iter().cloned());
            let mut local = BTreeSet::new();
            match review_fn(root, &batch, &all_rows, &events, now, &mut local, deadline) {
                Ok(items) => {
                    for mut p in items {
                        p.source = source.clone();
                        result.push(p);
                    }
                    if !local.is_empty() {
                        warnings.extend(local);
                        checkpoints.remove(source);
                    }
                }
                Err(err) => {
                    eprintln!("Calendar Manager: review error for {source}: {err}");
                    warnings.insert("Local review incomplete".to_string());
                    checkpoints.remove(source);
                }
            }
            i = end;
        }
    }
    (result, Some(uid))
}

pub fn scan_live_or_daily(
    root: &Path,
    selected: Option<&[String]>,
    context: Option<&mut ContextMap>,
    engine: Engine,
    now: i64,
) -> Result<(Vec<String>, BTreeSet<String>), String> {
    let live = selected.is_some();
    if !live {
        let today = ny_date(now).format("%Y-%m-%d").to_string();
        let mark = root.join(format!("run-{today}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&mark)
        {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Ok((Vec::new(), BTreeSet::new()));
            }
            Err(e) => return Err(format!("create daily marker: {e}")),
        }
        if let Ok(entries) = fs::read_dir(root) {
            for ent in entries.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                if name.len() == 14 && name.starts_with("run-") {
                    if let Ok(meta) = ent.metadata()
                        && let Ok(mtime) = meta.modified()
                        && let Ok(age) = SystemTime::now().duration_since(mtime)
                        && age.as_secs() > 86_400 * 7
                    {
                        let _ = fs::remove_file(ent.path());
                    }
                }
            }
        }
    }

    let sources: Vec<String> = match selected {
        Some(s) => s.to_vec(),
        None => ALL_SOURCES.iter().map(|s| (*s).to_string()).collect(),
    };
    let mut warnings = BTreeSet::new();
    let (mut threads, mut checkpoints, succeeded_sources) =
        collect_with(root, &sources, live, now, &mut warnings, |src, a, b, w| match src {
            "iMessage" => imessage(a, b, w),
            "Gmail preview" => gmail(a, b, w),
            "Beeper" => beeper::messages(root, a, b, w),
            other => Err(format!("unknown source {other}")),
        });

    if live && threads.is_empty() {
        for f in checkpoints.values() {
            let _ = atomic_write(f, &now.to_string());
        }
        // If every checked source succeeded with no new messages, clear stale warnings for them.
        if !succeeded_sources.is_empty() {
            let _ = publish(root, &[], None, now, &warnings, true, &succeeded_sources);
        }
        return Ok((Vec::new(), warnings));
    }

    let (items, uid) = triage_with(
        root,
        &mut threads,
        now,
        &mut warnings,
        &mut checkpoints,
        context.as_deref(),
        calendar,
        |r, batch, all_rows, events, t, w, deadline| {
            review_with(r, batch, all_rows, events, t, w, deadline, 8, |msgs| {
                ask(engine, msgs)
            })
        },
    );

    let added = publish(
        root,
        &items,
        uid.as_deref(),
        now,
        &warnings,
        live,
        &succeeded_sources,
    )?;

    if uid.is_some() {
        for f in checkpoints.values() {
            let _ = atomic_write(f, &now.to_string());
        }
    }

    if let Some(ctx) = context {
        for (key, rows) in threads {
            let entry = ctx.entry(key).or_default();
            entry.extend(rows);
            if entry.len() > 5 {
                entry.drain(..entry.len() - 5);
            }
        }
        while ctx.len() > 100 {
            if let Some(first) = ctx.keys().next().cloned() {
                ctx.remove(&first);
            } else {
                break;
            }
        }
    }

    if !live {
        let _ = atomic_write(&root.join("last-trigger"), &now.to_string());
        let suffix = if warnings.is_empty() {
            ""
        } else {
            " Some sources incomplete."
        };
        let tail = if added.is_empty() {
            " No new cards needed."
        } else {
            " Open Calendar Manager for approval requests."
        };
        println!("Calendar review ready. {} new proposals.{suffix}{tail}", added.len());
    }
    Ok((added, warnings))
}

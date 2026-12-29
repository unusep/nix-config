use crate::presentation::Proposal;
use crate::validate::identity;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PendingState {
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub expires: i64,
    #[serde(default)]
    pub calendar: Option<String>,
    #[serde(default)]
    pub items: Vec<Proposal>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub live_ids: Vec<String>,
    #[serde(default)]
    pub daily_ids: Vec<String>,
}

pub fn default_root() -> PathBuf {
    let home = std::env::var_os("HOME").expect("HOME set");
    PathBuf::from(home).join(".hermes/calendar-review")
}

pub fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    let parent = path.parent().ok_or("no parent dir")?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("bad filename")?;
    let mut rnd = [0u8; 6];
    rand::fill(&mut rnd);
    let tmp = parent.join(format!(".{name}-{}", hex::encode(rnd)));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| format!("open tmp {}: {e}", tmp.display()))?;
    f.write_all(content.as_bytes())
        .map_err(|e| format!("write tmp: {e}"))?;
    f.sync_all().map_err(|e| format!("fsync tmp: {e}"))?;
    drop(f);
    fs::rename(&tmp, path).map_err(|e| format!("rename tmp: {e}"))?;
    Ok(())
}

pub struct DirLock {
    _file: File,
}

pub fn lock_dir(root: &Path) -> Result<DirLock, String> {
    let f = File::open(root).map_err(|e| format!("open lock dir {}: {e}", root.display()))?;
    let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) };
    if rc != 0 {
        return Err(format!(
            "flock failed on {}: {}",
            root.display(),
            std::io::Error::last_os_error()
        ));
    }
    Ok(DirLock { _file: f })
}

pub fn read_state(root: &Path) -> PendingState {
    let f = root.join("pending.json");
    match fs::read(&f) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => PendingState::default(),
    }
}

pub fn stampfile(root: &Path, source: &str, live: bool) -> PathBuf {
    let prefix = if live { "live-" } else { "daily-" };
    let head = source.split_whitespace().next().unwrap_or(source);
    root.join(format!("{prefix}{head}-timestamp"))
}

pub fn read_stamp(path: &Path) -> Option<i64> {
    fs::read_to_string(path).ok()?.trim().parse::<i64>().ok()
}

pub fn active_proposals(root: &Path, now: i64) -> (Vec<Proposal>, Vec<String>) {
    let f = root.join("pending.json");
    if !f.exists() {
        return (Vec::new(), vec!["Awaiting daily scan".to_string()]);
    }
    let data = read_state(root);
    if now >= data.expires {
        return (Vec::new(), vec!["Review expired".to_string()]);
    }
    let items = data
        .items
        .into_iter()
        .filter(|p| {
            p.expiry_anchor().min(p.expires.unwrap_or(data.expires)) > now
                && !root.join(format!("decision-{}", p.id)).exists()
        })
        .collect();
    (items, data.warnings)
}

/// Publish new proposals into `pending.json`.
/// Unlike the old Python implementation that permanently unioned stale warnings during live runs,
/// `warnings` now reflects the latest run's warnings (preserving unrelated daily warnings only
/// if the source wasn't just checked successfully).
pub fn publish(
    root: &Path,
    result: &[Proposal],
    uid: Option<&str>,
    now: i64,
    warnings: &BTreeSet<String>,
    live: bool,
    checked_sources: &[String],
) -> Result<Vec<String>, String> {
    let _lock = lock_dir(root)?;
    let data = read_state(root);
    let mut kept: Vec<Proposal> = data
        .items
        .into_iter()
        .filter(|p| p.expiry_anchor() > now && p.expires.unwrap_or(data.expires) > now)
        .collect();
    let mut known: BTreeSet<String> = kept.iter().map(identity).collect();
    let mut added = Vec::new();
    if uid.is_some() {
        for p in result {
            let k = identity(p);
            if known.contains(&k) || root.join(format!("decision-{k}")).exists() {
                continue;
            }
            known.insert(k.clone());
            let mut item = p.clone();
            item.id = k.clone();
            item.expires = Some(now + 23 * 3600);
            kept.push(item);
            added.push(k);
        }
    }
    let expiry = kept
        .iter()
        .filter_map(|p| p.expires)
        .fold(now + 23 * 3600, i64::max);

    // Build updated warnings: drop stale warnings for sources that just succeeded on this run.
    let mut merged_warnings: BTreeSet<String> = BTreeSet::new();
    if live {
        for prev in &data.warnings {
            let cleared_by_source = checked_sources.iter().any(|src| {
                prev.starts_with(src) && !warnings.iter().any(|w| w.starts_with(src))
            });
            let cleared_review = (prev == "Local review incomplete"
                || prev == "Review step limit reached")
                && !warnings.contains(prev);
            if !cleared_by_source && !cleared_review {
                merged_warnings.insert(prev.clone());
            }
        }
    }
    for w in warnings {
        merged_warnings.insert(w.clone());
    }

    let state = PendingState {
        created: now,
        expires: expiry,
        calendar: uid.map(str::to_string).or(data.calendar),
        items: kept,
        warnings: merged_warnings.into_iter().collect(),
        live_ids: data.live_ids,
        daily_ids: if live { data.daily_ids } else { added.clone() },
    };
    let json = serde_json::to_string(&state).map_err(|e| format!("serialize pending: {e}"))?;
    atomic_write(&root.join("pending.json"), &json)?;
    Ok(added)
}

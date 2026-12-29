use crate::beeper;
use crate::presentation::notice;
use crate::review_agent::Engine;
use crate::scan::{scan_live_or_daily, unix_now, ContextMap, ALL_SOURCES};
use crate::state::{atomic_write, default_root, lock_dir, read_state, stampfile};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const WINDOW: i64 = 300;

pub fn next_flush(now: i64) -> i64 {
    (now / WINDOW + 1) * WINDOW
}

pub fn due_sources(check: i64, now: i64, dirty: &Mutex<BTreeSet<String>>) -> BTreeSet<String> {
    if now < check {
        return BTreeSet::new();
    }
    let mut todo = {
        let mut guard = dirty.lock().unwrap();
        let taken = guard.clone();
        guard.clear();
        taken
    };
    todo.insert("Gmail preview".to_string());
    if check % 600 == 0 || now - check >= WINDOW {
        for s in ALL_SOURCES {
            todo.insert(s.to_string());
        }
    }
    todo
}

fn log_msg(msg: &str) {
    println!("Calendar Manager: {msg}");
    let _ = std::io::Write::flush(&mut std::io::stdout());
}

fn deliver_notice(root: &Path, ids: &[String]) -> Result<(), String> {
    let items = {
        let _lock = lock_dir(root)?;
        let mut state = read_state(root);
        let now = unix_now();
        let matching: Vec<_> = state
            .items
            .iter()
            .filter(|p| {
                ids.contains(&p.id)
                    && p.expiry_anchor() > now
                    && !root.join(format!("decision-{}", p.id)).exists()
            })
            .cloned()
            .collect();
        if matching.is_empty() {
            return Ok(());
        }
        state.live_ids = matching.iter().map(|p| p.id.clone()).collect();
        let json = serde_json::to_string(&state).map_err(|e| e.to_string())?;
        atomic_write(&root.join("pending.json"), &json)?;
        matching
    };
    let msg = notice(&items);
    let ids_list: Vec<&str> = items.iter().map(|p| p.id.as_str()).collect();
    let key_input = serde_json::json!(["proposal", ids_list]).to_string();
    let delivery_id = hex::encode(Sha256::digest(key_input.as_bytes()));
    let payload = serde_json::json!({
        "msg": msg,
        "delivery_id": delivery_id,
    })
    .to_string();

    let py_bin = root
        .parent()
        .unwrap()
        .join("tools/python-3.14.9+20261021-darwin-arm64/bin/python3");
    let py = if py_bin.is_file() {
        py_bin
    } else {
        std::path::PathBuf::from("/usr/bin/python3")
    };
    let hermes_agent = root.parent().unwrap().join("hermes-agent");
    let script = format!(
        r#"
import json, sys
from pathlib import Path
sys.path.insert(0, {ha:?})
import hermes_bootstrap
from bots.live_delivery import deliver_to_live_owner, find_canonical_live_owner
home = Path({prof:?})
owner = find_canonical_live_owner(home)
if not owner:
    raise RuntimeError('no live owner')
p = json.loads(sys.stdin.read())
receipt = deliver_to_live_owner(home, owner, p['msg'], delivery_id=p['delivery_id'], presentation='notice')
if receipt.get('status') in ('failed', 'rejected', 'refused'):
    raise RuntimeError(f"delivery {{receipt.get('status')}}")
"#,
        ha = hermes_agent.to_string_lossy(),
        prof = root.parent().unwrap().join("profiles/calendar").to_string_lossy()
    );
    let mut child = Command::new(py)
        .args(["-I", "-B", "-c", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn delivery: {e}"))?;
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.as_bytes())
        .map_err(|e| format!("write delivery payload: {e}"))?;
    let out = child
        .wait_with_output()
        .map_err(|e| format!("wait delivery: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "delivery failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    log_msg("proposal notice handed to Calendar chat");
    Ok(())
}

static STOP_FLAG: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_sig(_: libc::c_int) {
    STOP_FLAG.store(true, Ordering::SeqCst);
}

fn spawn_imessage_watch(dirty: Arc<Mutex<BTreeSet<String>>>, stop: Arc<AtomicBool>) {
    thread::spawn(move || {
        let mut delay = 10u64;
        while !stop.load(Ordering::SeqCst) {
            let started = Instant::now();
            let imsg = crate::sources::imsg_path();
            let res = Command::new(&imsg)
                .args(["watch", "--json", "--debounce", "500ms"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn();
            match res {
                Ok(mut child) => {
                    log_msg("imsg watch started");
                    let mut exit_reason = String::new();
                    if let Some(mut stdout) = child.stdout.take() {
                        let fd = stdout.as_raw_fd();
                        let mut buf = [0u8; 65536];
                        while !stop.load(Ordering::SeqCst) {
                            let mut pfd = libc::pollfd {
                                fd,
                                events: libc::POLLIN,
                                revents: 0,
                            };
                            let pr = unsafe { libc::poll(&mut pfd, 1, 2000) };
                            if pr < 0 {
                                let err = std::io::Error::last_os_error();
                                if err.kind() == std::io::ErrorKind::Interrupted {
                                    continue;
                                }
                                exit_reason = format!("poll err: {err}");
                                break;
                            }
                            if pr == 0 {
                                continue;
                            }
                            match stdout.read(&mut buf) {
                                Ok(0) => {
                                    exit_reason = format!("stdout EOF (revents={:#x})", pfd.revents);
                                    break;
                                }
                                Err(e) => {
                                    exit_reason = format!("stdout err: {e}");
                                    break;
                                }
                                Ok(_) => {
                                    dirty.lock().unwrap().insert("iMessage".to_string());
                                }
                            }
                        }
                    }
                    let _ = child.kill();
                    let status = child.wait().ok();
                    let mut err_txt = String::new();
                    if let Some(mut stderr) = child.stderr.take() {
                        let _ = stderr.read_to_string(&mut err_txt);
                    }
                    let err_summary: String = err_txt.lines().take(3).collect::<Vec<_>>().join(" | ");
                    if !stop.load(Ordering::SeqCst) {
                        log_msg(&format!(
                            "imsg watch exited ({exit_reason}, status={status:?}, stderr={err_summary:?})"
                        ));
                    }
                }
                Err(e) => {
                    log_msg(&format!("imessage unavailable {e}"));
                }
            }
            if started.elapsed() > Duration::from_secs(60) {
                delay = 10;
            }
            if !stop.load(Ordering::SeqCst) {
                let end = Instant::now() + Duration::from_secs(delay);
                while Instant::now() < end && !stop.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(500));
                }
                delay = (delay * 2).min(300);
            }
        }
    });
}

fn spawn_beeper_watch(
    root: std::path::PathBuf,
    dirty: Arc<Mutex<BTreeSet<String>>>,
    stop: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        let mut delay = 10u64;
        while !stop.load(Ordering::SeqCst) {
            let started = Instant::now();
            match beeper::subscribe(&root) {
                Ok(mut ws) => {
                    log_msg("Beeper all-chat subscription ready");
                    dirty.lock().unwrap().insert("Beeper".to_string());
                    while !stop.load(Ordering::SeqCst) {
                        match ws.read() {
                            Ok(tungstenite::Message::Text(txt)) => {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt)
                                    && v.get("type")
                                        .and_then(|t| t.as_str())
                                        .is_some_and(|t| t.starts_with("message."))
                                {
                                    dirty.lock().unwrap().insert("Beeper".to_string());
                                }
                            }
                            Ok(tungstenite::Message::Close(_)) => break,
                            Ok(_) => {}
                            Err(tungstenite::Error::Io(ref e))
                                if matches!(
                                    e.kind(),
                                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                                ) =>
                            {
                                continue;
                            }
                            Err(_) => break,
                        }
                    }
                    let _ = ws.close(None);
                }
                Err(e) => {
                    log_msg(&format!("social unavailable {e}"));
                }
            }
            if started.elapsed() > Duration::from_secs(60) {
                delay = 10;
            }
            if !stop.load(Ordering::SeqCst) {
                let end = Instant::now() + Duration::from_secs(delay);
                while Instant::now() < end && !stop.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(500));
                }
                delay = (delay * 2).min(300);
            }
        }
    });
}

pub fn run_live(parent_pid: Option<u32>, engine: Engine) -> Result<(), String> {
    unsafe {
        libc::umask(0o077);
        libc::signal(libc::SIGTERM, handle_sig as *const () as usize);
        libc::signal(libc::SIGINT, handle_sig as *const () as usize);
    }
    let root = default_root();
    let lock_path = root.join(".live.lock");
    let lock_file = File::create(&lock_path)
        .map_err(|e| format!("open live lock {}: {e}", lock_path.display()))?;
    let rc = unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        return Err("another calendar-manager live instance is already running".to_string());
    }

    if let Some(parent) = parent_pid {
        let cur_parent = unsafe { libc::getppid() as u32 };
        if parent != cur_parent {
            return Ok(());
        }
    }

    let now_init = unix_now();
    for s in ALL_SOURCES {
        let sf = stampfile(&root, s, true);
        if !sf.exists() {
            let _ = atomic_write(&sf, &(now_init - 1).to_string());
        }
    }

    let stop = Arc::new(AtomicBool::new(false));
    let dirty = Arc::new(Mutex::new(BTreeSet::new()));

    if let Some(parent) = parent_pid {
        let s = Arc::clone(&stop);
        thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_secs(2));
                if unsafe { libc::getppid() as u32 } != parent {
                    s.store(true, Ordering::SeqCst);
                    break;
                }
            }
        });
    }

    spawn_imessage_watch(Arc::clone(&dirty), Arc::clone(&stop));
    spawn_beeper_watch(root.clone(), Arc::clone(&dirty), Arc::clone(&stop));

    let mut context = ContextMap::new();
    let mut retry: Vec<String> = Vec::new();
    let mut last_clear = unix_now();
    let mut check = next_flush(last_clear);
    log_msg("five-minute batches ready (rust calendar-manager)");

    while !stop.load(Ordering::SeqCst) && !STOP_FLAG.load(Ordering::SeqCst) {
        let now = unix_now();
        let wait_secs = (check - now).clamp(0, 30) as u64;
        if wait_secs > 0 {
            let end = Instant::now() + Duration::from_secs(wait_secs);
            while Instant::now() < end
                && !stop.load(Ordering::SeqCst)
                && !STOP_FLAG.load(Ordering::SeqCst)
            {
                thread::sleep(Duration::from_millis(500));
            }
            continue;
        }
        let now = unix_now();
        if now < check {
            continue;
        }
        let todo = due_sources(check, now, &dirty);
        check = next_flush(now);
        if now - last_clear >= 86_400 {
            context.clear();
            last_clear = now;
        }
        if todo.is_empty() {
            continue;
        }
        let selected: Vec<String> = todo.into_iter().collect();
        match scan_live_or_daily(&root, Some(&selected), Some(&mut context), engine, now) {
            Ok((ids, w)) => {
                retry.extend(ids);
                let suffix = if w.is_empty() {
                    String::new()
                } else {
                    format!(" (partial: {})", w.into_iter().collect::<Vec<_>>().join(", "))
                };
                log_msg(&format!("review complete {}{suffix}", selected.join(",")));
                if !retry.is_empty() {
                    if let Err(e) = deliver_notice(&root, &retry) {
                        log_msg(&format!("delivery retry pending: {e}"));
                    } else {
                        retry.clear();
                    }
                }
            }
            Err(e) => {
                log_msg(&format!("review failed: {e}"));
            }
        }
        check = check.max(next_flush(unix_now()));
    }

    stop.store(true, Ordering::SeqCst);
    Ok(())
}

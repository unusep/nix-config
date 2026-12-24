use calendar_manager::checks;
use calendar_manager::live;
use calendar_manager::review_agent::Engine;
use calendar_manager::scan::scan_live_or_daily;
use calendar_manager::state::default_root;
use std::env;
use std::process::ExitCode;

fn parse_engine(args: &[String]) -> Result<(Engine, Vec<String>), String> {
    let mut engine = Engine::Glimmer;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--engine" {
            let val = args.get(i + 1).ok_or("--engine requires glimmer or gemini")?;
            engine = Engine::parse(val)?;
            i += 2;
        } else if let Some(val) = args[i].strip_prefix("--engine=") {
            engine = Engine::parse(val)?;
            i += 1;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }
    Ok((engine, rest))
}

fn usage() -> &'static str {
    "calendar-manager <command> [options]

Commands:
  scan [--engine glimmer|gemini]          Run the daily calendar review scan
  live [--parent PID] [--engine ...]      Run the 5-minute coalescing live watcher
  doctor                                  Run live read-only checks on all sources & Glimmer
  benchmark [--engine ...] [case...]      Run synthetic acceptance benchmark
  e2e [--engine ...]                      Run isolated end-to-end test (no real writes)
  verify [--model] [--engine ...]         Verify local Hermes links (and optionally benchmark)
  contacts-status                         Print macOS Contacts authorization status
  source-check                            Verify iMessage index and window read
  name-check                              Verify iMessage contact name resolution
  permissions [category...]               Launch Hermes Helper interactive permission prompts
  render <heading|card|notice|receipt|markdown>   Render JSON payload from stdin
"
}

fn run() -> Result<(), String> {
    let raw: Vec<String> = env::args().skip(1).collect();
    if raw.is_empty() || matches!(raw[0].as_str(), "-h" | "--help" | "help") {
        print!("{}", usage());
        return Ok(());
    }
    let cmd = raw[0].as_str();
    let (engine, rest) = parse_engine(&raw[1..])?;
    match cmd {
        "scan" => {
            unsafe { libc::umask(0o077) };
            let root = default_root();
            scan_live_or_daily(&root, None, None, engine, calendar_manager::scan::unix_now())?;
            Ok(())
        }
        "live" => {
            let mut parent = None;
            let mut i = 0;
            while i < rest.len() {
                if rest[i] == "--parent" {
                    parent = rest.get(i + 1).and_then(|s| s.parse::<u32>().ok());
                    i += 2;
                } else {
                    i += 1;
                }
            }
            live::run_live(parent, engine)
        }
        "doctor" => checks::doctor(),
        "benchmark" => checks::benchmark(engine, &rest),
        "e2e" => checks::e2e(engine),
        "verify" => {
            let with_model = rest.iter().any(|a| a == "--model");
            checks::verify(with_model, engine)
        }
        "contacts-status" => checks::contacts_status(),
        "source-check" => checks::source_check(),
        "name-check" => checks::name_check(),
        "permissions" => checks::permissions(&rest),
        "render" => {
            let kind = rest.first().ok_or("render requires a kind")?;
            checks::render(kind)
        }
        other => Err(format!("unknown command '{other}'\n\n{}", usage())),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("calendar-manager: {e}");
            ExitCode::FAILURE
        }
    }
}

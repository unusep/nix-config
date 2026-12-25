use gemini_escalate::{eval, guard};
use std::io::{self, Read};
use std::process::ExitCode;

fn cmd_guard() -> ExitCode {
    let mut buf = String::new();
    if let Err(e) = io::stdin().read_to_string(&mut buf) {
        eprintln!("failed to read stdin: {e}");
        return ExitCode::from(2);
    }
    let input: guard::GuardInput = match serde_json::from_str(&buf) {
        Ok(v) => v,
        Err(e) => {
            let out = serde_json::json!({
                "allowed": false,
                "error": format!("Refused: malformed guard input ({e}).")
            });
            println!("{out}");
            return ExitCode::SUCCESS;
        }
    };
    let result = guard::check(&input);
    println!(
        "{}",
        serde_json::to_string(&result).expect("serializable guard result")
    );
    ExitCode::SUCCESS
}

fn cmd_route() -> ExitCode {
    let mut buf = String::new();
    if let Err(e) = io::stdin().read_to_string(&mut buf) {
        eprintln!("failed to read stdin: {e}");
        return ExitCode::from(2);
    }
    let input: guard::RouteInput = match serde_json::from_str(&buf) {
        Ok(v) => v,
        Err(e) => {
            let out = serde_json::json!({
                "allowed": false,
                "route": {},
                "error": format!("Refused: malformed route input ({e}).")
            });
            println!("{out}");
            return ExitCode::SUCCESS;
        }
    };
    let verdict = guard::check_route(&input);
    println!(
        "{}",
        serde_json::to_string(&verdict).expect("serializable route verdict")
    );
    ExitCode::SUCCESS
}

fn cmd_route_schema() -> ExitCode {
    let out = serde_json::json!({
        "task_parameters": guard::route_task_parameters(),
        "description": guard::route_description()
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&out).expect("serializable route schema")
    );
    ExitCode::SUCCESS
}

fn cmd_schema() -> ExitCode {
    println!(
        "{}",
        serde_json::to_string_pretty(&guard::tool_schema()).expect("serializable schema")
    );
    ExitCode::SUCCESS
}

fn cmd_multiturn() -> ExitCode {
    match eval::run_multiturn_benchmark() {
        Ok(val) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&val).expect("serializable multiturn report")
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("multiturn error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_interleaved() -> ExitCode {
    match eval::run_interleaved_benchmark() {
        Ok(val) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&val).expect("serializable interleaved report")
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("interleaved error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_stress() -> ExitCode {
    match eval::run_stress_benchmark() {
        Ok(val) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&val).expect("serializable stress report")
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("stress error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_clf_eval() -> ExitCode {
    match eval::run_classifier_only() {
        Ok(val) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&val).expect("serializable clf report")
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("clf-eval error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_compare3() -> ExitCode {
    match eval::run_compare3() {
        Ok(val) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&val).expect("serializable compare3 report")
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("compare3 error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_eval(args: &[String]) -> ExitCode {
    let skip_routing = args.iter().any(|a| a == "--skip-routing");
    let skip_live_gemini = args.iter().any(|a| a == "--skip-live-gemini");
    let skip_bench = args.iter().any(|a| a == "--skip-bench");
    let filter_cases: Option<Vec<&str>> = args
        .iter()
        .position(|a| a == "--cases")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.split(',').collect());

    let routing = if skip_routing {
        None
    } else {
        match eval::run_routing_evals(filter_cases.as_deref()) {
            Ok(r) => Some(r),
            Err(e) => {
                eprintln!("routing eval error: {e}");
                return ExitCode::FAILURE;
            }
        }
    };

    let benchmark = if skip_bench {
        serde_json::json!({ "skipped": true })
    } else {
        match eval::run_benchmark(!skip_live_gemini) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("benchmark error: {e}");
                return ExitCode::FAILURE;
            }
        }
    };

    let route_ok = routing
        .as_ref()
        .is_none_or(|r| r.total == 0 || r.passed >= r.total.saturating_sub(1));

    let report = eval::EvalReport { routing, benchmark };
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("serializable eval report")
    );
    if route_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("guard") => cmd_guard(),
        Some("route") => cmd_route(),
        Some("route-schema") => cmd_route_schema(),
        Some("schema") => cmd_schema(),
        Some("compare3") => cmd_compare3(),
        Some("clf-eval") => cmd_clf_eval(),
        Some("stress") => cmd_stress(),
        Some("multiturn") => cmd_multiturn(),
        Some("interleaved") => cmd_interleaved(),
        Some("eval") => cmd_eval(&args[1..]),
        _ => {
            eprintln!(
                "usage: gemini-escalate <guard|route|route-schema|schema|clf-eval|compare3|stress|multiturn|interleaved|eval [--skip-routing] [--skip-bench] [--skip-live-gemini] [--cases a,b]>"
            );
            ExitCode::from(64)
        }
    }
}

use std::io::{self, Read};
use std::process::ExitCode;

use serde_json::{Value, json};

use hermes_boundary_guard::policy::{CheckRequest, evaluate};
use hermes_boundary_guard::redact::redact_json_value;

fn read_stdin() -> Result<String, String> {
    let mut buf = String::new();
    io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| format!("Failed reading stdin: {e}"))?;
    Ok(buf)
}

fn run_check() -> Result<Value, String> {
    let raw = read_stdin()?;
    let req: CheckRequest =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid check JSON request: {e}"))?;
    let resp = evaluate(&req);
    serde_json::to_value(&resp).map_err(|e| format!("Failed serializing response: {e}"))
}

fn run_redact_audit() -> Result<Value, String> {
    let raw = read_stdin()?;
    let val: Value =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid redact-audit JSON request: {e}"))?;
    Ok(redact_json_value(&val))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let subcmd = args.get(1).map(String::as_str).unwrap_or("");

    let result = match subcmd {
        "check" => run_check(),
        "redact-audit" => run_redact_audit(),
        _ => {
            eprintln!("usage: hermes-boundary-guard <check|redact-audit>");
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(val) => {
            println!(
                "{}",
                serde_json::to_string(&val).unwrap_or_else(|_| r#"{"verdict":"escalate","reason":"serialization error","rule_key":"internal:error"}"#.into())
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            println!(
                "{}",
                json!({
                    "verdict": "escalate",
                    "reason": err,
                    "rule_key": "internal:error"
                })
            );
            ExitCode::from(1)
        }
    }
}

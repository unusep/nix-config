use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::filter::OpItemSummary;

pub const DEFAULT_OP_BIN: &str = "/etc/profiles/per-user/deshunc/bin/op";
pub const TARGET_VAULT_NAME: &str = "Hermes Agent";
pub const TARGET_VAULT_ID: &str = "jlv4z6gspuossxoaz7tmehst4y";

pub enum AuthMode<'a> {
    /// Use 1Password Desktop app integration (biometric / unlocked desktop app).
    /// Explicitly strips service account / session / Connect env vars.
    DesktopApp,
    /// Use the read-only service account token for checking the target vault only.
    ServiceAccount(&'a str),
}

fn build_op_cmd(op_bin: &Path, auth: AuthMode<'_>, args: &[&str]) -> Command {
    let mut cmd = Command::new(op_bin);
    cmd.args(args);
    cmd.env_remove("OP_SERVICE_ACCOUNT_TOKEN");
    cmd.env_remove("OP_CONNECT_HOST");
    cmd.env_remove("OP_CONNECT_TOKEN");
    cmd.env_remove("OP_SESSION");
    // Remove any OP_SESSION_* variables so desktop app integration is deterministic.
    for (k, _) in std::env::vars() {
        if k.starts_with("OP_SESSION_") {
            cmd.env_remove(&k);
        }
    }
    cmd.env("NO_COLOR", "1");
    if let AuthMode::ServiceAccount(token) = auth {
        cmd.env("OP_SERVICE_ACCOUNT_TOKEN", token);
    }
    cmd
}

pub fn run_op(
    op_bin: &Path,
    auth: AuthMode<'_>,
    args: &[&str],
    stdin_bytes: Option<&[u8]>,
) -> Result<String, String> {
    let mut cmd = build_op_cmd(op_bin, auth, args);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    if stdin_bytes.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch op ({}): {e}", op_bin.display()))?;

    if let Some(bytes) = stdin_bytes {
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(bytes)
                .map_err(|e| format!("Failed writing payload to op stdin: {e}"))?;
        }
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for op: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        // Never leak unexpected large payloads; keep only a concise error line.
        let brief: String = stderr.lines().take(2).collect::<Vec<_>>().join(" | ");
        return Err(if brief.is_empty() {
            format!("op exited with status {}", output.status)
        } else {
            brief
        });
    }

    String::from_utf8(output.stdout).map_err(|e| format!("op returned non-UTF-8 output: {e}"))
}

pub fn list_logins(op_bin: &Path, auth: AuthMode<'_>) -> Result<Vec<OpItemSummary>, String> {
    let out = run_op(
        op_bin,
        auth,
        &["item", "list", "--categories", "Login", "--format", "json"],
        None,
    )?;
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(trimmed).map_err(|e| format!("Failed to parse op item list: {e}"))
}

pub fn get_item_json(
    op_bin: &Path,
    item_id: &str,
    vault_id: &str,
) -> Result<Value, String> {
    let out = run_op(
        op_bin,
        AuthMode::DesktopApp,
        &["item", "get", item_id, "--vault", vault_id, "--format", "json"],
        None,
    )?;
    serde_json::from_str(&out).map_err(|e| format!("Failed to parse op item JSON: {e}"))
}

pub fn create_item_from_json(
    op_bin: &Path,
    target_vault_id: &str,
    payload: &Value,
) -> Result<Value, String> {
    let bytes = serde_json::to_vec(payload)
        .map_err(|e| format!("Failed to serialize Login payload: {e}"))?;
    let out = run_op(
        op_bin,
        AuthMode::DesktopApp,
        &["item", "create", "--vault", target_vault_id, "--format", "json", "-"],
        Some(&bytes),
    )?;
    serde_json::from_str(&out).map_err(|e| format!("Failed to parse created item JSON: {e}"))
}

/// Read OP_SERVICE_ACCOUNT_TOKEN from a profile `.env` file without mutating process env.
pub fn read_service_token_from_env_file(path: &Path) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("OP_SERVICE_ACCOUNT_TOKEN=") {
            let unquoted = rest.trim().trim_matches('"').trim_matches('\'');
            if !unquoted.is_empty() {
                return Some(unquoted.to_string());
            }
        }
    }
    None
}

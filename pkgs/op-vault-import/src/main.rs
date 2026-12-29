use std::io::{self, Read};
use std::path::PathBuf;
use std::process::ExitCode;

use serde::{Deserialize, Serialize};
use serde_json::json;

use op_vault_import::filter::{
    CandidateMeta, extract_origins, match_login_items, sanitize_login_for_import, to_candidate,
};
use op_vault_import::op::{
    AuthMode, DEFAULT_OP_BIN, TARGET_VAULT_ID, TARGET_VAULT_NAME, create_item_from_json,
    get_item_json, list_logins, read_service_token_from_env_file,
};

#[derive(Debug, Deserialize)]
struct Request {
    site: String,
    #[serde(default)]
    item_id: Option<String>,
    #[serde(default)]
    source_vault: Option<String>,
    #[serde(default)]
    profile_env: Option<String>,
    #[serde(default)]
    op_bin: Option<String>,
}

#[derive(Debug, Serialize)]
struct Response {
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vault: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    origins: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    has_totp: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    candidates: Option<Vec<CandidateMeta>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

fn read_request() -> Result<Request, String> {
    let mut buf = String::new();
    io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| format!("Failed reading stdin: {e}"))?;
    serde_json::from_str(&buf).map_err(|e| format!("Invalid JSON request: {e}"))
}

fn resolve_op_bin(req: &Request) -> PathBuf {
    req.op_bin
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_OP_BIN))
}

fn check_existing(req: &Request) -> Result<Option<Response>, String> {
    let op_bin = resolve_op_bin(req);
    let token = req
        .profile_env
        .as_deref()
        .and_then(|p| read_service_token_from_env_file(&PathBuf::from(p)))
        .or_else(|| std::env::var("OP_SERVICE_ACCOUNT_TOKEN").ok());

    let Some(token) = token else {
        return Ok(None);
    };

    let existing = list_logins(&op_bin, AuthMode::ServiceAccount(&token))?;
    let matches = match_login_items(&existing, &req.site, None, None, None);
    if matches.is_empty() {
        return Ok(None);
    }

    let first = &matches[0];
    Ok(Some(Response {
        status: "already_available",
        title: Some(first.title.clone()),
        vault: Some(TARGET_VAULT_NAME),
        origins: Some(extract_origins(&first.urls)),
        has_totp: None,
        candidates: None,
        message: Some(
            "Matching login is already in the Hermes Agent vault. Call browser_vault(action='list') or browser_vault(action='fill')."
                .into(),
        ),
    }))
}

fn do_import(req: &Request) -> Result<Response, String> {
    if req.site.trim().is_empty() && req.item_id.as_deref().unwrap_or("").trim().is_empty() {
        return Err("site is required.".into());
    }

    // 1. Fast path: already in Hermes Agent? (Uses read-only SA, never touches personal vaults.)
    if req.item_id.is_none() {
        if let Ok(Some(already)) = check_existing(req) {
            return Ok(already);
        }
    }

    let op_bin = resolve_op_bin(req);

    // 2. Query personal vaults via 1Password Desktop app integration (may prompt Touch ID).
    let all_logins = list_logins(&op_bin, AuthMode::DesktopApp)?;
    let matches = match_login_items(
        &all_logins,
        &req.site,
        req.item_id.as_deref(),
        req.source_vault.as_deref(),
        Some(TARGET_VAULT_ID),
    );

    if matches.is_empty() {
        return Ok(Response {
            status: "not_found",
            title: None,
            vault: None,
            origins: None,
            has_totp: None,
            candidates: None,
            message: Some(format!(
                "No Login item matching '{}' was found in your personal 1Password vaults.",
                req.site.trim()
            )),
        });
    }

    if matches.len() > 1 {
        let candidates: Vec<CandidateMeta> = matches.iter().map(to_candidate).collect();
        return Ok(Response {
            status: "ambiguous",
            title: None,
            vault: None,
            origins: None,
            has_totp: None,
            candidates: Some(candidates),
            message: Some(
                "Multiple Login items matched. Ask the user which one to import, then call op_request_credential_import again with item_id and source_vault."
                    .into(),
            ),
        });
    }

    let chosen = &matches[0];
    let full = get_item_json(&op_bin, &chosen.id, &chosen.vault.id)?;
    let (sanitized, has_totp) = sanitize_login_for_import(&full)?;
    let created = create_item_from_json(&op_bin, TARGET_VAULT_ID, &sanitized)?;

    let created_title = created
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| chosen.title.clone());

    Ok(Response {
        status: "imported",
        title: Some(created_title),
        vault: Some(TARGET_VAULT_NAME),
        origins: Some(extract_origins(&chosen.urls)),
        has_totp: Some(has_totp),
        candidates: None,
        message: Some(
            "Copied login (username, password, URLs, and TOTP if present; notes/custom fields excluded) into the Hermes Agent vault. Call browser_vault(action='list') or browser_vault(action='fill') to sign in."
                .into(),
        ),
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let subcmd = args.get(1).map(String::as_str).unwrap_or("");

    let result = match subcmd {
        "check" => read_request().and_then(|req| match check_existing(&req)? {
            Some(resp) => Ok(resp),
            None => Ok(Response {
                status: "not_in_agent_vault",
                title: None,
                vault: Some(TARGET_VAULT_NAME),
                origins: None,
                has_totp: None,
                candidates: None,
                message: None,
            }),
        }),
        "import" => read_request().and_then(|req| do_import(&req)),
        _ => {
            eprintln!("usage: op-vault-import <check|import>");
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(resp) => {
            println!(
                "{}",
                serde_json::to_string(&resp).unwrap_or_else(|_| r#"{"status":"error"}"#.into())
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            println!("{}", json!({ "status": "error", "error": err }));
            ExitCode::from(1)
        }
    }
}

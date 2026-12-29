use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use url::Url;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct OpVaultRef {
    pub id: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct OpUrlEntry {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub primary: Option<bool>,
    pub href: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct OpItemSummary {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub category: String,
    pub vault: OpVaultRef,
    #[serde(default)]
    pub urls: Vec<OpUrlEntry>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CandidateMeta {
    pub item_id: String,
    pub title: String,
    pub source_vault: String,
    pub origins: Vec<String>,
}

/// Normalize a user/agent site query into a lowercase host (without port/path/scheme)
/// if it looks like a URL or domain, plus a lowercase trimmed query string.
pub fn normalize_query(raw: &str) -> (Option<String>, String) {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.is_empty() {
        return (None, String::new());
    }

    let candidate_url = if lower.contains("://") {
        lower.clone()
    } else {
        format!("https://{lower}")
    };

    let host = Url::parse(&candidate_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.trim_end_matches('.').to_ascii_lowercase()))
        .filter(|h| h.contains('.') && !h.contains(char::is_whitespace));

    (host, lower)
}

pub fn extract_host(href: &str) -> Option<String> {
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    Url::parse(&with_scheme)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.trim_end_matches('.').to_ascii_lowercase()))
}

pub fn extract_origins(urls: &[OpUrlEntry]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in urls {
        let trimmed = entry.href.trim();
        if trimmed.is_empty() {
            continue;
        }
        let with_scheme = if trimmed.contains("://") {
            trimmed.to_string()
        } else {
            format!("https://{trimmed}")
        };
        if let Ok(u) = Url::parse(&with_scheme) {
            if let Some(host) = u.host_str() {
                let origin = match u.port() {
                    Some(p) => format!("{}://{}:{}", u.scheme(), host.to_ascii_lowercase(), p),
                    None => format!("{}://{}", u.scheme(), host.to_ascii_lowercase()),
                };
                if !out.contains(&origin) {
                    out.push(origin);
                }
            }
        }
    }
    out
}

/// Exact host match or dot-bounded subdomain match (so `github.com` matches
/// `www.github.com` and `gist.github.com`, never `evilgithub.com`).
pub fn host_matches(item_host: &str, query_host: &str) -> bool {
    let a = item_host.trim_start_matches("www.");
    let b = query_host.trim_start_matches("www.");
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || a.ends_with(&format!(".{b}")) || b.ends_with(&format!(".{a}"))
}

/// Filter Login items matching `site`, optionally narrowed by `source_vault` and/or `item_id`.
/// Excludes items belonging to `exclude_vault_id`.
pub fn match_login_items(
    items: &[OpItemSummary],
    site: &str,
    item_id: Option<&str>,
    source_vault: Option<&str>,
    exclude_vault_id: Option<&str>,
) -> Vec<OpItemSummary> {
    let vault_filter = source_vault
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let eligible: Vec<&OpItemSummary> = items
        .iter()
        .filter(|it| it.category.eq_ignore_ascii_case("LOGIN"))
        .filter(|it| {
            exclude_vault_id
                .map(|ex| it.vault.id != ex)
                .unwrap_or(true)
        })
        .filter(|it| {
            vault_filter
                .as_deref()
                .map(|vf| {
                    it.vault.name.to_ascii_lowercase() == vf || it.vault.id.to_ascii_lowercase() == vf
                })
                .unwrap_or(true)
        })
        .collect();

    if let Some(id) = item_id.map(str::trim).filter(|s| !s.is_empty()) {
        return eligible
            .into_iter()
            .filter(|it| it.id == id)
            .cloned()
            .collect();
    }

    let (query_host, query_lower) = normalize_query(site);
    if query_lower.is_empty() {
        return Vec::new();
    }

    // Prefer URL host matches first (strict domain boundary).
    if let Some(ref qh) = query_host {
        let by_host: Vec<OpItemSummary> = eligible
            .iter()
            .filter(|it| {
                it.urls
                    .iter()
                    .filter_map(|u| extract_host(&u.href))
                    .any(|ih| host_matches(&ih, qh))
            })
            .map(|&it| it.clone())
            .collect();
        if !by_host.is_empty() {
            return by_host;
        }
    }

    // Fallback: exact title match first, then substring title match.
    let exact_title: Vec<OpItemSummary> = eligible
        .iter()
        .filter(|it| it.title.trim().to_ascii_lowercase() == query_lower)
        .map(|&it| it.clone())
        .collect();
    if !exact_title.is_empty() {
        return exact_title;
    }

    eligible
        .iter()
        .filter(|it| it.title.to_ascii_lowercase().contains(&query_lower))
        .map(|&it| it.clone())
        .collect()
}

/// Build a sanitized Login item JSON payload for `op item create --vault <target> -`.
///
/// Security:
/// - Refuses any item whose category is not `LOGIN`.
/// - Keeps ONLY `title`, `category`, `urls`, `tags`, and authentication fields:
///   `purpose` in (`USERNAME`, `PASSWORD`), or `type == "OTP"` (for TOTP auto-fill).
/// - Explicitly drops `NOTES`, recovery codes, custom text/concealed fields, attachments,
///   and vault/item metadata so unrelated secrets on the source item are never copied.
pub fn sanitize_login_for_import(item: &Value) -> Result<(Value, bool), String> {
    let category = item
        .get("category")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !category.eq_ignore_ascii_case("LOGIN") {
        return Err(format!(
            "Refused: item category '{category}' is not LOGIN."
        ));
    }

    let title = item
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Refused: Login item has no title.".to_string())?;

    let mut clean_fields: Vec<Value> = Vec::new();
    let mut has_totp = false;

    if let Some(fields) = item.get("fields").and_then(Value::as_array) {
        for field in fields {
            let purpose = field
                .get("purpose")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let ftype = field
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();

            let keep = matches!(purpose, "USERNAME" | "PASSWORD")
                || ftype.eq_ignore_ascii_case("OTP");

            if !keep {
                continue;
            }

            let Some(val) = field.get("value").and_then(Value::as_str) else {
                continue;
            };
            if val.is_empty() {
                continue;
            }

            if ftype.eq_ignore_ascii_case("OTP") {
                has_totp = true;
            }

            let mut out_field = Map::new();
            if let Some(id) = field.get("id").and_then(Value::as_str) {
                out_field.insert("id".into(), Value::String(id.to_string()));
            }
            if !ftype.is_empty() {
                out_field.insert("type".into(), Value::String(ftype.to_string()));
            }
            if !purpose.is_empty() {
                out_field.insert("purpose".into(), Value::String(purpose.to_string()));
            }
            if let Some(label) = field.get("label").and_then(Value::as_str) {
                out_field.insert("label".into(), Value::String(label.to_string()));
            }
            out_field.insert("value".into(), Value::String(val.to_string()));
            clean_fields.push(Value::Object(out_field));
        }
    }

    let mut clean_urls: Vec<Value> = Vec::new();
    if let Some(urls) = item.get("urls").and_then(Value::as_array) {
        for u in urls {
            if let Some(href) = u.get("href").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                let mut entry = Map::new();
                entry.insert("href".into(), Value::String(href.trim().to_string()));
                if let Some(primary) = u.get("primary").and_then(Value::as_bool) {
                    entry.insert("primary".into(), Value::Bool(primary));
                }
                if let Some(label) = u.get("label").and_then(Value::as_str) {
                    entry.insert("label".into(), Value::String(label.to_string()));
                }
                clean_urls.push(Value::Object(entry));
            }
        }
    }

    let payload = json!({
        "title": title,
        "category": "LOGIN",
        "tags": ["hermes-imported"],
        "urls": clean_urls,
        "fields": clean_fields,
    });

    Ok((payload, has_totp))
}

pub fn to_candidate(it: &OpItemSummary) -> CandidateMeta {
    CandidateMeta {
        item_id: it.id.clone(),
        title: it.title.clone(),
        source_vault: it.vault.name.clone(),
        origins: extract_origins(&it.urls),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(id: &str, title: &str, vault_id: &str, vault_name: &str, urls: &[&str]) -> OpItemSummary {
        OpItemSummary {
            id: id.into(),
            title: title.into(),
            category: "LOGIN".into(),
            vault: OpVaultRef {
                id: vault_id.into(),
                name: vault_name.into(),
            },
            urls: urls
                .iter()
                .map(|u| OpUrlEntry {
                    label: None,
                    primary: None,
                    href: (*u).into(),
                })
                .collect(),
        }
    }

    #[test]
    fn host_matching_prevents_suffix_spoofing() {
        assert!(host_matches("github.com", "github.com"));
        assert!(host_matches("www.github.com", "github.com"));
        assert!(host_matches("gist.github.com", "github.com"));
        assert!(!host_matches("evilgithub.com", "github.com"));
        assert!(!host_matches("github.com.evil.org", "github.com"));
    }

    #[test]
    fn excludes_target_vault_and_prefers_url_match() {
        let items = vec![
            sample_item("1", "GitHub Personal", "v_priv", "Private", &["https://github.com/login"]),
            sample_item("2", "GitHub Already", "v_agent", "Hermes Agent", &["https://github.com"]),
            sample_item("3", "Evil GitHub", "v_priv", "Private", &["https://evilgithub.com"]),
        ];
        let matched = match_login_items(&items, "github.com", None, None, Some("v_agent"));
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].id, "1");
    }

    #[test]
    fn sanitize_strips_notes_and_custom_fields_keeps_auth_and_otp() {
        let raw = json!({
            "id": "abc",
            "title": "GitHub",
            "category": "LOGIN",
            "vault": {"id": "v_priv", "name": "Private"},
            "urls": [{"primary": true, "href": "https://github.com/login"}],
            "fields": [
                {"id": "username", "type": "STRING", "purpose": "USERNAME", "label": "username", "value": "alice"},
                {"id": "password", "type": "CONCEALED", "purpose": "PASSWORD", "label": "password", "value": "s3cr3t"},
                {"id": "otp_1", "type": "OTP", "label": "one-time password", "value": "otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP"},
                {"id": "notesPlain", "type": "STRING", "purpose": "NOTES", "label": "notesPlain", "value": "RECOVERY CODES: 1111-2222"},
                {"id": "custom1", "type": "CONCEALED", "label": "PIN", "value": "9999"}
            ]
        });
        let (clean, has_totp) = sanitize_login_for_import(&raw).unwrap();
        assert!(has_totp);
        let serialized = clean.to_string();
        assert!(serialized.contains("alice"));
        assert!(serialized.contains("s3cr3t"));
        assert!(serialized.contains("otpauth://"));
        assert!(!serialized.contains("RECOVERY CODES"));
        assert!(!serialized.contains("9999"));
        assert!(clean.get("vault").is_none());
        assert!(clean.get("id").is_none());
    }

    #[test]
    fn sanitize_rejects_non_login() {
        let raw = json!({
            "title": "My Card",
            "category": "CREDIT_CARD",
            "fields": []
        });
        assert!(sanitize_login_for_import(&raw).is_err());
    }
}

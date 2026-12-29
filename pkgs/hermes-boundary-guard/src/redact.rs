use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

struct RedactRule {
    re: Regex,
    replacement: &'static str,
}

static REDACT_RULES: LazyLock<Vec<RedactRule>> = LazyLock::new(|| {
    vec![
        // Authorization Bearer tokens
        RedactRule {
            re: Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]+").unwrap(),
            replacement: "Bearer [REDACTED]",
        },
        // JWTs
        RedactRule {
            re: Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}").unwrap(),
            replacement: "[REDACTED_JWT]",
        },
        // Well-known secret prefixes
        RedactRule {
            re: Regex::new(r"\bsk-[A-Za-z0-9_-]{8,}").unwrap(),
            replacement: "sk-[REDACTED]",
        },
        RedactRule {
            re: Regex::new(r"\bops_[A-Za-z0-9_-]{8,}").unwrap(),
            replacement: "ops_[REDACTED]",
        },
        RedactRule {
            re: Regex::new(r"\bAIza[A-Za-z0-9_-]{8,}").unwrap(),
            replacement: "AIza[REDACTED]",
        },
        RedactRule {
            re: Regex::new(r"\bghp_[A-Za-z0-9]{8,}").unwrap(),
            replacement: "ghp_[REDACTED]",
        },
        RedactRule {
            re: Regex::new(r"\bgho_[A-Za-z0-9]{8,}").unwrap(),
            replacement: "gho_[REDACTED]",
        },
        RedactRule {
            re: Regex::new(r"\bgithub_pat_[A-Za-z0-9_]{8,}").unwrap(),
            replacement: "github_pat_[REDACTED]",
        },
        RedactRule {
            re: Regex::new(r"\bxox[baprs]-[A-Za-z0-9-]{8,}").unwrap(),
            replacement: "[REDACTED_TOKEN]",
        },
        // Generic secret assignments like password="...", api_key: ...
        RedactRule {
            re: Regex::new(
                r#"(?i)\b(password|passwd|secret|api[_-]?key|access[_-]?token|auth[_-]?token|session[_-]?id)\b(\s*[:=]\s*)(?:'[^']{4,}'|"[^"]{4,}"|[^\s,;)]{6,})"#,
            )
            .unwrap(),
            replacement: "$1$2[REDACTED]",
        },
        // Standalone very long opaque tokens (no slashes, avoids redacting URL paths)
        RedactRule {
            re: Regex::new(r"\b[A-Za-z0-9_-]{48,}\b").unwrap(),
            replacement: "[REDACTED_LONG_TOKEN]",
        },
    ]
});

/// Redact secret-like tokens from text.
pub fn redact_text(input: &str) -> String {
    let mut out = input.to_string();
    for rule in REDACT_RULES.iter() {
        out = rule.re.replace_all(&out, rule.replacement).into_owned();
    }
    out
}

/// Redact and truncate text to at most `max_chars` Unicode scalar values.
pub fn redact_and_truncate(input: &str, max_chars: usize) -> String {
    let redacted = redact_text(input);
    let count = redacted.chars().count();
    if count <= max_chars {
        return redacted;
    }
    const SUFFIX: &str = "...[truncated]";
    let suffix_len = SUFFIX.chars().count();
    if max_chars <= suffix_len {
        return redacted.chars().take(max_chars).collect();
    }
    let keep = max_chars - suffix_len;
    let mut s: String = redacted.chars().take(keep).collect();
    s.push_str(SUFFIX);
    s
}

/// Recursively redact all string values inside a JSON value.
pub fn redact_json_value(value: &Value) -> Value {
    match value {
        Value::String(s) => Value::String(redact_text(s)),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_json_value).collect()),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k.clone(), redact_json_value(v));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_common_secret_prefixes_and_bearer() {
        let s = "hdr='Bearer abc.def.ghi' k1=sk-1234567890abcdef k2=ops_abcdef123456 k3=AIzaSyABCDEFGH123 k4=ghp_1234567890ab";
        let r = redact_text(s);
        assert!(!r.contains("abc.def.ghi"));
        assert!(!r.contains("1234567890abcdef"));
        assert!(!r.contains("ops_abcdef123456"));
        assert!(!r.contains("AIzaSyABCDEFGH123"));
        assert!(!r.contains("ghp_1234567890ab"));
        assert!(r.contains("Bearer [REDACTED]"));
        assert!(r.contains("sk-[REDACTED]"));
        assert!(r.contains("ops_[REDACTED]"));
        assert!(r.contains("AIza[REDACTED]"));
        assert!(r.contains("ghp_[REDACTED]"));
    }

    #[test]
    fn truncates_safely_on_char_boundaries() {
        let s = "é".repeat(2000);
        let r = redact_and_truncate(&s, 1500);
        assert_eq!(r.chars().count(), 1500);
        assert!(r.ends_with("...[truncated]"));
    }

    #[test]
    fn redacts_nested_json_fields() {
        let v = serde_json::json!({
            "tool_name": "browser_exec",
            "verdict": "escalate",
            "reason": "Authorization: Bearer supersecret123 sk-proj-9876543210",
            "conversation_id": "conv-1"
        });
        let r = redact_json_value(&v);
        let reason = r["reason"].as_str().unwrap();
        assert!(!reason.contains("supersecret123"));
        assert!(!reason.contains("9876543210"));
    }
}

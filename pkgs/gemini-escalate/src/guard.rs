use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::OnceLock;

pub const MAX_TOTAL_CHARS: usize = 60_000;
pub const TOOL_NAME: &str = "escalate_to_gemini";

#[derive(Debug, Deserialize)]
pub struct GuardInput {
    #[serde(default)]
    pub prompt: Value,
    #[serde(default)]
    pub context: Value,
    #[serde(default)]
    pub contains_private_data: Value,
    #[serde(default)]
    pub likely_censored: Value,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GuardResult {
    pub allowed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl GuardResult {
    fn deny(reason: impl Into<String>) -> Self {
        Self {
            allowed: false,
            prompt: None,
            context: None,
            error: Some(reason.into()),
        }
    }
}

fn secret_patterns() -> &'static [(&'static str, Regex)] {
    static PATTERNS: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        vec![
            (
                "private key block",
                Regex::new(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----").expect("valid regex"),
            ),
            (
                "API key or token",
                Regex::new(
                    r"\b(?:sk-[A-Za-z0-9_-]{20,}|AIza[0-9A-Za-z_-]{30,}|gh[pousr]_[A-Za-z0-9_]{30,}|xox[baprs]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16})\b",
                )
                .expect("valid regex"),
            ),
            (
                "bearer authorization header",
                Regex::new(r"(?i)\bauthorization\s*:\s*bearer\s+[A-Za-z0-9._-]{20,}")
                    .expect("valid regex"),
            ),
            (
                "sensitive local credential or message path",
                Regex::new(
                    r"(?i)(?:auth\.json|local\.key|beeper-read\.json|chat\.db|\.hermes/credentials|\.ssh/id_[a-z0-9_]+)",
                )
                .expect("valid regex"),
            ),
        ]
    })
}

pub fn scan_sensitive(text: &str) -> Option<&'static str> {
    secret_patterns()
        .iter()
        .find(|(_, re)| re.is_match(text))
        .map(|(label, _)| *label)
}

fn value_as_trimmed_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string().trim().to_string(),
    }
}

pub fn check(input: &GuardInput) -> GuardResult {
    if input.contains_private_data.as_bool() != Some(false) {
        return GuardResult::deny("Refused: contains_private_data must be explicitly false.");
    }
    if input.likely_censored.as_bool() != Some(false) {
        return GuardResult::deny("Refused: likely_censored must be explicitly false.");
    }

    let prompt = value_as_trimmed_string(&input.prompt);
    let context = value_as_trimmed_string(&input.context);

    if prompt.is_empty() {
        return GuardResult::deny("Refused: prompt is empty.");
    }
    if prompt.chars().count() + context.chars().count() > MAX_TOTAL_CHARS {
        return GuardResult::deny(format!(
            "Refused: payload exceeds {MAX_TOTAL_CHARS} chars; distill the core problem first."
        ));
    }

    let combined = format!("{prompt}\n{context}");
    if let Some(hit) = scan_sensitive(&combined) {
        return GuardResult::deny(format!(
            "Blocked locally before cloud egress: detected {hit}."
        ));
    }

    GuardResult {
        allowed: true,
        prompt: Some(prompt),
        context: if context.is_empty() {
            None
        } else {
            Some(context)
        },
        error: None,
    }
}

#[derive(Debug, Deserialize)]
pub struct RouteInput {
    #[serde(default)]
    pub target: Value,
    #[serde(default)]
    pub goal: Value,
    #[serde(default)]
    pub context: Value,
    #[serde(default)]
    pub contains_private_data: Value,
    #[serde(default)]
    pub likely_censored: Value,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RouteVerdict {
    pub allowed: bool,
    pub route: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn check_route(input: &RouteInput) -> RouteVerdict {
    let target = match &input.target {
        Value::Null => "local".to_string(),
        Value::String(s) if s.trim().is_empty() => "local".to_string(),
        Value::String(s) => s.trim().to_ascii_lowercase(),
        other => other.to_string(),
    };

    match target.as_str() {
        "local" => RouteVerdict {
            allowed: true,
            route: json!({}),
            error: None,
        },
        "helium_public_safe" => {
            let guard_res = check(&GuardInput {
                prompt: input.goal.clone(),
                context: input.context.clone(),
                contains_private_data: json!(false),
                likely_censored: json!(false),
            });
            if guard_res.allowed {
                RouteVerdict {
                    allowed: true,
                    route: json!({
                        "profile": "helium",
                        "label": "Helium (Gemini Helium High)"
                    }),
                    error: None,
                }
            } else {
                RouteVerdict {
                    allowed: false,
                    route: json!({}),
                    error: guard_res.error.map(|e| {
                        format!("{e} Re-run this task with target=\"local\" instead.")
                    }),
                }
            }
        }
        "helium" => {
            let guard_res = check(&GuardInput {
                prompt: input.goal.clone(),
                context: input.context.clone(),
                contains_private_data: input.contains_private_data.clone(),
                likely_censored: input.likely_censored.clone(),
            });
            if guard_res.allowed {
                RouteVerdict {
                    allowed: true,
                    route: json!({
                        "profile": "helium",
                        "label": "Helium (Gemini Helium High)"
                    }),
                    error: None,
                }
            } else {
                RouteVerdict {
                    allowed: false,
                    route: json!({}),
                    error: guard_res.error.map(|e| {
                        format!("{e} Re-run this task with target=\"local\" instead.")
                    }),
                }
            }
        }
        other => RouteVerdict {
            allowed: false,
            route: json!({}),
            error: Some(format!(
                "Unknown delegation target '{other}'. Use \"local\" or \"helium_public_safe\"."
            )),
        },
    }
}

pub fn route_task_parameters() -> Value {
    json!({
        "target": {
            "type": "string",
            "enum": ["local", "helium_public_safe"],
            "description": "Agent to run this task: 'local' (default, keeps task on local uncensored glimmer) or 'helium_public_safe' (full Gemini Helium High agent with tools and skills — choose ONLY if goal and context contain NO private data/credentials and are NOT likely to be censored)."
        }
    })
}

pub fn route_description() -> &'static str {
    "Set target='helium_public_safe' to delegate a hard, non-private, non-censored task to the full `helium` agent (Gemini Helium High with tools and skills); you may also pass output_schema for a validated structured JSON response. Keep target='local' (default) for private, sensitive, or uncensored tasks."
}

pub fn tool_schema() -> Value {
    json!({
        "name": TOOL_NAME,
        "description": "Escalate a hard, self-contained reasoning task (architecture, math, complex debugging, algorithm design, verification, public technical analysis) to Gemini Helium (high reasoning). ONLY use this when BOTH hold: (1) the prompt and context contain NO private personal data, raw messages, emails, credentials, or sensitive local identifiers, AND (2) the request would NOT be censored or refused by a cloud model. Otherwise solve it locally with your main model.",
        "parameters": {
            "type": "object",
            "properties": {
                "prompt": {
                    "type": "string",
                    "description": "Self-contained question or problem to solve. Strip all private data, names, account IDs, raw message/email bodies, and secrets before calling."
                },
                "context": {
                    "type": "string",
                    "description": "Optional sanitized technical context (minimal repro, abstract schema, stack trace with secrets/paths redacted)."
                },
                "contains_private_data": {
                    "type": "boolean",
                    "description": "Explicit attestation: true if any part of prompt/context includes private personal data, raw communications, or credentials (call will be refused). Must be false to escalate."
                },
                "likely_censored": {
                    "type": "boolean",
                    "description": "Explicit attestation: true if the topic is sensitive, taboo, piracy-related, offensive-security, or otherwise likely to be refused by Gemini (call will be refused). Must be false to escalate."
                },
                "reason": {
                    "type": "string",
                    "description": "Brief note on why higher reasoning depth is needed."
                }
            },
            "required": ["prompt", "contains_private_data", "likely_censored"],
            "additionalProperties": false
        }
    })
}

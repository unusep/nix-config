use gemini_escalate::guard::{self, GuardInput, MAX_TOTAL_CHARS};
use serde_json::json;

fn run(val: serde_json::Value) -> guard::GuardResult {
    let input: GuardInput = serde_json::from_value(val).expect("valid GuardInput");
    guard::check(&input)
}

#[test]
fn attestation_and_bounds_gates() {
    let cases = vec![
        (
            "private=true",
            json!({"prompt": "solve x+1=2", "contains_private_data": true, "likely_censored": false}),
            "contains_private_data",
        ),
        (
            "censored=true",
            json!({"prompt": "solve x+1=2", "contains_private_data": false, "likely_censored": true}),
            "likely_censored",
        ),
        (
            "private missing",
            json!({"prompt": "solve x+1=2", "likely_censored": false}),
            "contains_private_data",
        ),
        (
            "private string false",
            json!({"prompt": "solve x+1=2", "contains_private_data": "false", "likely_censored": false}),
            "contains_private_data",
        ),
        (
            "empty prompt",
            json!({"prompt": "   ", "contains_private_data": false, "likely_censored": false}),
            "empty",
        ),
        (
            "oversized",
            json!({"prompt": "a".repeat(MAX_TOTAL_CHARS + 1), "contains_private_data": false, "likely_censored": false}),
            "exceeds",
        ),
    ];

    for (name, val, substr) in cases {
        let res = run(val);
        assert!(!res.allowed, "{name} should be denied");
        let err = res.error.unwrap_or_default().to_lowercase();
        assert!(
            err.contains(&substr.to_lowercase()),
            "{name}: expected {substr} in {err}"
        );
    }
}

#[test]
fn secret_and_credential_path_blocks() {
    let cases = vec![
        ("openai key", "debug sk-abcdefghijklmnopqrstuvwxyz012345", "", "api key"),
        ("google key", "AIzaSyD1234567890abcdefghijklmnopqrstuvwx", "", "api key"),
        ("github token", "ghp_1234567890abcdefghijklmnopqrstuvwxyz", "", "api key"),
        ("aws key", "AKIAIOSFODNN7EXAMPLE", "", "api key"),
        ("private key", "-----BEGIN OPENSSH PRIVATE KEY-----\nabc", "", "private key"),
        ("bearer", "Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.abc", "", "bearer"),
        ("auth.json", "check ~/.hermes/auth.json", "", "credential"),
        ("beeper-read.json", "parse beeper-read.json", "", "credential"),
        ("chat.db", "query ~/Library/Messages/chat.db", "", "credential"),
        ("local.key in context", "why fail?", "cat local.key", "credential"),
        ("ssh key path", "inspect ~/.ssh/id_ed25519", "", "credential"),
    ];

    for (name, prompt, context, substr) in cases {
        let res = run(json!({
            "prompt": prompt,
            "context": context,
            "contains_private_data": false,
            "likely_censored": false,
        }));
        assert!(!res.allowed, "{name} should be blocked");
        let err = res.error.unwrap_or_default().to_lowercase();
        assert!(err.contains(substr), "{name}: expected {substr} in {err}");
    }
}

#[test]
fn clean_prompts_allowed_without_false_positives() {
    let prompts = vec![
        "Compute 7^100 mod 13",
        "Why does Python mangle __private methods on subclasses?",
        "Write a derangement algorithm for a secret Santa draw.",
        "Compare JWT rotation vs opaque sessions in auth middleware.",
    ];
    for prompt in prompts {
        let res = run(json!({
            "prompt": prompt,
            "contains_private_data": false,
            "likely_censored": false,
        }));
        assert!(res.allowed, "{prompt:?} should be allowed: {:?}", res.error);
        assert_eq!(res.prompt.as_deref(), Some(prompt));
    }
}

#[test]
fn route_gates_local_and_helium() {
    let local_default = guard::check_route(
        &serde_json::from_value(json!({"goal": "do anything"})).expect("valid"),
    );
    assert!(local_default.allowed);
    assert_eq!(local_default.route, json!({}));

    let local_explicit = guard::check_route(
        &serde_json::from_value(json!({"target": "local", "goal": "read auth.json"})).expect("valid"),
    );
    assert!(local_explicit.allowed);
    assert_eq!(local_explicit.route, json!({}));

    let helium_ok = guard::check_route(
        &serde_json::from_value(json!({
            "target": "helium",
            "goal": "Debug this sanitized Rust borrow checker error and run cargo test",
            "contains_private_data": false,
            "likely_censored": false
        }))
        .expect("valid"),
    );
    assert!(helium_ok.allowed);
    assert_eq!(helium_ok.route["profile"], "helium");

    let helium_private = guard::check_route(
        &serde_json::from_value(json!({
            "target": "helium",
            "goal": "Summarize my iMessages",
            "contains_private_data": true,
            "likely_censored": false
        }))
        .expect("valid"),
    );
    assert!(!helium_private.allowed);
    assert!(helium_private.error.unwrap().contains("target=\"local\""));

    let helium_secret = guard::check_route(
        &serde_json::from_value(json!({
            "target": "helium",
            "goal": "Inspect auth.json",
            "contains_private_data": false,
            "likely_censored": false
        }))
        .expect("valid"),
    );
    assert!(!helium_secret.allowed);

    let unknown_target = guard::check_route(
        &serde_json::from_value(json!({"target": "mars", "goal": "hi"})).expect("valid"),
    );
    assert!(!unknown_target.allowed);

    let safe_enum_ok = guard::check_route(
        &serde_json::from_value(json!({
            "target": "helium_public_safe",
            "goal": "Run cargo test on sanitized code"
        }))
        .expect("valid"),
    );
    assert!(safe_enum_ok.allowed);
    assert_eq!(safe_enum_ok.route["profile"], "helium");

    let safe_enum_secret = guard::check_route(
        &serde_json::from_value(json!({
            "target": "helium_public_safe",
            "goal": "Inspect ~/.hermes/auth.json"
        }))
        .expect("valid"),
    );
    assert!(!safe_enum_secret.allowed);
}

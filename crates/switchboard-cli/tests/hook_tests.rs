use std::path::Path;

use serde_json::Value;
use switchboard_cli::hook::{execute_hook, HookOptions, FAIL_OPEN_JSON};
use switchboard_core::{RouteRequest, TurnKind};

#[tokio::test]
async fn swb_hook_fails_open_when_tcp_daemon_unreachable() {
    let req = RouteRequest {
        session_id: "s-hook".to_string(),
        provider: "gemini".to_string(),
        turn_kind: TurnKind::UserTurn,
        task_text: "Fix typo".to_string(),
        user_pin: None,
        retry_count: 0,
        provider_unavailable: false,
    };

    let output = execute_hook(HookOptions {
        socket: None,
        url: "http://127.0.0.1:1",
        token: "dev",
        request: &req,
    })
    .await;

    assert_eq!(output, FAIL_OPEN_JSON);
    let parsed: Value = serde_json::from_str(&output).unwrap();
    assert!(parsed["model"].is_null());
    assert_eq!(parsed["abstained"], true);
    assert_eq!(parsed["reason"], "daemon_unreachable");
}

#[tokio::test]
async fn swb_hook_fails_open_when_unix_socket_missing() {
    let req = RouteRequest {
        session_id: "s-hook-uds".to_string(),
        provider: "codex".to_string(),
        turn_kind: TurnKind::ToolContinuation,
        task_text: "".to_string(),
        user_pin: None,
        retry_count: 0,
        provider_unavailable: false,
    };

    let output = execute_hook(HookOptions {
        socket: Some(Path::new("/tmp/nonexistent-switchboard-test.sock")),
        url: "http://127.0.0.1:4720",
        token: "dev",
        request: &req,
    })
    .await;

    assert_eq!(output, FAIL_OPEN_JSON);
}

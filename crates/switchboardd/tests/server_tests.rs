use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use switchboard_core::router::DEFAULT_CONFIDENCE_THRESHOLD;
use switchboard_core::Router as CoreRouter;
use switchboard_laya::{HttpLayaClient, LayaClientConfig, MockClassifier, PreRouterStripper};
use switchboard_providers::{ClaudeConfig, CodexConfig, GeminiConfig, ProviderRegistry};
use switchboard_store::Store;
use switchboardd::config::{LayaMode, SwitchboardConfig};
use switchboardd::server::{build_router, AppState};
use tower::ServiceExt;

fn test_state() -> (Arc<AppState>, Arc<Store>) {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let classifier = Arc::new(MockClassifier::heuristic());
    let router = Arc::new(CoreRouter::new(classifier, DEFAULT_CONFIDENCE_THRESHOLD));
    let codex_cfg = CodexConfig {
        fallback_provider: Some("gemini".to_string()),
        ..CodexConfig::default()
    };
    let providers = Arc::new(ProviderRegistry::from_configs(
        GeminiConfig::default(),
        codex_cfg,
        ClaudeConfig::default(),
    ));
    let state = Arc::new(AppState {
        router,
        store: store.clone(),
        providers,
        bearer_token: "secret-token".to_string(),
        shadow_mode: true,
    });
    (state, store)
}

#[tokio::test]
async fn health_and_route_endpoint_with_bearer_auth() {
    let (state, store) = test_state();
    let app = build_router(state);

    // 1. Health check
    let health_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
    let body_bytes = to_bytes(health_resp.into_body(), 1024 * 1024).await.unwrap();
    let health_json: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(health_json["status"], "ok");
    assert_eq!(health_json["shadow_mode"], true);

    // 2. Unauthorized without bearer token
    let unauth_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/route")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "session_id": "s1",
                        "provider": "gemini",
                        "turn_kind": "user_turn",
                        "task_text": "Refactor retry loop",
                        "user_pin": null,
                        "retry_count": 0
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_resp.status(), StatusCode::UNAUTHORIZED);

    // 3. Authorized POST /v1/route
    let route_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/route")
                .header("content-type", "application/json")
                .header("authorization", "Bearer secret-token")
                .body(Body::from(
                    json!({
                        "session_id": "s1",
                        "provider": "gemini",
                        "turn_kind": "user_turn",
                        "task_text": "Refactor retry loop",
                        "user_pin": null,
                        "retry_count": 0
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(route_resp.status(), StatusCode::OK);
    let body_bytes = to_bytes(route_resp.into_body(), 1024 * 1024).await.unwrap();
    let route_json: Value = serde_json::from_slice(&body_bytes).unwrap();

    assert_eq!(route_json["model"], "gemini-2.5-pro");
    assert_eq!(route_json["tier"], "deep");
    assert_eq!(route_json["effort"], "high");
    assert_eq!(route_json["shadow_mode"], true);
    assert_eq!(route_json["abstained"], false);

    // Verify decision was persisted
    let decisions = store.tail_decisions(5).unwrap();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].chosen_model, "gemini-2.5-pro");
}

#[tokio::test]
async fn http_laya_failure_abstains_cleanly_in_switchboardd() {
    let store = Arc::new(Store::open_in_memory().unwrap());
    let classifier = Arc::new(HttpLayaClient::new(
        LayaClientConfig {
            endpoint_url: "http://127.0.0.1:1".to_string(),
            timeout_ms: 50,
            ..LayaClientConfig::default()
        },
        PreRouterStripper::default(),
    ));
    let router = Arc::new(CoreRouter::new(classifier, DEFAULT_CONFIDENCE_THRESHOLD));
    let state = Arc::new(AppState {
        router,
        store,
        providers: Arc::new(ProviderRegistry::with_defaults()),
        bearer_token: "secret-token".to_string(),
        shadow_mode: true,
    });
    let app = build_router(state);

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/route")
                .header("content-type", "application/json")
                .header("authorization", "Bearer secret-token")
                .body(Body::from(
                    json!({
                        "session_id": "s-fallback",
                        "provider": "gemini",
                        "turn_kind": "user_turn",
                        "task_text": "Refactor retry loop",
                        "user_pin": null,
                        "retry_count": 0
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let route_json: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(route_json["tier"], "balanced");
    assert_eq!(route_json["effort"], "medium");
    assert_eq!(route_json["abstained"], true);
    assert_eq!(route_json["reason"], "abstention_fallback");
}

#[test]
fn switchboard_toml_config_parses_defaults_and_overrides() {
    let toml_str = r#"
shadow_mode = true

[laya]
mode = "http"
url = "http://127.0.0.1:8088"
timeout_ms = 250
temperature = 1.2
min_confidence = 0.65
min_margin = 0.20

[providers.gemini]
fast_model = "gemini-2.5-flash-lite"
balanced_model = "gemini-2.5-flash"
deep_model = "gemini-2.5-pro"
"#;

    let cfg = SwitchboardConfig::from_toml_str(toml_str).unwrap();
    assert!(cfg.shadow_mode);
    assert_eq!(cfg.laya.mode, LayaMode::Http);
    assert_eq!(cfg.laya.timeout_ms, 250);
    assert_eq!(cfg.laya.temperature, 1.2);
    assert_eq!(cfg.providers.gemini.deep_model, "gemini-2.5-pro");
}

#[tokio::test]
async fn provider_unavailable_triggers_fallback_and_logs_chosen_provider() {
    let (state, store) = test_state();
    let app = build_router(state);

    let resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/route")
                .header("content-type", "application/json")
                .header("authorization", "Bearer secret-token")
                .body(Body::from(
                    json!({
                        "session_id": "s-fb",
                        "provider": "codex",
                        "turn_kind": "user_turn",
                        "task_text": "Refactor retry loop",
                        "user_pin": null,
                        "retry_count": 0,
                        "provider_unavailable": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let route_json: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(route_json["provider"], "gemini");
    assert_eq!(route_json["model"], "gemini-2.5-pro");

    let decisions = store.tail_decisions(5).unwrap();
    assert_eq!(decisions[0].provider, "codex");
    assert_eq!(decisions[0].chosen_provider, "gemini");
}

#[tokio::test]
async fn pin_endpoint_pins_session_for_subsequent_route_calls() {
    let (state, _store) = test_state();
    let app = build_router(state);

    let pin_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/pin")
                .header("content-type", "application/json")
                .header("authorization", "Bearer secret-token")
                .body(Body::from(
                    json!({
                        "session_id": "s-http-pin",
                        "model": "gpt-5.3-codex",
                        "effort": "high"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pin_resp.status(), StatusCode::OK);

    let route_resp = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/route")
                .header("content-type", "application/json")
                .header("authorization", "Bearer secret-token")
                .body(Body::from(
                    json!({
                        "session_id": "s-http-pin",
                        "provider": "codex",
                        "turn_kind": "user_turn",
                        "task_text": "Fix typo",
                        "user_pin": null,
                        "retry_count": 0
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(route_resp.status(), StatusCode::OK);
    let body_bytes = to_bytes(route_resp.into_body(), 1024 * 1024).await.unwrap();
    let route_json: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(route_json["model"], "gpt-5.3-codex");
    assert_eq!(route_json["reason"], "session_pin");
}

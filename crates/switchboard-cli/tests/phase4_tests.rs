use std::sync::Arc;

use switchboard_cli::doctor::{run_doctor, DoctorOptions};
use switchboard_cli::init::run_init;
use switchboard_cli::stats::{compute_stats, parse_since_ms};
use switchboard_core::router::DEFAULT_CONFIDENCE_THRESHOLD;
use switchboard_core::{Effort, RouteRequest, Router, TurnKind};
use switchboard_laya::MockClassifier;
use switchboard_store::{DecisionRecord, Store};
use tempfile::tempdir;

#[test]
fn swb_init_creates_valid_config_and_respects_force_flag() {
    let dir = tempdir().unwrap();
    let base = dir.path().join(".switchboard");

    let first = run_init(&base, false).unwrap();
    assert!(first.config_written);
    assert!(first.token_written);
    assert!(first.db_path.exists());

    let cfg_path = base.join("config.toml");
    let orig_cfg = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(orig_cfg.contains("shadow_mode = true"));

    // Modify config.toml and re-run without --force: must not overwrite.
    std::fs::write(&cfg_path, "# custom\nshadow_mode = true\n").unwrap();
    let second = run_init(&base, false).unwrap();
    assert!(!second.config_written);
    assert!(!second.token_written);
    assert!(std::fs::read_to_string(&cfg_path)
        .unwrap()
        .starts_with("# custom"));

    // Re-run with --force: must overwrite.
    let third = run_init(&base, true).unwrap();
    assert!(third.config_written);
    assert!(third.token_written);
}

#[tokio::test]
async fn swb_pin_and_unpin_updates_sessions_and_router_returns_pinned_model() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("switchboard.db");
    let store = Store::open(&db_path).unwrap();

    store
        .pin_session("s-pin", "gpt-5.3-codex", Effort::High, 1000)
        .unwrap();
    let sticky = store.get_session("s-pin").unwrap().unwrap();
    assert_eq!(sticky.pinned_by_user.as_deref(), Some("gpt-5.3-codex"));

    let router = Router::new(
        Arc::new(MockClassifier::heuristic()),
        DEFAULT_CONFIDENCE_THRESHOLD,
    );
    let req = RouteRequest {
        session_id: "s-pin".to_string(),
        provider: "codex".to_string(),
        turn_kind: TurnKind::UserTurn,
        task_text: "Fix typo".to_string(),
        user_pin: None,
        retry_count: 0,
        provider_unavailable: false,
    };

    let decision = router.route(&req, Some(&sticky)).await.unwrap();
    assert_eq!(decision.pinned_model.as_deref(), Some("gpt-5.3-codex"));
    assert_eq!(decision.reason, "session_pin");
    assert!(!decision.laya_invoked);

    // Unpin clears pinned_by_user and resumes normal classification.
    store.unpin_session("s-pin", 2000).unwrap();
    let unpinned = store.get_session("s-pin").unwrap().unwrap();
    assert!(unpinned.pinned_by_user.is_none());
}

#[test]
fn swb_stats_computes_accurate_aggregates_from_seeded_rows() {
    let store = Store::open_in_memory().unwrap();
    let base_ts = 1_700_000_000_000_i64;

    let rows = [
        ("fast", false, false, "gemini", "gemini", 10),
        ("balanced", true, false, "codex", "gemini", 20),
        ("deep", false, true, "gemini", "gemini", 50),
        ("deep", false, false, "claude", "claude", 100),
    ];

    for (idx, (tier, abstained, escalated, req_p, chosen_p, lat)) in rows.iter().enumerate() {
        store
            .insert_decision(&DecisionRecord {
                id: None,
                session_id: format!("s{idx}"),
                provider: (*req_p).to_string(),
                turn_kind: "user_turn".to_string(),
                prompt_hash: "abc".to_string(),
                laya_tier: Some((*tier).to_string()),
                laya_confidence: Some(0.8),
                abstained: *abstained,
                chosen_provider: (*chosen_p).to_string(),
                chosen_tier: (*tier).to_string(),
                chosen_effort: "medium".to_string(),
                chosen_model: "m".to_string(),
                escalated: *escalated,
                shadow_mode: true,
                latency_ms: *lat,
                outcome_ok: None,
                reason: "test".to_string(),
                created_at_ms: base_ts + idx as i64,
            })
            .unwrap();
    }

    let since_ms = parse_since_ms("24h", base_ts + 1000).unwrap();
    let fetched = store.decisions_since(since_ms).unwrap();
    let stats = compute_stats(&fetched);

    assert_eq!(stats.total_turns, 4);
    assert!((stats.abstention_rate - 0.25).abs() < 1e-9);
    assert!((stats.escalation_rate - 0.25).abs() < 1e-9);
    assert!((stats.fallback_rate - 0.25).abs() < 1e-9);
    assert_eq!(stats.fast_count, 1);
    assert_eq!(stats.balanced_count, 1);
    assert_eq!(stats.deep_count, 2);
    assert_eq!(stats.p95_latency_ms, 100);
}

#[tokio::test]
async fn swb_doctor_catches_unreachable_laya_url_cleanly() {
    let dir = tempdir().unwrap();
    let base = dir.path().join(".switchboard");
    run_init(&base, false).unwrap();

    // Configure laya.mode = "http" pointing to an unreachable port.
    let cfg_path = base.join("config.toml");
    let db_path = base.join("switchboard.db");
    std::fs::write(
        &cfg_path,
        format!(
            "shadow_mode = true\ndb = \"{}\"\n\n[laya]\nmode = \"http\"\nurl = \"http://127.0.0.1:1\"\n",
            db_path.display()
        ),
    )
    .unwrap();

    let report = run_doctor(DoctorOptions {
        config_path: cfg_path,
        token_path: base.join("token"),
        db_path,
        daemon_url: "http://127.0.0.1:1".to_string(),
    })
    .await;

    assert!(report.has_critical_failure());
    let laya_check = report
        .checks
        .iter()
        .find(|c| c.name == "laya_endpoint")
        .unwrap();
    assert!(!laya_check.ok);
    assert!(laya_check.critical);
}

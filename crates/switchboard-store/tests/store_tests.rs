use switchboard_core::{Effort, SessionState, Tier};
use switchboard_store::{hash_prompt, DecisionRecord, Store};
use tempfile::tempdir;

#[test]
fn sqlite_wal_and_round_trip_persistence() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("switchboard.db");
    let store = Store::open(&db_path).unwrap();

    assert_eq!(store.journal_mode().unwrap().to_lowercase(), "wal");

    // Session round-trip
    assert!(store.get_session("s1").unwrap().is_none());
    let state = SessionState {
        session_id: "s1".to_string(),
        sticky_tier: Tier::Balanced,
        sticky_effort: Effort::Medium,
        pinned_by_user: None,
        updated_at_ms: 1_700_000_000_000,
    };
    store.upsert_session(&state, "gemini").unwrap();

    let loaded = store.get_session("s1").unwrap().expect("session exists");
    assert_eq!(loaded, state);

    // Decision round-trip
    let prompt_hash = hash_prompt("Refactor retry loop");
    assert_eq!(prompt_hash.len(), 64);

    let record = DecisionRecord {
        id: None,
        session_id: "s1".to_string(),
        provider: "gemini".to_string(),
        turn_kind: "user_turn".to_string(),
        prompt_hash: prompt_hash.clone(),
        laya_tier: Some("deep".to_string()),
        laya_confidence: Some(0.84),
        abstained: false,
        chosen_provider: "gemini".to_string(),
        chosen_tier: "deep".to_string(),
        chosen_effort: "high".to_string(),
        chosen_model: "gemini-2.5-pro".to_string(),
        escalated: true,
        shadow_mode: true,
        latency_ms: 4,
        outcome_ok: Some(true),
        reason: "error_retry_escalation".to_string(),
        created_at_ms: 1_700_000_000_123,
    };
    let row_id = store.insert_decision(&record).unwrap();
    assert!(row_id > 0);

    let tail = store.tail_decisions(10).unwrap();
    assert_eq!(tail.len(), 1);
    assert_eq!(tail[0].prompt_hash, prompt_hash);
    assert_eq!(tail[0].chosen_provider, "gemini");
    assert_eq!(tail[0].chosen_model, "gemini-2.5-pro");
    assert!(tail[0].escalated);
    assert!(tail[0].shadow_mode);
    assert_eq!(tail[0].outcome_ok, Some(true));
}

#[test]
fn sqlite_migrates_phase2_schema_to_add_chosen_provider() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("legacy_phase2.db");

    // Create a Phase 2 route_decisions table without chosen_provider.
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "
            CREATE TABLE sessions (
                session_id TEXT PRIMARY KEY,
                provider TEXT NOT NULL,
                sticky_tier TEXT NOT NULL,
                sticky_effort TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            CREATE TABLE route_decisions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL,
                provider TEXT NOT NULL,
                turn_kind TEXT NOT NULL,
                prompt_hash TEXT NOT NULL,
                laya_tier TEXT,
                laya_confidence REAL,
                abstained INTEGER NOT NULL,
                chosen_tier TEXT NOT NULL,
                chosen_effort TEXT NOT NULL,
                chosen_model TEXT NOT NULL,
                escalated INTEGER NOT NULL,
                shadow_mode INTEGER NOT NULL,
                latency_ms INTEGER NOT NULL,
                outcome_ok INTEGER,
                reason TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            );
            INSERT INTO route_decisions (
                session_id, provider, turn_kind, prompt_hash,
                laya_tier, laya_confidence, abstained,
                chosen_tier, chosen_effort, chosen_model,
                escalated, shadow_mode, latency_ms, outcome_ok,
                reason, created_at_ms
            ) VALUES (
                's0', 'gemini', 'user_turn', 'abc',
                'fast', 0.9, 0,
                'fast', 'low', 'gemini-2.5-flash-lite',
                0, 1, 2, NULL,
                'laya_classified', 100
            );
            ",
        )
        .unwrap();
    }

    // Opening with Store must migrate cleanly and preserve existing rows.
    let store = Store::open(&db_path).unwrap();
    let tail = store.tail_decisions(10).unwrap();
    assert_eq!(tail.len(), 1);
    assert_eq!(tail[0].chosen_provider, "");
    assert_eq!(tail[0].chosen_model, "gemini-2.5-flash-lite");
}

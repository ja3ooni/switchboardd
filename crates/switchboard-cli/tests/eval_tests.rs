use std::sync::Arc;

use switchboard_cli::eval::{format_markdown_table, parse_eval_jsonl, run_eval};
use switchboard_laya::MockClassifier;

#[tokio::test]
async fn swb_eval_parses_jsonl_and_computes_metrics() {
    let jsonl = r#"
{"id":"1","task_text":"fix typo","expected_tier":"fast","turn_kind":"user_turn","session_id":"s1","retry_count":0}
{"id":"2","task_text":"Refactor retry loop architecture","expected_tier":"deep","turn_kind":"user_turn","session_id":"s2","retry_count":0}
{"id":"3","task_text":"fix typo again","expected_tier":"fast","turn_kind":"error_retry","session_id":"s1","retry_count":1}
"#;

    let rows = parse_eval_jsonl(jsonl).unwrap();
    assert_eq!(rows.len(), 3);

    let report = run_eval(&rows, Arc::new(MockClassifier::heuristic()), 0.60)
        .await
        .unwrap();
    assert_eq!(report.total_examples, 3);
    assert_eq!(report.strategies.len(), 3);

    let static_b = &report.strategies[0];
    assert_eq!(static_b.strategy, "static_balanced");
    assert_eq!(static_b.accuracy, 0.0);

    let raw = &report.strategies[1];
    assert_eq!(raw.strategy, "raw_laya");
    assert!((raw.accuracy - 1.0).abs() < 1e-9);

    let calibrated = &report.strategies[2];
    assert_eq!(calibrated.strategy, "calibrated_sticky");
    // Row 3 is an error_retry on s1 (which started Fast), so calibrated_sticky escalates to Balanced.
    assert!(calibrated.escalation_rate > 0.0);

    let table = format_markdown_table(&report);
    assert!(table.contains("| static_balanced |"));
    assert!(table.contains("| raw_laya |"));
    assert!(table.contains("| calibrated_sticky |"));
}

#[test]
fn parse_eval_jsonl_handles_pretty_printed_objects() {
    let pretty = r#"
{
  "id": "f01",
  "task_text": "Fix typo",
  "expected_tier": "fast"
}
{
  "id": "d01",
  "task_text": "Refactor architecture",
  "expected_tier": "deep"
}
"#;
    let rows = parse_eval_jsonl(pretty).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, "f01");
    assert_eq!(rows[1].id, "d01");
}

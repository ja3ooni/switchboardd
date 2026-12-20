use switchboard_core::{Classifier, Effort, Tier};
use switchboard_laya::{
    calibrate_logits, calibrate_logits_with_effort, HttpLayaClient, LayaClientConfig,
    MockClassifier, PreRouterStripper,
};

#[test]
fn stripper_removes_oversized_diffs_and_schemas_and_caps_length() {
    let stripper = PreRouterStripper::new(80, 3, 40);
    let diff = (0..6)
        .map(|i| format!("+line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let schema = r#"```json
{"type":"object","properties":{"foo":{"type":"string"},"bar":{"type":"number"}}}
```"#;
    let input = format!("Fix bug\ndiff --git a/x b/x\n{diff}\n{schema}\nExtra details beyond limit");

    let stripped = stripper.strip(&input);
    assert!(stripped.contains("Fix bug"));
    assert!(stripped.contains("[diff_stripped]"));
    assert!(stripped.contains("[tool_schema_stripped]"));
    assert!(stripped.chars().count() <= 80);
}

#[test]
fn calibrate_logits_temperature_scaling_and_margin_abstention() {
    // High margin, high confidence -> Deep, not abstained.
    let confident = calibrate_logits([0.1, 0.2, 3.0], 1.0, 0.60, 0.15);
    assert_eq!(confident.tier, Tier::Deep);
    assert!(!confident.abstained);
    assert!(confident.confidence > 0.85);

    // Close logits -> low margin -> abstained.
    let close = calibrate_logits([1.0, 1.1, 0.0], 1.0, 0.30, 0.15);
    assert!(close.abstained);

    // High temperature flattens distribution -> low confidence -> abstained.
    let hot = calibrate_logits([0.1, 0.2, 1.5], 5.0, 0.60, 0.05);
    assert!(hot.abstained);
}

#[tokio::test]
async fn mock_classifier_is_deterministic() {
    let mock = MockClassifier::heuristic();
    let out = mock.classify("Refactor retry loop").await.unwrap();
    assert_eq!(out.tier, Tier::Deep);
    assert!(!out.abstained);
}

#[test]
fn calibrate_logits_with_effort_uses_effort_logits() {
    let out = calibrate_logits_with_effort(
        [0.1, 3.0, 0.2],
        Some([0.1, 0.2, 3.5]),
        1.0,
        0.60,
        0.15,
    );
    assert_eq!(out.tier, Tier::Balanced);
    assert_eq!(out.effort, Effort::High);
    assert!(!out.abstained);
}

#[tokio::test]
async fn http_laya_client_abstains_gracefully_on_connection_error() {
    // Port 1 is unreachable / refused; HttpLayaClient must abstain cleanly.
    let client = HttpLayaClient::new(
        LayaClientConfig {
            endpoint_url: "http://127.0.0.1:1".to_string(),
            timeout_ms: 50,
            ..LayaClientConfig::default()
        },
        PreRouterStripper::default(),
    );
    let out = client.classify("Refactor retry loop").await.unwrap();
    assert_eq!(out.tier, Tier::Balanced);
    assert_eq!(out.effort, Effort::Medium);
    assert!(out.abstained);
    assert_eq!(out.confidence, 0.0);
}

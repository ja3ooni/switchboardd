use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use switchboard_core::{
    Classifier, ClassifierOutput, CoreError, Effort, RouteRequest, Router, SessionState, Tier,
    TurnKind,
};

struct CountingClassifier {
    calls: Arc<AtomicUsize>,
    output: ClassifierOutput,
}

#[async_trait]
impl Classifier for CountingClassifier {
    async fn classify(&self, _text: &str) -> Result<ClassifierOutput, CoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.output.clone())
    }
}

fn base_req(turn_kind: TurnKind) -> RouteRequest {
    RouteRequest {
        session_id: "s1".to_string(),
        provider: "gemini".to_string(),
        turn_kind,
        task_text: "Refactor retry loop".to_string(),
        user_pin: None,
        retry_count: 0,
        provider_unavailable: false,
    }
}

#[tokio::test]
async fn user_pin_overrides_without_calling_classifier() {
    let calls = Arc::new(AtomicUsize::new(0));
    let classifier = Arc::new(CountingClassifier {
        calls: calls.clone(),
        output: ClassifierOutput {
            tier: Tier::Fast,
            effort: Effort::Low,
            confidence: 0.99,
            abstained: false,
        },
    });
    let router = Router::new(classifier, 0.60);

    let mut req = base_req(TurnKind::UserTurn);
    req.user_pin = Some(Tier::Deep);

    let decision = router.route(&req, None).await.unwrap();
    assert_eq!(decision.tier, Tier::Deep);
    assert_eq!(decision.effort, Effort::High);
    assert_eq!(decision.reason, "user_pin");
    assert!(!decision.laya_invoked);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn tool_continuation_skips_classifier_and_reuses_sticky() {
    let calls = Arc::new(AtomicUsize::new(0));
    let classifier = Arc::new(CountingClassifier {
        calls: calls.clone(),
        output: ClassifierOutput {
            tier: Tier::Deep,
            effort: Effort::High,
            confidence: 0.95,
            abstained: false,
        },
    });
    let router = Router::new(classifier, 0.60);
    let sticky = SessionState {
        session_id: "s1".to_string(),
        sticky_tier: Tier::Fast,
        sticky_effort: Effort::Low,
        pinned_by_user: None,
        updated_at_ms: 1000,
    };

    let req = base_req(TurnKind::ToolContinuation);
    let decision = router.route(&req, Some(&sticky)).await.unwrap();

    assert_eq!(decision.tier, Tier::Fast);
    assert_eq!(decision.effort, Effort::Low);
    assert_eq!(decision.reason, "tool_continuation_sticky");
    assert!(!decision.laya_invoked);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn low_confidence_abstention_falls_back_to_balanced_medium() {
    let calls = Arc::new(AtomicUsize::new(0));
    let classifier = Arc::new(CountingClassifier {
        calls: calls.clone(),
        output: ClassifierOutput {
            tier: Tier::Fast,
            effort: Effort::Low,
            confidence: 0.42,
            abstained: false,
        },
    });
    let router = Router::new(classifier, 0.60);

    let req = base_req(TurnKind::UserTurn);
    let decision = router.route(&req, None).await.unwrap();

    assert_eq!(decision.tier, Tier::Balanced);
    assert_eq!(decision.effort, Effort::Medium);
    assert!(decision.abstained);
    assert_eq!(decision.reason, "abstention_fallback");
    assert!(decision.laya_invoked);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn upward_only_escalation_on_error_retry_and_no_downgrade() {
    let calls = Arc::new(AtomicUsize::new(0));
    let classifier = Arc::new(CountingClassifier {
        calls: calls.clone(),
        output: ClassifierOutput {
            tier: Tier::Fast,
            effort: Effort::Low,
            confidence: 0.90,
            abstained: false,
        },
    });
    let router = Router::new(classifier, 0.60);

    let sticky_balanced = SessionState {
        session_id: "s1".to_string(),
        sticky_tier: Tier::Balanced,
        sticky_effort: Effort::Medium,
        pinned_by_user: None,
        updated_at_ms: 1000,
    };

    // ErrorRetry from Balanced must escalate upward to Deep even if classifier suggests Fast.
    let mut retry_req = base_req(TurnKind::ErrorRetry);
    retry_req.retry_count = 1;
    let retry_decision = router
        .route(&retry_req, Some(&sticky_balanced))
        .await
        .unwrap();

    assert_eq!(retry_decision.tier, Tier::Deep);
    assert_eq!(retry_decision.effort, Effort::High);
    assert!(retry_decision.escalated);
    assert_eq!(retry_decision.reason, "error_retry_escalation");

    // Subsequent UserTurn must not downgrade from Deep back to Fast.
    let sticky_deep = SessionState {
        session_id: "s1".to_string(),
        sticky_tier: Tier::Deep,
        sticky_effort: Effort::High,
        pinned_by_user: None,
        updated_at_ms: 2000,
    };
    let user_req = base_req(TurnKind::UserTurn);
    let user_decision = router.route(&user_req, Some(&sticky_deep)).await.unwrap();

    assert_eq!(user_decision.tier, Tier::Deep);
    assert_eq!(user_decision.effort, Effort::High);
    assert!(!user_decision.escalated);
    assert_eq!(user_decision.reason, "sticky_maintained");
}

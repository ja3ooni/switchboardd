use std::sync::Arc;

use crate::traits::Classifier;
use crate::types::{CoreError, Effort, RouteDecision, RouteRequest, SessionState, Tier, TurnKind};

/// Default confidence threshold below which the router abstains to `Balanced`/`Medium`.
pub const DEFAULT_CONFIDENCE_THRESHOLD: f64 = 0.60;

/// Pure sticky-with-escalation routing state machine.
pub struct Router {
    classifier: Arc<dyn Classifier>,
    confidence_threshold: f64,
}

impl Router {
    /// Create a new `Router` with the given classifier and confidence threshold.
    pub fn new(classifier: Arc<dyn Classifier>, confidence_threshold: f64) -> Self {
        Self {
            classifier,
            confidence_threshold,
        }
    }

    /// Compute a `RouteDecision` for `req` given optional `sticky` session state.
    pub async fn route(
        &self,
        req: &RouteRequest,
        sticky: Option<&SessionState>,
    ) -> Result<RouteDecision, CoreError> {
        if let Some(pinned) = req.user_pin {
            return Ok(RouteDecision {
                tier: pinned,
                effort: pinned.default_effort(),
                confidence: 1.0,
                abstained: false,
                escalated: false,
                reason: "user_pin".to_string(),
                laya_invoked: false,
                laya_tier: None,
                pinned_model: None,
            });
        }

        if let Some(state) = sticky {
            if let Some(pinned_model) = &state.pinned_by_user {
                return Ok(RouteDecision {
                    tier: state.sticky_tier,
                    effort: state.sticky_effort,
                    confidence: 1.0,
                    abstained: false,
                    escalated: false,
                    reason: "session_pin".to_string(),
                    laya_invoked: false,
                    laya_tier: None,
                    pinned_model: Some(pinned_model.clone()),
                });
            }
        }

        if req.turn_kind == TurnKind::ToolContinuation {
            return Ok(match sticky {
                Some(state) => RouteDecision {
                    tier: state.sticky_tier,
                    effort: state.sticky_effort,
                    confidence: 1.0,
                    abstained: false,
                    escalated: false,
                    reason: "tool_continuation_sticky".to_string(),
                    laya_invoked: false,
                    laya_tier: None,
                    pinned_model: None,
                },
                None => RouteDecision {
                    tier: Tier::Balanced,
                    effort: Effort::Medium,
                    confidence: 0.0,
                    abstained: false,
                    escalated: false,
                    reason: "tool_continuation_default".to_string(),
                    laya_invoked: false,
                    laya_tier: None,
                    pinned_model: None,
                },
            });
        }

        let output = self.classifier.classify(&req.task_text).await?;
        let abstained = output.abstained || output.confidence < self.confidence_threshold;
        let (cand_tier, cand_effort, base_reason) = if abstained {
            (Tier::Balanced, Effort::Medium, "abstention_fallback")
        } else {
            (output.tier, output.effort, "laya_classified")
        };

        let (tier, effort, escalated, reason) =
            apply_sticky_and_escalation(req.turn_kind, req.retry_count, cand_tier, cand_effort, base_reason, sticky);

        Ok(RouteDecision {
            tier,
            effort,
            confidence: output.confidence,
            abstained,
            escalated,
            reason: reason.to_string(),
            laya_invoked: true,
            laya_tier: Some(output.tier),
            pinned_model: None,
        })
    }
}

fn apply_sticky_and_escalation(
    turn_kind: TurnKind,
    retry_count: u32,
    cand_tier: Tier,
    cand_effort: Effort,
    base_reason: &'static str,
    sticky: Option<&SessionState>,
) -> (Tier, Effort, bool, &'static str) {
    match (turn_kind, sticky) {
        (TurnKind::ErrorRetry, Some(state)) => {
            let escalated_floor = state.sticky_tier.escalate_one();
            let chosen_tier = cand_tier.max(escalated_floor);
            let escalated = chosen_tier > state.sticky_tier;
            let chosen_effort = if escalated {
                chosen_tier.default_effort()
            } else {
                cand_effort.max(state.sticky_effort)
            };
            let reason = if escalated {
                "error_retry_escalation"
            } else {
                "sticky_maintained"
            };
            (chosen_tier, chosen_effort, escalated, reason)
        }
        (TurnKind::ErrorRetry, None) => {
            if retry_count > 0 {
                let chosen_tier = cand_tier.escalate_one();
                let escalated = chosen_tier > cand_tier;
                let chosen_effort = if escalated {
                    chosen_tier.default_effort()
                } else {
                    cand_effort
                };
                let reason = if escalated {
                    "error_retry_escalation"
                } else {
                    base_reason
                };
                (chosen_tier, chosen_effort, escalated, reason)
            } else {
                (cand_tier, cand_effort, false, base_reason)
            }
        }
        (_, Some(state)) => {
            let chosen_tier = cand_tier.max(state.sticky_tier);
            let escalated = chosen_tier > state.sticky_tier;
            let chosen_effort = if escalated {
                cand_effort
            } else if cand_tier == state.sticky_tier {
                cand_effort.max(state.sticky_effort)
            } else {
                state.sticky_effort
            };
            let reason = if escalated {
                "sticky_upward_escalation"
            } else {
                "sticky_maintained"
            };
            (chosen_tier, chosen_effort, escalated, reason)
        }
        (_, None) => (cand_tier, cand_effort, false, base_reason),
    }
}

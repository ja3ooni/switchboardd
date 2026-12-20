use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Model capability tier ordered from fastest/cheapest to deepest/most capable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Fast,
    Balanced,
    Deep,
}

impl Tier {
    /// Escalate one step upward; `Deep` remains `Deep`.
    pub fn escalate_one(self) -> Self {
        match self {
            Self::Fast => Self::Balanced,
            Self::Balanced | Self::Deep => Self::Deep,
        }
    }

    /// Default reasoning effort associated with this tier.
    pub fn default_effort(self) -> Effort {
        match self {
            Self::Fast => Effort::Low,
            Self::Balanced => Effort::Medium,
            Self::Deep => Effort::High,
        }
    }

    /// Canonical lowercase string representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::Deep => "deep",
        }
    }
}

/// Reasoning effort level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    Low,
    Medium,
    High,
}

impl Effort {
    /// Canonical lowercase string representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// Classification of the incoming conversation turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnKind {
    UserTurn,
    ToolContinuation,
    ErrorRetry,
}

impl TurnKind {
    /// Canonical lowercase string representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UserTurn => "user_turn",
            Self::ToolContinuation => "tool_continuation",
            Self::ErrorRetry => "error_retry",
        }
    }
}

/// Advisory routing request sent by a client or wrapper.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteRequest {
    pub session_id: String,
    pub provider: String,
    pub turn_kind: TurnKind,
    pub task_text: String,
    #[serde(default)]
    pub user_pin: Option<Tier>,
    #[serde(default)]
    pub retry_count: u32,
    #[serde(default)]
    pub provider_unavailable: bool,
}

/// Raw or calibrated output from a `Classifier`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassifierOutput {
    pub tier: Tier,
    pub effort: Effort,
    pub confidence: f64,
    pub abstained: bool,
}

/// Persisted sticky routing state for an active session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionState {
    pub session_id: String,
    pub sticky_tier: Tier,
    pub sticky_effort: Effort,
    #[serde(default)]
    pub pinned_by_user: Option<String>,
    pub updated_at_ms: i64,
}

/// Pure routing decision before provider model mapping.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteDecision {
    pub tier: Tier,
    pub effort: Effort,
    pub confidence: f64,
    pub abstained: bool,
    pub escalated: bool,
    pub reason: String,
    pub laya_invoked: bool,
    pub laya_tier: Option<Tier>,
    #[serde(default)]
    pub pinned_model: Option<String>,
}

/// Resolved provider-specific model selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSelection {
    pub model: String,
    pub tier: Tier,
    pub effort: Effort,
}

/// Errors produced by `switchboard-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("classifier failed: {0}")]
    ClassifierError(String),
    #[error("unsupported provider: {0}")]
    UnsupportedProvider(String),
    #[error("provider not implemented in phase 1: {0}")]
    ProviderNotImplemented(String),
    #[error("provider unavailable: {0}")]
    ProviderUnavailable(String),
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
}

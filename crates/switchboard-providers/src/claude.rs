use serde::{Deserialize, Serialize};
use switchboard_core::{CoreError, Effort, ModelSelection, ProviderPolicy, Tier};

use crate::registry::resolve_tier_model;

/// Configurable Anthropic Claude model mapping per tier.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ClaudeConfig {
    pub fast_model: String,
    pub balanced_model: String,
    pub deep_model: String,
    pub fallback_provider: Option<String>,
}

impl Default for ClaudeConfig {
    fn default() -> Self {
        Self {
            fast_model: "claude-haiku-4-5".to_string(),
            balanced_model: "claude-sonnet-4-5".to_string(),
            deep_model: "claude-opus-4-5".to_string(),
            fallback_provider: None,
        }
    }
}

/// Maps `(Tier, Effort)` to configured Anthropic Claude model identifiers.
#[derive(Debug, Clone)]
pub struct ClaudePolicy {
    config: ClaudeConfig,
}

impl ClaudePolicy {
    pub fn new(config: ClaudeConfig) -> Self {
        Self { config }
    }
}

impl Default for ClaudePolicy {
    fn default() -> Self {
        Self::new(ClaudeConfig::default())
    }
}

impl ProviderPolicy for ClaudePolicy {
    fn name(&self) -> &str {
        "claude"
    }

    fn resolve_model(&self, tier: Tier, effort: Effort) -> Result<ModelSelection, CoreError> {
        Ok(resolve_tier_model(
            &self.config.fast_model,
            &self.config.balanced_model,
            &self.config.deep_model,
            tier,
            effort,
        ))
    }
}

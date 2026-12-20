use serde::{Deserialize, Serialize};
use switchboard_core::{CoreError, Effort, ModelSelection, ProviderPolicy, Tier};

use crate::registry::resolve_tier_model;

/// Configurable OpenAI Codex model mapping per tier.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CodexConfig {
    pub fast_model: String,
    pub balanced_model: String,
    pub deep_model: String,
    pub fallback_provider: Option<String>,
}

impl Default for CodexConfig {
    fn default() -> Self {
        Self {
            fast_model: "gpt-5-mini".to_string(),
            balanced_model: "gpt-5-codex".to_string(),
            deep_model: "gpt-5.3-codex".to_string(),
            fallback_provider: None,
        }
    }
}

/// Maps `(Tier, Effort)` to configured OpenAI Codex model identifiers.
#[derive(Debug, Clone)]
pub struct CodexPolicy {
    config: CodexConfig,
}

impl CodexPolicy {
    pub fn new(config: CodexConfig) -> Self {
        Self { config }
    }
}

impl Default for CodexPolicy {
    fn default() -> Self {
        Self::new(CodexConfig::default())
    }
}

impl ProviderPolicy for CodexPolicy {
    fn name(&self) -> &str {
        "codex"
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

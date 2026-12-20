use std::path::Path;

use serde::{Deserialize, Serialize};
use switchboard_core::{CoreError, Effort, ModelSelection, ProviderPolicy, Tier};

use crate::registry::resolve_tier_model;

/// Configurable Gemini model mapping per tier.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeminiConfig {
    pub fast_model: String,
    pub balanced_model: String,
    pub deep_model: String,
    pub fallback_provider: Option<String>,
}

impl Default for GeminiConfig {
    fn default() -> Self {
        Self {
            fast_model: "gemini-2.5-flash-lite".to_string(),
            balanced_model: "gemini-2.5-flash".to_string(),
            deep_model: "gemini-2.5-pro".to_string(),
            fallback_provider: None,
        }
    }
}

impl GeminiConfig {
    /// Load from environment variables, falling back to defaults.
    pub fn from_env() -> Self {
        let defaults = Self::default();
        Self {
            fast_model: std::env::var("SWITCHBOARD_GEMINI_FAST_MODEL")
                .unwrap_or(defaults.fast_model),
            balanced_model: std::env::var("SWITCHBOARD_GEMINI_BALANCED_MODEL")
                .unwrap_or(defaults.balanced_model),
            deep_model: std::env::var("SWITCHBOARD_GEMINI_DEEP_MODEL")
                .unwrap_or(defaults.deep_model),
            fallback_provider: None,
        }
    }

    /// Load from a TOML string.
    pub fn from_toml_str(content: &str) -> Result<Self, CoreError> {
        toml::from_str(content)
            .map_err(|e| CoreError::InvalidConfig(format!("invalid gemini toml: {e}")))
    }

    /// Load from a TOML file path, falling back to `from_env()` if the file does not exist.
    pub fn from_toml_path(path: &Path) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::from_env());
        }
        let content = std::fs::read_to_string(path).map_err(|e| {
            CoreError::InvalidConfig(format!("failed to read {}: {e}", path.display()))
        })?;
        Self::from_toml_str(&content)
    }
}

/// Maps `(Tier, Effort)` to configured Gemini model identifiers.
#[derive(Debug, Clone)]
pub struct GeminiPolicy {
    config: GeminiConfig,
}

impl GeminiPolicy {
    pub fn new(config: GeminiConfig) -> Self {
        Self { config }
    }

    pub fn from_env() -> Self {
        Self::new(GeminiConfig::from_env())
    }
}

impl ProviderPolicy for GeminiPolicy {
    fn name(&self) -> &str {
        "gemini"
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

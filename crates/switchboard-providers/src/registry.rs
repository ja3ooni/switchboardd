use std::collections::HashMap;
use std::sync::Arc;

use switchboard_core::{CoreError, Effort, ModelSelection, ProviderPolicy, Tier};

use crate::{ClaudeConfig, ClaudePolicy, CodexConfig, CodexPolicy, GeminiConfig, GeminiPolicy};

/// Shared tier-to-model mapping helper used by provider policies.
pub fn resolve_tier_model(
    fast: &str,
    balanced: &str,
    deep: &str,
    tier: Tier,
    effort: Effort,
) -> ModelSelection {
    let model = match tier {
        Tier::Fast => fast,
        Tier::Balanced => balanced,
        Tier::Deep => deep,
    };
    ModelSelection {
        model: model.to_string(),
        tier,
        effort,
    }
}

struct ProviderEntry {
    policy: Arc<dyn ProviderPolicy>,
    fallback_provider: Option<String>,
}

/// Registry resolving provider names to `ProviderPolicy` implementations with fallback support.
pub struct ProviderRegistry {
    entries: HashMap<String, ProviderEntry>,
}

impl ProviderRegistry {
    /// Build a registry from Gemini, Codex, and Claude configurations.
    pub fn from_configs(
        gemini: GeminiConfig,
        codex: CodexConfig,
        claude: ClaudeConfig,
    ) -> Self {
        let mut entries = HashMap::new();
        entries.insert(
            "gemini".to_string(),
            ProviderEntry {
                fallback_provider: gemini.fallback_provider.clone(),
                policy: Arc::new(GeminiPolicy::new(gemini)),
            },
        );
        entries.insert(
            "codex".to_string(),
            ProviderEntry {
                fallback_provider: codex.fallback_provider.clone(),
                policy: Arc::new(CodexPolicy::new(codex)),
            },
        );
        entries.insert(
            "claude".to_string(),
            ProviderEntry {
                fallback_provider: claude.fallback_provider.clone(),
                policy: Arc::new(ClaudePolicy::new(claude)),
            },
        );
        Self { entries }
    }

    /// Build a registry with default provider configurations.
    pub fn with_defaults() -> Self {
        Self::from_configs(
            GeminiConfig::default(),
            CodexConfig::default(),
            ClaudeConfig::default(),
        )
    }

    /// Look up a `ProviderPolicy` by name.
    pub fn get(&self, provider: &str) -> Result<&Arc<dyn ProviderPolicy>, CoreError> {
        self.entries
            .get(provider)
            .map(|e| &e.policy)
            .ok_or_else(|| CoreError::UnsupportedProvider(provider.to_string()))
    }

    /// Resolve `(tier, effort)` for `provider`, switching to its configured fallback if `unavailable`.
    pub fn resolve(
        &self,
        provider: &str,
        tier: Tier,
        effort: Effort,
        unavailable: bool,
    ) -> Result<(String, ModelSelection), CoreError> {
        let entry = self
            .entries
            .get(provider)
            .ok_or_else(|| CoreError::UnsupportedProvider(provider.to_string()))?;

        if !unavailable {
            let selection = entry.policy.resolve_model(tier, effort)?;
            return Ok((provider.to_string(), selection));
        }

        let Some(fallback_name) = entry.fallback_provider.as_deref() else {
            return Err(CoreError::ProviderUnavailable(format!(
                "{provider} is unavailable and has no fallback_provider configured"
            )));
        };

        if fallback_name == provider {
            return Err(CoreError::InvalidConfig(format!(
                "provider {provider} cannot fall back to itself"
            )));
        }

        let fallback_entry = self
            .entries
            .get(fallback_name)
            .ok_or_else(|| CoreError::UnsupportedProvider(fallback_name.to_string()))?;

        let selection = fallback_entry.policy.resolve_model(tier, effort)?;
        Ok((fallback_name.to_string(), selection))
    }
}

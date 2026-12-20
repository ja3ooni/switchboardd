use switchboard_core::{CoreError, Effort, ProviderPolicy, Tier};
use switchboard_providers::{
    ClaudeConfig, ClaudePolicy, CodexConfig, CodexPolicy, GeminiConfig, GeminiPolicy,
    ProviderRegistry,
};

#[test]
fn gemini_policy_resolves_configured_models() {
    let toml_cfg = r#"
fast_model = "gemini-2.5-flash-lite"
balanced_model = "gemini-2.5-flash"
deep_model = "gemini-2.5-pro"
"#;
    let cfg = GeminiConfig::from_toml_str(toml_cfg).unwrap();
    let policy = GeminiPolicy::new(cfg);

    assert_eq!(policy.name(), "gemini");
    assert_eq!(
        policy.resolve_model(Tier::Fast, Effort::Low).unwrap().model,
        "gemini-2.5-flash-lite"
    );
    assert_eq!(
        policy
            .resolve_model(Tier::Balanced, Effort::Medium)
            .unwrap()
            .model,
        "gemini-2.5-flash"
    );
    assert_eq!(
        policy
            .resolve_model(Tier::Deep, Effort::High)
            .unwrap()
            .model,
        "gemini-2.5-pro"
    );
}

#[test]
fn codex_and_claude_policies_resolve_from_config_and_defaults() {
    let codex_cfg: CodexConfig = toml::from_str(
        r#"
fast_model = "gpt-5-mini"
balanced_model = "gpt-5-codex"
deep_model = "gpt-5.3-codex"
fallback_provider = "gemini"
"#,
    )
    .unwrap();
    let codex = CodexPolicy::new(codex_cfg);
    assert_eq!(codex.name(), "codex");
    assert_eq!(
        codex.resolve_model(Tier::Deep, Effort::High).unwrap().model,
        "gpt-5.3-codex"
    );

    let claude = ClaudePolicy::new(ClaudeConfig::default());
    assert_eq!(claude.name(), "claude");
    assert_eq!(
        claude
            .resolve_model(Tier::Balanced, Effort::Medium)
            .unwrap()
            .model,
        "claude-sonnet-4-5"
    );
}

#[test]
fn provider_registry_lookup_and_fallback_on_unavailable() {
    let codex_cfg = CodexConfig {
        fallback_provider: Some("gemini".to_string()),
        ..CodexConfig::default()
    };
    let registry =
        ProviderRegistry::from_configs(GeminiConfig::default(), codex_cfg, ClaudeConfig::default());

    // Normal resolution
    let (chosen_provider, sel) = registry
        .resolve("codex", Tier::Deep, Effort::High, false)
        .unwrap();
    assert_eq!(chosen_provider, "codex");
    assert_eq!(sel.model, "gpt-5.3-codex");

    // Unavailable with fallback_provider = "gemini"
    let (fb_provider, fb_sel) = registry
        .resolve("codex", Tier::Deep, Effort::High, true)
        .unwrap();
    assert_eq!(fb_provider, "gemini");
    assert_eq!(fb_sel.model, "gemini-2.5-pro");

    // Unavailable without fallback_provider configured
    assert!(matches!(
        registry.resolve("claude", Tier::Fast, Effort::Low, true),
        Err(CoreError::ProviderUnavailable(_))
    ));

    // Unknown provider
    assert!(matches!(
        registry.resolve("unknown", Tier::Fast, Effort::Low, false),
        Err(CoreError::UnsupportedProvider(_))
    ));
}

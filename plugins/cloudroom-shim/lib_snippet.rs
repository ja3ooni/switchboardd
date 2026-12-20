//! Minimal Rust integration snippet for calling Switchboard before dispatching a turn.
//! Add `switchboard-core`, `switchboard-laya`, and `switchboard-providers` to Cargo.toml.

use std::sync::Arc;

use switchboard_core::router::DEFAULT_CONFIDENCE_THRESHOLD;
use switchboard_core::{ModelSelection, RouteRequest, Router, SessionState, TurnKind};
use switchboard_laya::{HttpLayaClient, LayaClientConfig, PreRouterStripper};
use switchboard_providers::ProviderRegistry;

pub async fn advise_in_process(
    router: &Router,
    providers: &ProviderRegistry,
    session: Option<&SessionState>,
    session_id: &str,
    provider: &str,
    turn_kind: TurnKind,
    task_text: &str,
) -> Option<ModelSelection> {
    let req = RouteRequest {
        session_id: session_id.to_string(),
        provider: provider.to_string(),
        turn_kind,
        task_text: task_text.to_string(),
        user_pin: None,
        retry_count: 0,
        provider_unavailable: false,
    };

    let decision = router.route(&req, session).await.ok()?;
    if let Some(pinned_model) = decision.pinned_model {
        return Some(ModelSelection {
            model: pinned_model,
            tier: decision.tier,
            effort: decision.effort,
        });
    }

    let (_chosen_provider, selection) = providers
        .resolve(provider, decision.tier, decision.effort, false)
        .ok()?;
    Some(selection)
}

pub fn build_default_router(laya_url: &str) -> (Router, ProviderRegistry) {
    let classifier = Arc::new(HttpLayaClient::new(
        LayaClientConfig {
            endpoint_url: laya_url.to_string(),
            ..LayaClientConfig::default()
        },
        PreRouterStripper::default(),
    ));
    let router = Router::new(classifier, DEFAULT_CONFIDENCE_THRESHOLD);
    let providers = ProviderRegistry::with_defaults();
    (router, providers)
}

use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router as AxumRouter};
use serde::{Deserialize, Serialize};
use switchboard_core::{
    CoreError, Effort, ModelSelection, RouteRequest, Router as CoreRouter, SessionState, Tier,
};
use switchboard_providers::ProviderRegistry;
use switchboard_store::{hash_prompt, DecisionRecord, Store};
use tracing::info;

/// Shared daemon state.
pub struct AppState {
    pub router: Arc<CoreRouter>,
    pub store: Arc<Store>,
    pub providers: Arc<ProviderRegistry>,
    pub bearer_token: String,
    pub shadow_mode: bool,
}

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub shadow_mode: bool,
}

#[derive(Debug, Serialize)]
pub struct RouteResponse {
    pub provider: String,
    pub model: String,
    pub tier: Tier,
    pub effort: Effort,
    pub confidence: f64,
    pub abstained: bool,
    pub escalated: bool,
    pub shadow_mode: bool,
    pub reason: String,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: String,
}

#[derive(Debug, Deserialize)]
pub struct PinRequest {
    pub session_id: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<Effort>,
}

#[derive(Debug, Serialize)]
pub struct PinResponse {
    pub session_id: String,
    pub pinned_model: Option<String>,
}

/// Build the Axum router for `switchboardd`.
pub fn build_router(state: Arc<AppState>) -> AxumRouter {
    AxumRouter::new()
        .route("/health", get(health_handler))
        .route("/v1/route", post(route_handler))
        .route("/v1/pin", post(pin_handler))
        .with_state(state)
}

async fn health_handler(State(state): State<Arc<AppState>>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        shadow_mode: state.shadow_mode,
    })
}

async fn route_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<RouteRequest>,
) -> Result<Json<RouteResponse>, Response> {
    if !is_authorized(&headers, &state.bearer_token) {
        return Err(error_response(
            StatusCode::UNAUTHORIZED,
            "missing or invalid bearer token",
        ));
    }

    let started = Instant::now();
    let now_ms = current_time_ms();

    let sticky = state
        .store
        .get_session(&req.session_id)
        .map_err(|e| error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;

    let decision = state
        .router
        .route(&req, sticky.as_ref())
        .await
        .map_err(map_core_error)?;

    let (chosen_provider, selection) = if let Some(pinned_model) = decision.pinned_model {
        (
            req.provider.clone(),
            ModelSelection {
                model: pinned_model,
                tier: decision.tier,
                effort: decision.effort,
            },
        )
    } else {
        state
            .providers
            .resolve(
                &req.provider,
                decision.tier,
                decision.effort,
                req.provider_unavailable,
            )
            .map_err(map_core_error)?
    };

    let next_sticky = SessionState {
        session_id: req.session_id.clone(),
        sticky_tier: selection.tier,
        sticky_effort: selection.effort,
        pinned_by_user: sticky.as_ref().and_then(|s| s.pinned_by_user.clone()),
        updated_at_ms: now_ms,
    };
    state
        .store
        .upsert_session(&next_sticky, &chosen_provider)
        .map_err(|e| error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;

    let latency_ms = started.elapsed().as_millis() as i64;
    let record = DecisionRecord {
        id: None,
        session_id: req.session_id.clone(),
        provider: req.provider.clone(),
        turn_kind: req.turn_kind.as_str().to_string(),
        prompt_hash: hash_prompt(&req.task_text),
        laya_tier: decision.laya_tier.map(|t| t.as_str().to_string()),
        laya_confidence: decision.laya_invoked.then_some(decision.confidence),
        abstained: decision.abstained,
        chosen_provider: chosen_provider.clone(),
        chosen_tier: selection.tier.as_str().to_string(),
        chosen_effort: selection.effort.as_str().to_string(),
        chosen_model: selection.model.clone(),
        escalated: decision.escalated,
        shadow_mode: state.shadow_mode,
        latency_ms,
        outcome_ok: None,
        reason: decision.reason.clone(),
        created_at_ms: now_ms,
    };
    state
        .store
        .insert_decision(&record)
        .map_err(|e| error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;

    info!(
        session_id = %req.session_id,
        requested_provider = %req.provider,
        chosen_provider = %chosen_provider,
        tier = %selection.tier.as_str(),
        model = %selection.model,
        escalated = decision.escalated,
        shadow_mode = state.shadow_mode,
        "routed turn"
    );

    Ok(Json(RouteResponse {
        provider: chosen_provider,
        model: selection.model,
        tier: selection.tier,
        effort: selection.effort,
        confidence: decision.confidence,
        abstained: decision.abstained,
        escalated: decision.escalated,
        shadow_mode: state.shadow_mode,
        reason: decision.reason,
    }))
}

async fn pin_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<PinRequest>,
) -> Result<Json<PinResponse>, Response> {
    if !is_authorized(&headers, &state.bearer_token) {
        return Err(error_response(
            StatusCode::UNAUTHORIZED,
            "missing or invalid bearer token",
        ));
    }

    let now_ms = current_time_ms();
    match &req.model {
        Some(model) => {
            state
                .store
                .pin_session(
                    &req.session_id,
                    model,
                    req.effort.unwrap_or(Effort::Medium),
                    now_ms,
                )
                .map_err(|e| error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;
        }
        None => {
            state
                .store
                .unpin_session(&req.session_id, now_ms)
                .map_err(|e| error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;
        }
    }

    Ok(Json(PinResponse {
        session_id: req.session_id,
        pinned_model: req.model,
    }))
}

fn is_authorized(headers: &HeaderMap, expected: &str) -> bool {
    let Some(raw) = headers.get(axum::http::header::AUTHORIZATION) else {
        return false;
    };
    let Ok(value) = raw.to_str() else {
        return false;
    };
    value
        .strip_prefix("Bearer ")
        .is_some_and(|token| token == expected)
}

fn map_core_error(err: CoreError) -> Response {
    match err {
        CoreError::ProviderNotImplemented(_) => {
            error_response(StatusCode::NOT_IMPLEMENTED, &err.to_string())
        }
        CoreError::UnsupportedProvider(_) | CoreError::InvalidConfig(_) => {
            error_response(StatusCode::BAD_REQUEST, &err.to_string())
        }
        CoreError::ProviderUnavailable(_) => {
            error_response(StatusCode::SERVICE_UNAVAILABLE, &err.to_string())
        }
        CoreError::ClassifierError(_) => {
            error_response(StatusCode::BAD_GATEWAY, &err.to_string())
        }
    }
}

fn error_response(status: StatusCode, msg: &str) -> Response {
    (
        status,
        Json(ErrorBody {
            error: msg.to_string(),
        }),
    )
        .into_response()
}

fn current_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

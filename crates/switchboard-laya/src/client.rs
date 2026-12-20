use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use switchboard_core::{Classifier, ClassifierOutput, CoreError, Effort, Tier};
use tracing::{debug, warn};

use crate::stripper::PreRouterStripper;

/// Configuration for `HttpLayaClient`.
#[derive(Debug, Clone)]
pub struct LayaClientConfig {
    pub endpoint_url: String,
    pub timeout_ms: u64,
    pub bearer_token_env: Option<String>,
    pub temperature: f64,
    pub confidence_threshold: f64,
    pub margin_threshold: f64,
}

impl Default for LayaClientConfig {
    fn default() -> Self {
        Self {
            endpoint_url: "http://127.0.0.1:8088".to_string(),
            timeout_ms: 250,
            bearer_token_env: None,
            temperature: 1.0,
            confidence_threshold: 0.60,
            margin_threshold: 0.15,
        }
    }
}

#[derive(Debug, Serialize)]
struct ClassifyRequest<'a> {
    task_text: &'a str,
}

#[derive(Debug, Deserialize)]
struct ClassifyResponse {
    logits: [f32; 3],
    #[serde(default)]
    effort_logits: Option<[f32; 3]>,
}

/// Apply temperature scaling `softmax(logits / T)` and confidence/margin abstention.
pub fn calibrate_logits(
    logits: [f64; 3],
    temperature: f64,
    confidence_threshold: f64,
    margin_threshold: f64,
) -> ClassifierOutput {
    calibrate_logits_with_effort(
        logits,
        None,
        temperature,
        confidence_threshold,
        margin_threshold,
    )
}

/// Apply temperature scaling to tier `logits` and optional `effort_logits`, with abstention checks.
pub fn calibrate_logits_with_effort(
    logits: [f64; 3],
    effort_logits: Option<[f64; 3]>,
    temperature: f64,
    confidence_threshold: f64,
    margin_threshold: f64,
) -> ClassifierOutput {
    let probs = softmax_with_temp(logits, temperature);

    let mut ranked = [(0usize, probs[0]), (1usize, probs[1]), (2usize, probs[2])];
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

    let (top_idx, confidence) = ranked[0];
    let second_prob = ranked[1].1;
    let margin = confidence - second_prob;
    let abstained = confidence < confidence_threshold || margin < margin_threshold;

    let tier = match top_idx {
        0 => Tier::Fast,
        1 => Tier::Balanced,
        _ => Tier::Deep,
    };

    let effort = match effort_logits {
        Some(el) => {
            let e_probs = softmax_with_temp(el, temperature);
            let mut e_ranked = [(0usize, e_probs[0]), (1usize, e_probs[1]), (2usize, e_probs[2])];
            e_ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
            match e_ranked[0].0 {
                0 => Effort::Low,
                1 => Effort::Medium,
                _ => Effort::High,
            }
        }
        None => tier.default_effort(),
    };

    ClassifierOutput {
        tier,
        effort,
        confidence,
        abstained,
    }
}

fn softmax_with_temp(logits: [f64; 3], temperature: f64) -> [f64; 3] {
    let temp = if temperature > 0.0 { temperature } else { 1.0 };
    let scaled = [logits[0] / temp, logits[1] / temp, logits[2] / temp];
    let max_logit = scaled.iter().copied().fold(f64::NEG_INFINITY, f64::max);

    let exps = [
        (scaled[0] - max_logit).exp(),
        (scaled[1] - max_logit).exp(),
        (scaled[2] - max_logit).exp(),
    ];
    let sum: f64 = exps.iter().sum();
    [exps[0] / sum, exps[1] / sum, exps[2] / sum]
}

fn fallback_abstained() -> ClassifierOutput {
    ClassifierOutput {
        tier: Tier::Balanced,
        effort: Effort::Medium,
        confidence: 0.0,
        abstained: true,
    }
}

/// HTTP sidecar client for Laya with pre-routing stripping, timeout, and graceful abstention.
pub struct HttpLayaClient {
    http: reqwest::Client,
    config: LayaClientConfig,
    bearer_token: Option<String>,
    stripper: PreRouterStripper,
}

/// Backwards-compatible alias for `HttpLayaClient`.
pub type CalibratedLayaClient = HttpLayaClient;

impl HttpLayaClient {
    pub fn new(config: LayaClientConfig, stripper: PreRouterStripper) -> Self {
        let timeout = Duration::from_millis(config.timeout_ms.max(1));
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let bearer_token = config
            .bearer_token_env
            .as_deref()
            .and_then(|var| std::env::var(var).ok())
            .filter(|v| !v.is_empty());

        Self {
            http,
            config,
            bearer_token,
            stripper,
        }
    }
}

#[async_trait]
impl Classifier for HttpLayaClient {
    async fn classify(&self, text: &str) -> Result<ClassifierOutput, CoreError> {
        let stripped = self.stripper.strip(text);
        let url = format!(
            "{}/v1/classify",
            self.config.endpoint_url.trim_end_matches('/')
        );
        debug!(endpoint = %url, stripped_len = stripped.len(), "calling laya sidecar");

        let mut req = self
            .http
            .post(&url)
            .json(&ClassifyRequest { task_text: &stripped });
        if let Some(token) = &self.bearer_token {
            req = req.bearer_auth(token);
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                warn!(error = %err, "laya http request failed; abstaining to Balanced/Medium");
                return Ok(fallback_abstained());
            }
        };

        if !resp.status().is_success() {
            warn!(status = %resp.status(), "laya sidecar returned non-2xx; abstaining");
            return Ok(fallback_abstained());
        }

        let body: ClassifyResponse = match resp.json().await {
            Ok(b) => b,
            Err(err) => {
                warn!(error = %err, "laya sidecar returned malformed JSON; abstaining");
                return Ok(fallback_abstained());
            }
        };

        let tier_logits = [
            f64::from(body.logits[0]),
            f64::from(body.logits[1]),
            f64::from(body.logits[2]),
        ];
        let effort_logits = body
            .effort_logits
            .map(|e| [f64::from(e[0]), f64::from(e[1]), f64::from(e[2])]);

        Ok(calibrate_logits_with_effort(
            tier_logits,
            effort_logits,
            self.config.temperature,
            self.config.confidence_threshold,
            self.config.margin_threshold,
        ))
    }
}

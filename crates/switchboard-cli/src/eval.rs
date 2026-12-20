use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use switchboard_core::{Classifier, RouteRequest, Router, SessionState, Tier, TurnKind};
use switchboard_laya::{HttpLayaClient, LayaClientConfig, PreRouterStripper};

/// Classifier backend mode for `swb eval`.
#[derive(Debug, Clone, Copy, ValueEnum, Default)]
#[value(rename_all = "snake_case")]
pub enum EvalLayaMode {
    #[default]
    Http,
    Onnx,
    Candle,
}

/// Classifier configuration for `swb eval`.
pub struct EvalClassifierConfig {
    pub mode: EvalLayaMode,
    pub laya_url: Option<String>,
    pub model_path: Option<PathBuf>,
    pub tokenizer_path: Option<PathBuf>,
    pub use_metal: bool,
    pub temperature: f64,
    pub min_confidence: f64,
    pub min_margin: f64,
}

/// Construct the requested `Classifier` backend for `swb eval`.
pub fn build_eval_classifier(cfg: &EvalClassifierConfig) -> anyhow::Result<Arc<dyn Classifier>> {
    match cfg.mode {
        EvalLayaMode::Http => {
            let url = cfg
                .laya_url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "--laya-url (or SWITCHBOARD_LAYA_URL) is required when --laya-mode=http"
                    )
                })?;
            Ok(Arc::new(HttpLayaClient::new(
                LayaClientConfig {
                    endpoint_url: url.to_string(),
                    temperature: cfg.temperature,
                    confidence_threshold: cfg.min_confidence,
                    margin_threshold: cfg.min_margin,
                    ..LayaClientConfig::default()
                },
                PreRouterStripper::default(),
            )))
        }
        EvalLayaMode::Onnx => {
            #[cfg(feature = "local-onnx")]
            {
                let model_path = cfg
                    .model_path
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("--model-path is required for onnx mode"))?;
                let tokenizer_path = cfg
                    .tokenizer_path
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("--tokenizer-path is required for onnx mode"))?;
                let client = switchboard_laya::OnnxLayaClient::load(
                    switchboard_laya::OnnxLayaConfig {
                        model_path,
                        tokenizer_path,
                        temperature: cfg.temperature,
                        confidence_threshold: cfg.min_confidence,
                        margin_threshold: cfg.min_margin,
                        max_seq_len: 512,
                    },
                    PreRouterStripper::default(),
                )?;
                Ok(Arc::new(client))
            }
            #[cfg(not(feature = "local-onnx"))]
            {
                anyhow::bail!(
                    "swb was built without 'local-onnx'; rebuild with `--features local-onnx`"
                )
            }
        }
        EvalLayaMode::Candle => {
            #[cfg(feature = "local-candle")]
            {
                let model_path = cfg
                    .model_path
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("--model-path is required for candle mode"))?;
                let tokenizer_path = cfg.tokenizer_path.clone().ok_or_else(|| {
                    anyhow::anyhow!("--tokenizer-path is required for candle mode")
                })?;
                let client = switchboard_laya::CandleLayaClient::load(
                    switchboard_laya::CandleLayaConfig {
                        model_path,
                        tokenizer_path,
                        use_metal: cfg.use_metal,
                        temperature: cfg.temperature,
                        confidence_threshold: cfg.min_confidence,
                        margin_threshold: cfg.min_margin,
                        max_seq_len: 512,
                    },
                    PreRouterStripper::default(),
                )?;
                Ok(Arc::new(client))
            }
            #[cfg(not(feature = "local-candle"))]
            {
                anyhow::bail!(
                    "swb was built without 'local-candle'; rebuild with `--features local-candle`"
                )
            }
        }
    }
}

/// Single JSONL evaluation example.
#[derive(Debug, Clone, Deserialize)]
pub struct EvalRow {
    #[serde(default)]
    pub id: String,
    pub task_text: String,
    pub expected_tier: Tier,
    #[serde(default = "default_turn_kind")]
    pub turn_kind: TurnKind,
    #[serde(default = "default_session_id")]
    pub session_id: String,
    #[serde(default)]
    pub retry_count: u32,
}

fn default_turn_kind() -> TurnKind {
    TurnKind::UserTurn
}

fn default_session_id() -> String {
    "eval-default".to_string()
}

/// Summary metrics for one routing strategy.
#[derive(Debug, Clone, Serialize)]
pub struct StrategyMetrics {
    pub strategy: String,
    pub total: usize,
    pub accuracy: f64,
    pub abstention_rate: f64,
    pub escalation_rate: f64,
    pub over_routing_rate: f64,
    pub under_routing_rate: f64,
    pub p50_latency_ms: f64,
    pub p95_latency_ms: f64,
}

/// Full replay evaluation report.
#[derive(Debug, Clone, Serialize)]
pub struct EvalReport {
    pub total_examples: usize,
    pub strategies: Vec<StrategyMetrics>,
}

/// Parse JSONL (single-line or pretty-printed JSON objects) into `EvalRow` records.
pub fn parse_eval_jsonl(content: &str) -> anyhow::Result<Vec<EvalRow>> {
    let stream = serde_json::Deserializer::from_str(content).into_iter::<EvalRow>();
    let mut rows = Vec::new();
    for (idx, item) in stream.enumerate() {
        let row = item.map_err(|e| anyhow::anyhow!("invalid JSON record #{}: {e}", idx + 1))?;
        rows.push(row);
    }
    Ok(rows)
}

/// Run `static_balanced`, `raw_laya`, and `calibrated_sticky` over `rows`.
pub async fn run_eval(
    rows: &[EvalRow],
    classifier: Arc<dyn Classifier>,
    confidence_threshold: f64,
) -> anyhow::Result<EvalReport> {
    let static_metrics = eval_static_balanced(rows);
    let raw_metrics = eval_raw_laya(rows, &classifier).await?;
    let calibrated_metrics = eval_calibrated_sticky(rows, classifier, confidence_threshold).await?;

    Ok(EvalReport {
        total_examples: rows.len(),
        strategies: vec![static_metrics, raw_metrics, calibrated_metrics],
    })
}

fn eval_static_balanced(rows: &[EvalRow]) -> StrategyMetrics {
    let mut acc = MetricsAccumulator::new("static_balanced");
    for row in rows {
        acc.record(row.expected_tier, Tier::Balanced, false, false, 0.0);
    }
    acc.finish()
}

async fn eval_raw_laya(
    rows: &[EvalRow],
    classifier: &Arc<dyn Classifier>,
) -> anyhow::Result<StrategyMetrics> {
    let mut acc = MetricsAccumulator::new("raw_laya");
    for row in rows {
        let t0 = Instant::now();
        let out = classifier.classify(&row.task_text).await?;
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        acc.record(row.expected_tier, out.tier, false, false, ms);
    }
    Ok(acc.finish())
}

async fn eval_calibrated_sticky(
    rows: &[EvalRow],
    classifier: Arc<dyn Classifier>,
    confidence_threshold: f64,
) -> anyhow::Result<StrategyMetrics> {
    let router = Router::new(classifier, confidence_threshold);
    let mut sessions: HashMap<String, SessionState> = HashMap::new();
    let mut acc = MetricsAccumulator::new("calibrated_sticky");

    for (idx, row) in rows.iter().enumerate() {
        let req = RouteRequest {
            session_id: row.session_id.clone(),
            provider: "gemini".to_string(),
            turn_kind: row.turn_kind,
            task_text: row.task_text.clone(),
            user_pin: None,
            retry_count: row.retry_count,
            provider_unavailable: false,
        };
        let sticky = sessions.get(&row.session_id);
        let t0 = Instant::now();
        let decision = router.route(&req, sticky).await?;
        let ms = t0.elapsed().as_secs_f64() * 1000.0;

        sessions.insert(
            row.session_id.clone(),
            SessionState {
                session_id: row.session_id.clone(),
                sticky_tier: decision.tier,
                sticky_effort: decision.effort,
                pinned_by_user: None,
                updated_at_ms: idx as i64,
            },
        );

        acc.record(
            row.expected_tier,
            decision.tier,
            decision.abstained,
            decision.escalated,
            ms,
        );
    }

    Ok(acc.finish())
}

struct MetricsAccumulator {
    strategy: String,
    total: usize,
    correct: usize,
    abstained: usize,
    escalated: usize,
    fast_total: usize,
    over_routed: usize,
    deep_total: usize,
    under_routed: usize,
    latencies_ms: Vec<f64>,
}

impl MetricsAccumulator {
    fn new(strategy: &str) -> Self {
        Self {
            strategy: strategy.to_string(),
            total: 0,
            correct: 0,
            abstained: 0,
            escalated: 0,
            fast_total: 0,
            over_routed: 0,
            deep_total: 0,
            under_routed: 0,
            latencies_ms: Vec::new(),
        }
    }

    fn record(
        &mut self,
        expected: Tier,
        chosen: Tier,
        is_abstained: bool,
        is_escalated: bool,
        latency_ms: f64,
    ) {
        self.total += 1;
        if chosen == expected {
            self.correct += 1;
        }
        if is_abstained {
            self.abstained += 1;
        }
        if is_escalated {
            self.escalated += 1;
        }
        if expected == Tier::Fast {
            self.fast_total += 1;
            if chosen == Tier::Deep {
                self.over_routed += 1;
            }
        }
        if expected == Tier::Deep {
            self.deep_total += 1;
            if chosen == Tier::Fast {
                self.under_routed += 1;
            }
        }
        self.latencies_ms.push(latency_ms);
    }

    fn finish(mut self) -> StrategyMetrics {
        self.latencies_ms.sort_by(|a, b| a.total_cmp(b));
        let denom = self.total.max(1) as f64;
        StrategyMetrics {
            strategy: self.strategy,
            total: self.total,
            accuracy: self.correct as f64 / denom,
            abstention_rate: self.abstained as f64 / denom,
            escalation_rate: self.escalated as f64 / denom,
            over_routing_rate: if self.fast_total == 0 {
                0.0
            } else {
                self.over_routed as f64 / self.fast_total as f64
            },
            under_routing_rate: if self.deep_total == 0 {
                0.0
            } else {
                self.under_routed as f64 / self.deep_total as f64
            },
            p50_latency_ms: percentile(&self.latencies_ms, 0.50),
            p95_latency_ms: percentile(&self.latencies_ms, 0.95),
        }
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Format `EvalReport` as a compact Markdown table.
pub fn format_markdown_table(report: &EvalReport) -> String {
    let mut out = String::new();
    out.push_str("| Strategy | Accuracy | Abstention | Escalation | Over-routing (Deep on Fast) | Under-routing (Fast on Deep) | p50 (ms) | p95 (ms) |\n");
    out.push_str("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n");
    for s in &report.strategies {
        out.push_str(&format!(
            "| {} | {:.1}% | {:.1}% | {:.1}% | {:.1}% | {:.1}% | {:.2} | {:.2} |\n",
            s.strategy,
            s.accuracy * 100.0,
            s.abstention_rate * 100.0,
            s.escalation_rate * 100.0,
            s.over_routing_rate * 100.0,
            s.under_routing_rate * 100.0,
            s.p50_latency_ms,
            s.p95_latency_ms,
        ));
    }
    out
}

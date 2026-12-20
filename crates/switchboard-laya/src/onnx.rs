use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use async_trait::async_trait;
use ort::session::Session;
use ort::value::TensorRef;
use switchboard_core::{Classifier, ClassifierOutput, CoreError};
use tokenizers::Tokenizer;
use tracing::debug;

use crate::client::calibrate_logits_with_effort;
use crate::stripper::PreRouterStripper;

/// Configuration for in-process ONNX Laya inference.
#[derive(Debug, Clone)]
pub struct OnnxLayaConfig {
    pub model_path: std::path::PathBuf,
    pub tokenizer_path: std::path::PathBuf,
    pub temperature: f64,
    pub confidence_threshold: f64,
    pub margin_threshold: f64,
    pub max_seq_len: usize,
}

struct OnnxInner {
    session: Mutex<Session>,
    tokenizer: Tokenizer,
    cached_head_ids: Vec<i64>,
    cached_markers: Vec<i64>,
    sep_id: i64,
    config: OnnxLayaConfig,
}

/// In-process Laya classifier backed by ONNX Runtime (`ort`) and `tokenizers`.
pub struct OnnxLayaClient {
    inner: Arc<OnnxInner>,
    stripper: PreRouterStripper,
}

impl OnnxLayaClient {
    /// Load an exported Laya ONNX model and `tokenizer.json` from disk, pre-tokenizing the static header.
    pub fn load(config: OnnxLayaConfig, stripper: PreRouterStripper) -> Result<Self, CoreError> {
        let env = ort::init()
            .with_name("switchboard-laya")
            .build()
            .map_err(|e| CoreError::InvalidConfig(format!("ort env init failed: {e}")))?;

        let session = Session::builder(&env)
            .map_err(|e| CoreError::InvalidConfig(format!("ort builder failed: {e}")))?
            .commit_from_file(&config.model_path)
            .map_err(|e| {
                CoreError::InvalidConfig(format!(
                    "failed to load ONNX model {}: {e}",
                    config.model_path.display()
                ))
            })?;

        let tokenizer = load_tokenizer(&config.tokenizer_path)?;
        let (cached_head_ids, cached_markers, sep_id) =
            precompute_choice_head(&tokenizer, config.max_seq_len)?;

        Ok(Self {
            inner: Arc::new(OnnxInner {
                session: Mutex::new(session),
                tokenizer,
                cached_head_ids,
                cached_markers,
                sep_id,
                config,
            }),
            stripper,
        })
    }
}

impl OnnxInner {
    fn encode_laya_choice(&self, stripped: &str) -> Result<Vec<i64>, CoreError> {
        let state_enc = self
            .tokenizer
            .encode(stripped, false)
            .map_err(|e| CoreError::ClassifierError(format!("tokenization failed: {e}")))?;

        let room = self
            .config
            .max_seq_len
            .saturating_sub(self.cached_head_ids.len() + 1);
        let mut ids = Vec::with_capacity(
            self.cached_head_ids.len() + state_enc.get_ids().len().min(room) + 1,
        );
        ids.extend_from_slice(&self.cached_head_ids);
        ids.extend(state_enc.get_ids().iter().take(room).map(|&x| i64::from(x)));
        ids.push(self.sep_id);
        Ok(ids)
    }

    fn run_forward(&self, stripped: &str) -> Result<ClassifierOutput, CoreError> {
        let tok_start = Instant::now();
        let ids = self.encode_laya_choice(stripped)?;
        let tokenize_ms = tok_start.elapsed().as_secs_f64() * 1000.0;

        let seq_len = ids.len();
        let att = vec![1i64; seq_len];
        let k_cols = self.cached_markers.len();
        let mmask = vec![true; k_cols];
        let qtype = [0i64; 1];

        let inf_start = Instant::now();
        let input_ids = TensorRef::from_array_view(([1usize, seq_len], ids.as_slice()))
            .map_err(|e| CoreError::ClassifierError(format!("input_ids tensor error: {e}")))?;
        let attention_mask = TensorRef::from_array_view(([1usize, seq_len], att.as_slice()))
            .map_err(|e| CoreError::ClassifierError(format!("attention_mask tensor error: {e}")))?;
        let marker_pos =
            TensorRef::from_array_view(([1usize, k_cols], self.cached_markers.as_slice()))
                .map_err(|e| CoreError::ClassifierError(format!("marker_pos tensor error: {e}")))?;
        let marker_mask = TensorRef::from_array_view(([1usize, k_cols], mmask.as_slice()))
            .map_err(|e| {
                CoreError::ClassifierError(format!("marker_mask tensor error: {e}"))
            })?;
        let qtype_t = TensorRef::from_array_view(([1usize], qtype.as_slice()))
            .map_err(|e| CoreError::ClassifierError(format!("qtype tensor error: {e}")))?;

        let mut session = self
            .session
            .lock()
            .map_err(|_| CoreError::ClassifierError("ort session mutex poisoned".to_string()))?;

        let outputs = session
            .run(ort::inputs![
                "input_ids" => input_ids,
                "attention_mask" => attention_mask,
                "marker_pos" => marker_pos,
                "marker_mask" => marker_mask,
                "qtype" => qtype_t
            ])
            .map_err(|e| CoreError::ClassifierError(format!("ort inference failed: {e}")))?;

        let (_shape, logits_slice) = outputs["logits"]
            .try_extract_tensor::<f32>()
            .map_err(|e| CoreError::ClassifierError(format!("missing logits output: {e}")))?;

        let inference_ms = inf_start.elapsed().as_secs_f64() * 1000.0;
        debug!(tokenize_ms, inference_ms, "onnx laya classification");

        if logits_slice.len() < 3 {
            return Err(CoreError::ClassifierError(format!(
                "expected >=3 tier logits, got {}",
                logits_slice.len()
            )));
        }

        let tier_logits = [
            f64::from(logits_slice[0]),
            f64::from(logits_slice[1]),
            f64::from(logits_slice[2]),
        ];

        Ok(calibrate_logits_with_effort(
            tier_logits,
            None,
            self.config.temperature,
            self.config.confidence_threshold,
            self.config.margin_threshold,
        ))
    }
}

#[async_trait]
impl Classifier for OnnxLayaClient {
    async fn classify(&self, text: &str) -> Result<ClassifierOutput, CoreError> {
        let stripped = self.stripper.strip(text);
        let inner = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || inner.run_forward(&stripped))
            .await
            .map_err(|e| CoreError::ClassifierError(format!("onnx blocking task failed: {e}")))?
    }
}

fn precompute_choice_head(
    tokenizer: &Tokenizer,
    max_seq_len: usize,
) -> Result<(Vec<i64>, Vec<i64>, i64), CoreError> {
    let cls_id = i64::from(
        tokenizer
            .token_to_id("[CLS]")
            .or_else(|| tokenizer.token_to_id("<s>"))
            .unwrap_or(101),
    );
    let sep_id = i64::from(
        tokenizer
            .token_to_id("[SEP]")
            .or_else(|| tokenizer.token_to_id("</s>"))
            .unwrap_or(102),
    );
    let mask_id = i64::from(
        tokenizer
            .token_to_id("[MASK]")
            .or_else(|| tokenizer.token_to_id("<mask>"))
            .unwrap_or(103),
    );

    let instr = tokenizer
        .encode(
            "choice question: Route this coding task to the appropriate model tier.",
            false,
        )
        .map_err(|e| CoreError::InvalidConfig(format!("header tokenization failed: {e}")))?;

    let opts = [
        " fast: trivial typo, rename, comment, or formatting",
        " balanced: standard feature, bugfix, or unit test",
        " deep: architecture, multi-file refactor, or complex debugging",
    ];

    let mut head_ids = Vec::with_capacity(max_seq_len.min(192));
    head_ids.push(cls_id);
    head_ids.extend(instr.get_ids().iter().map(|&x| i64::from(x)));
    head_ids.push(sep_id);

    let mut markers = Vec::with_capacity(3);
    for opt in opts {
        markers.push(head_ids.len() as i64);
        head_ids.push(mask_id);
        let enc = tokenizer
            .encode(opt, false)
            .map_err(|e| CoreError::InvalidConfig(format!("option tokenization failed: {e}")))?;
        head_ids.extend(enc.get_ids().iter().map(|&x| i64::from(x)));
    }
    head_ids.push(sep_id);

    Ok((head_ids, markers, sep_id))
}

fn load_tokenizer(path: &Path) -> Result<Tokenizer, CoreError> {
    Tokenizer::from_file(path).map_err(|e| {
        CoreError::InvalidConfig(format!("failed to load tokenizer {}: {e}", path.display()))
    })
}

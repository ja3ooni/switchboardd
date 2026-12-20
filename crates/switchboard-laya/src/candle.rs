use std::path::PathBuf;

use async_trait::async_trait;
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use switchboard_core::{Classifier, ClassifierOutput, CoreError};
use tokenizers::Tokenizer;

use crate::client::calibrate_logits_with_effort;
use crate::stripper::PreRouterStripper;

/// Configuration for pure-Rust Candle Laya inference (`safetensors` + `tokenizer.json`).
#[derive(Debug, Clone)]
pub struct CandleLayaConfig {
    pub model_path: PathBuf,
    pub tokenizer_path: PathBuf,
    pub use_metal: bool,
    pub temperature: f64,
    pub confidence_threshold: f64,
    pub margin_threshold: f64,
    pub max_seq_len: usize,
}

/// In-process pure-Rust Laya classifier backed by `candle-core` + `candle-nn` + `tokenizers`.
///
/// Expects SafeTensors weights containing `classifier.weight` (`[3, hidden]`),
/// `classifier.bias` (`[3]`), and `embeddings.word_embeddings.weight` (`[vocab, hidden]`),
/// or a ModernBERT/Laya checkpoint exported with those decision-head tensors.
pub struct CandleLayaClient {
    device: Device,
    tokenizer: Tokenizer,
    embed_weight: Tensor,
    head_weight: Tensor,
    head_bias: Tensor,
    config: CandleLayaConfig,
    stripper: PreRouterStripper,
}

impl CandleLayaClient {
    /// Load SafeTensors weights and `tokenizer.json` onto CPU or Metal.
    pub fn load(config: CandleLayaConfig, stripper: PreRouterStripper) -> Result<Self, CoreError> {
        let device = select_device(config.use_metal)?;
        let tokenizer = Tokenizer::from_file(&config.tokenizer_path).map_err(|e| {
            CoreError::InvalidConfig(format!(
                "failed to load tokenizer {}: {e}",
                config.tokenizer_path.display()
            ))
        })?;

        // Load SafeTensors safely via VarBuilder::from_buffered_safetensors (zero unsafe).
        let bytes = std::fs::read(&config.model_path).map_err(|e| {
            CoreError::InvalidConfig(format!(
                "failed to read safetensors {}: {e}",
                config.model_path.display()
            ))
        })?;
        let vb = VarBuilder::from_buffered_safetensors(bytes, DType::F32, &device)
            .map_err(|e| CoreError::InvalidConfig(format!("invalid safetensors: {e}")))?;

        let vocab_size = tokenizer.get_vocab_size(true);
        let hidden = vb
            .get((3, 768), "classifier.weight")
            .or_else(|_| vb.get((3, 1024), "classifier.weight"))
            .map_err(|e| {
                CoreError::InvalidConfig(format!("missing classifier.weight in safetensors: {e}"))
            })?;
        let hidden_dim = hidden
            .dim(1)
            .map_err(|e| CoreError::InvalidConfig(e.to_string()))?;

        let head_bias = vb
            .get(3, "classifier.bias")
            .map_err(|e| CoreError::InvalidConfig(format!("missing classifier.bias: {e}")))?;
        let embed_weight = vb
            .get((vocab_size, hidden_dim), "embeddings.word_embeddings.weight")
            .map_err(|e| {
                CoreError::InvalidConfig(format!("missing word_embeddings.weight: {e}"))
            })?;

        Ok(Self {
            device,
            tokenizer,
            embed_weight,
            head_weight: hidden,
            head_bias,
            config,
            stripper,
        })
    }

    fn run_forward(&self, stripped: &str) -> Result<ClassifierOutput, CoreError> {
        let encoding = self
            .tokenizer
            .encode(stripped, true)
            .map_err(|e| CoreError::ClassifierError(format!("tokenization failed: {e}")))?;

        let ids: Vec<u32> = encoding
            .get_ids()
            .iter()
            .take(self.config.max_seq_len)
            .copied()
            .collect();
        if ids.is_empty() {
            return Err(CoreError::ClassifierError("empty token sequence".to_string()));
        }

        let seq_len = ids.len();
        let token_tensor = Tensor::from_vec(ids, (seq_len,), &self.device)
            .map_err(|e| CoreError::ClassifierError(format!("tensor creation failed: {e}")))?;

        // Mean-pool token embeddings and project through the 3-way decision head.
        let embedded = self
            .embed_weight
            .index_select(&token_tensor, 0)
            .map_err(|e| CoreError::ClassifierError(format!("embedding lookup failed: {e}")))?;
        let pooled = embedded
            .mean(0)
            .and_then(|t| t.unsqueeze(0))
            .map_err(|e| CoreError::ClassifierError(format!("pooling failed: {e}")))?;
        let logits_t = pooled
            .matmul(
                &self
                    .head_weight
                    .t()
                    .map_err(|e| CoreError::ClassifierError(e.to_string()))?,
            )
            .and_then(|t| t.broadcast_add(&self.head_bias))
            .and_then(|t| t.squeeze(0))
            .map_err(|e| CoreError::ClassifierError(format!("head matmul failed: {e}")))?;

        let logits_vec: Vec<f32> = logits_t
            .to_vec1()
            .map_err(|e| CoreError::ClassifierError(format!("logits read failed: {e}")))?;

        if logits_vec.len() < 3 {
            return Err(CoreError::ClassifierError(
                "expected 3 tier logits".to_string(),
            ));
        }

        Ok(calibrate_logits_with_effort(
            [
                f64::from(logits_vec[0]),
                f64::from(logits_vec[1]),
                f64::from(logits_vec[2]),
            ],
            None,
            self.config.temperature,
            self.config.confidence_threshold,
            self.config.margin_threshold,
        ))
    }
}

#[async_trait]
impl Classifier for CandleLayaClient {
    async fn classify(&self, text: &str) -> Result<ClassifierOutput, CoreError> {
        let stripped = self.stripper.strip(text);
        self.run_forward(&stripped)
    }
}

fn select_device(use_metal: bool) -> Result<Device, CoreError> {
    if use_metal {
        #[cfg(target_os = "macos")]
        {
            if let Ok(dev) = Device::new_metal(0) {
                return Ok(dev);
            }
        }
    }
    Ok(Device::Cpu)
}

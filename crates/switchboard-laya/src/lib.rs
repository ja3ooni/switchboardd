#![forbid(unsafe_code)]

#[cfg(feature = "local-candle")]
pub mod candle;
pub mod client;
#[cfg(any(test, feature = "test-utils"))]
pub mod mock;
#[cfg(feature = "local-onnx")]
pub mod onnx;
pub mod stripper;

#[cfg(feature = "local-candle")]
pub use candle::{CandleLayaClient, CandleLayaConfig};
pub use client::{
    calibrate_logits, calibrate_logits_with_effort, CalibratedLayaClient, HttpLayaClient,
    LayaClientConfig,
};
#[cfg(any(test, feature = "test-utils"))]
pub use mock::MockClassifier;
#[cfg(feature = "local-onnx")]
pub use onnx::{OnnxLayaClient, OnnxLayaConfig};
pub use stripper::PreRouterStripper;

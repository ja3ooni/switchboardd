use async_trait::async_trait;
use switchboard_core::{Classifier, ClassifierOutput, CoreError, Effort, Tier};

use crate::stripper::PreRouterStripper;

/// Deterministic mock classifier for unit/integration tests and offline shadow mode.
#[derive(Debug, Clone)]
pub struct MockClassifier {
    fixed: Option<ClassifierOutput>,
    stripper: PreRouterStripper,
}

impl MockClassifier {
    /// Always return the provided `ClassifierOutput`.
    pub fn fixed(output: ClassifierOutput) -> Self {
        Self {
            fixed: Some(output),
            stripper: PreRouterStripper::default(),
        }
    }

    /// Deterministic keyword-based mock classifier.
    pub fn heuristic() -> Self {
        Self {
            fixed: None,
            stripper: PreRouterStripper::default(),
        }
    }
}

#[async_trait]
impl Classifier for MockClassifier {
    async fn classify(&self, text: &str) -> Result<ClassifierOutput, CoreError> {
        if let Some(output) = &self.fixed {
            return Ok(output.clone());
        }

        let cleaned = self.stripper.strip(text).to_lowercase();
        let output = if cleaned.contains("refactor")
            || cleaned.contains("architecture")
            || cleaned.contains("debug")
        {
            ClassifierOutput {
                tier: Tier::Deep,
                effort: Effort::High,
                confidence: 0.84,
                abstained: false,
            }
        } else if cleaned.contains("typo") || cleaned.contains("format") || cleaned.len() < 24 {
            ClassifierOutput {
                tier: Tier::Fast,
                effort: Effort::Low,
                confidence: 0.88,
                abstained: false,
            }
        } else {
            ClassifierOutput {
                tier: Tier::Balanced,
                effort: Effort::Medium,
                confidence: 0.78,
                abstained: false,
            }
        };

        Ok(output)
    }
}

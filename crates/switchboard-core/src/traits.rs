use async_trait::async_trait;

use crate::types::{ClassifierOutput, CoreError, Effort, ModelSelection, Tier};

/// Classifies a user task description into a recommended `Tier` and `Effort`.
#[async_trait]
pub trait Classifier: Send + Sync {
    async fn classify(&self, text: &str) -> Result<ClassifierOutput, CoreError>;
}

/// Maps abstract `(Tier, Effort)` decisions to concrete provider model identifiers.
pub trait ProviderPolicy: Send + Sync {
    fn name(&self) -> &str;
    fn resolve_model(&self, tier: Tier, effort: Effort) -> Result<ModelSelection, CoreError>;
}

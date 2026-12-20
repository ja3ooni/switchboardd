#![forbid(unsafe_code)]

pub mod router;
pub mod traits;
pub mod types;

pub use router::Router;
pub use traits::{Classifier, ProviderPolicy};
pub use types::{
    ClassifierOutput, CoreError, Effort, ModelSelection, RouteDecision, RouteRequest, SessionState,
    Tier, TurnKind,
};

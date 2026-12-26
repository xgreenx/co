//! What the owner's words ask to be built, as whoever records them says it.

use co_store::spec::FeatureName;
use serde::{
    Deserialize,
    Serialize,
};

/// What the owner's words ask to be built.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Wanted {
    /// Nothing: a rule, an answer, a go for one act.
    Nothing,
    /// These features, each with its task.
    Features(Vec<FeatureName>),
    /// Nobody has said yet: the words came from the owner's page, which asks him nothing of features.
    Unsaid,
}

impl From<Vec<FeatureName>> for Wanted {
    fn from(features: Vec<FeatureName>) -> Wanted {
        match features.is_empty() {
            true => Wanted::Nothing,
            false => Wanted::Features(features),
        }
    }
}

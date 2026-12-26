//! Which check runs GitHub never started, for the account's billing.

use serde::Deserialize;

use crate::github::{
    actions::Annotation,
    graphql::Nodes,
};

/// One check run of `annotated.graphql`.
#[derive(Debug, Deserialize)]
pub(crate) struct Annotated {
    id: String,
    annotations: Option<Nodes<Said>>,
}

impl Annotated {
    /// The fragment's name in `TEXT`.
    pub(crate) const NAME: &'static str = "Annotated";
    /// The fragment's definition.
    pub(crate) const TEXT: &'static str =
        include_str!("../../../graphql/annotated.graphql");
    /// Check runs per query: GitHub looks up at most 100 ids in one.
    pub(crate) const BATCH: usize = 100;

    /// The check run's id where GitHub never started it, for the account's billing.
    pub(crate) fn refused(self) -> Option<String> {
        let said = self.annotations.map(|said| said.nodes).unwrap_or_default();
        said.iter()
            .any(|said| Annotation::billing(&said.message))
            .then_some(self.id)
    }
}

/// An annotation of a check run, by its message.
#[derive(Debug, Deserialize)]
struct Said {
    message: String,
}

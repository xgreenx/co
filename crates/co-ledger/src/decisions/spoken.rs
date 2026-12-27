//! The word from the owner's page a decision stands on.

use std::collections::BTreeSet;

use co_core::{
    DecisionId,
    Refusal,
    Way,
    WordId,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::Decision;

/// A word from the owner's page as its log held it when a decision was recorded on it: the number alone would name
/// another word once the log lost its last lines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spoken {
    /// Its number.
    pub id: WordId,
    /// Its sentence.
    pub sentence: String,
    /// The way it came in.
    #[serde(default, deserialize_with = "Way::known")]
    pub way: Way,
}

impl Spoken {
    /// Refused when one of `decisions` stands on it already, but for those `anew` names, which the new one records
    /// anew, and when one stands on another sentence under its number.
    pub(crate) fn unused<'d>(
        &self,
        decisions: impl Iterator<Item = &'d Decision>,
        anew: &BTreeSet<DecisionId>,
    ) -> Result<(), Refusal> {
        for Decision { id, word, .. } in decisions {
            match word {
                Some(word) if word.id != self.id => {}
                Some(word) if word.sentence != self.sentence => {
                    return Err(Refusal::new(format!(
                        "{} read otherwise when {id} was recorded on it: the log of the words has lost lines since",
                        self.id
                    )));
                }
                Some(_) if !anew.contains(id) => {
                    return Err(Refusal::new(format!(
                        "{} was used already, for {id}: one decision a word",
                        self.id
                    )));
                }
                Some(_) | None => {}
            }
        }
        Ok(())
    }
}

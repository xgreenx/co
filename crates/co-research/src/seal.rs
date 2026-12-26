//! What a research may not change once an agent has answered.

use std::collections::BTreeMap;

use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

use crate::plan::{
    Bar,
    Case,
    Design,
    Name,
    Plan,
};

/// The hashes of the bar, and of the goals and the key of each case that a round asked about. A bar or a key that is
/// written after the answers fits them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seal {
    /// The bar's; none before the first round.
    bar: Option<String>,
    /// Each case's.
    cases: BTreeMap<Name, String>,
}

/// What changed after an agent had answered.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Broken {
    /// The bar.
    #[error(
        "`[bar]` changed after the first answers: a bar that is set by them proves nothing. Put it back, or make a new research"
    )]
    Bar,
    /// What a case is held against.
    #[error(
        "the goals or the key of case {0} changed after its first answers: put them back, or make it a new case"
    )]
    Case(Name),
}

impl Seal {
    /// This seal with the bar of `plan` and `cases` of it under it too; refused where one that it holds has changed since.
    pub fn over<'p>(
        &self,
        plan: &'p Plan,
        cases: impl IntoIterator<Item = &'p Case>,
    ) -> Result<Seal, Broken> {
        let mut seal = self.clone();
        let bar = plan.bar.hash();
        if *seal.bar.get_or_insert_with(|| bar.clone()) != bar {
            return Err(Broken::Bar);
        }
        let held = plan
            .cases
            .iter()
            .filter(|case| self.cases.contains_key(&case.name));
        for case in held.chain(cases) {
            let hash = case.hash();
            let sealed = seal.cases.entry(case.name.clone());
            if *sealed.or_insert_with(|| hash.clone()) != hash {
                return Err(Broken::Case(case.name.clone()));
            }
        }
        Ok(seal)
    }
}

impl Bar {
    fn hash(self) -> String {
        let shares = [self.hits_percent, self.false_alarms_percent];
        hex::encode(Sha256::digest(shares.map(|share| share.get())))
    }
}

impl Case {
    fn hash(&self) -> String {
        let mut hash = Sha256::new();
        let (kind, key) = match &self.design {
            Design::Better(key) => ([1], key.as_str()),
            Design::Good => ([0], ""),
        };
        hash.update(kind);
        // With its length, or words that move from the goals to the key leave the hash as it was.
        hash.update((self.goals.len() as u64).to_le_bytes());
        hash.update(self.goals.as_bytes());
        hash.update(key.as_bytes());
        hex::encode(hash.finalize())
    }
}

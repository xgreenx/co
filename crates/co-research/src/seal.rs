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

use crate::{
    Ask,
    ResearchError,
    code::Code,
    plan::{
        Arm,
        Asks,
        Bar,
        Case,
        Design,
        Name,
        Plan,
    },
};

/// The hashes of the bar, of what each case that a round asked about says (its goals, its key, what its owner accepted and whether it is kept back),
/// of its code, and of what each arm asked. A bar or a key that is written after the answers fits them, and an arm under
/// other words adds up two questions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seal {
    /// The bar's; none before the first round.
    bar: Option<String>,
    /// Each case's.
    cases: BTreeMap<Name, String>,
    /// The code's of each case.
    code: BTreeMap<Name, String>,
    /// Each arm's.
    arms: BTreeMap<Name, String>,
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
        "the goals, the key, what its owner accepted, `decides` or the code of case {0} changed after its first answers: put it back, or make it a new case"
    )]
    Case(Name),
    /// What an arm asks.
    #[error(
        "the questions or the role of arm {0} changed after its first answers: put them back, or make it a new arm"
    )]
    Arm(Name),
}

impl Seal {
    /// This seal with the bar of `plan`, and the arms and the cases of `asks` under it too; refused where one that it holds
    /// has changed since.
    pub fn over(&self, plan: &Plan, asks: &[Ask<'_>]) -> Result<Seal, ResearchError> {
        let mut seal = self.clone();
        let bar = plan.bar.hash();
        if *seal.bar.get_or_insert_with(|| bar.clone()) != bar {
            return Err(Broken::Bar.into());
        }
        let held = plan
            .cases
            .iter()
            .filter(|case| self.cases.contains_key(&case.name));
        for case in held.chain(asks.iter().map(|ask| ask.case)) {
            let hash = case.hash();
            let sealed = seal.cases.entry(case.name.clone());
            if *sealed.or_insert_with(|| hash.clone()) != hash {
                return Err(Broken::Case(case.name.clone()).into());
            }
            let hash = Code::hash_of(&case.code)?;
            let sealed = seal.code.entry(case.name.clone());
            if *sealed.or_insert_with(|| hash.clone()) != hash {
                return Err(Broken::Case(case.name.clone()).into());
            }
        }
        let held = plan
            .arms
            .iter()
            .filter(|arm| self.arms.contains_key(&arm.name));
        for arm in held.chain(asks.iter().map(|ask| ask.arm)) {
            let hash = arm.hash();
            let sealed = seal.arms.entry(arm.name.clone());
            if *sealed.or_insert_with(|| hash.clone()) != hash {
                return Err(Broken::Arm(arm.name.clone()).into());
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

impl Arm {
    /// Of its role and its questions; what co asks today is no part of the plan, and each run keeps it.
    fn hash(&self) -> String {
        match &self.asks {
            Asks::Today => Arm::hash_of([self.role.as_str()]),
            Asks::Steps(steps) => {
                let steps = steps.iter().map(String::as_str);
                Arm::hash_of([self.role.as_str()].into_iter().chain(steps))
            }
        }
    }

    /// The hash of `texts`, as a run keeps what it was asked: each with its length, so that no words move from one to the next unseen.
    pub fn hash_of<'t>(texts: impl IntoIterator<Item = &'t str>) -> String {
        let mut hash = Sha256::new();
        for text in texts {
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
        }
        hex::encode(hash.finalize())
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
        hash.update([u8::from(self.decides)]);
        // Each with its length, or words that move from one to the next leave the hash as it was.
        for text in [&self.goals, &self.accepted] {
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
        }
        hash.update(key.as_bytes());
        hex::encode(hash.finalize())
    }
}

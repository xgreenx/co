//! Where a question may give its answer away.

use std::{
    collections::BTreeSet,
    fmt,
};

use crate::plan::{
    Asks,
    Design,
    Name,
    Plan,
};

/// The letters of the shortest word that is looked at: a shorter one says little.
const SHORTEST: usize = 5;

/// Words that an arm's question shares with the key of a case and that stand nowhere else: an agent may answer by them
/// instead of by the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    /// The arm.
    pub arm: Name,
    /// The case.
    pub case: Name,
    /// The words, in lowercase.
    pub words: BTreeSet<String>,
}

impl fmt::Display for Hint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Hint { arm, case, words } = self;
        let words = words.iter().map(|word| format!("`{word}`"));
        write!(
            f,
            "arm {arm} shares {} with the key of {case}: does the question carry the answer?",
            words.collect::<Vec<_>>().join(", ")
        )
    }
}

impl Plan {
    /// Each hint. A word of `ordinary`, the questions that the company asks anyway, is none, nor is one that the case tells
    /// every agent.
    pub fn hints(&self, ordinary: &str) -> Vec<Hint> {
        let words = |text: &str| -> BTreeSet<String> {
            text.split(|c: char| !c.is_alphanumeric() && c != '_')
                .filter(|word| word.chars().count() >= SHORTEST)
                .map(str::to_lowercase)
                .collect()
        };
        let ordinary = words(ordinary);
        let mut hints = Vec::new();
        for arm in &self.arms {
            let Asks::Steps(steps) = &arm.asks else {
                continue;
            };
            let asked = words(&steps.join("\n"));
            for case in &self.cases {
                let Design::Better(key) = &case.design else {
                    continue;
                };
                let key = words(key);
                let told = words(&format!("{}\n{}", case.goals, case.accepted));
                let shared = asked.intersection(&key).cloned();
                let shared: BTreeSet<String> = shared
                    .filter(|word| !ordinary.contains(word) && !told.contains(word))
                    .collect();
                if !shared.is_empty() {
                    hints.push(Hint {
                        arm: arm.name.clone(),
                        case: case.name.clone(),
                        words: shared,
                    });
                }
            }
        }
        hints
    }
}

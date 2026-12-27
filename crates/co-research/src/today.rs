//! What co asks a reviewer today about each case: the words of today's arm, which the settings hold and the plan does not.

use std::collections::BTreeMap;

use co_core::RoleKey;
use co_review::{
    scope::HeadFiles,
    sets::Questions,
};

use crate::{
    Arm,
    Asks,
    Case,
    Name,
    Plan,
    ResearchError,
    code::{
        Added,
        Code,
    },
};

/// The words that today's arm asks about each case, by the names of the two.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Today(pub BTreeMap<(Name, Name), String>);

impl Today {
    /// The words; none where the settings ask its role nothing.
    pub fn words(&self, arm: &Arm, case: &Case) -> Option<&str> {
        let words = self.0.get(&(arm.name.clone(), case.name.clone()));
        words.map(String::as_str)
    }

    /// Whether a run of `arm` about `case` that was `asked` the words of this hash was asked what the arm asks now. The
    /// plan's own arms are sealed, so theirs were.
    pub fn asks(&self, arm: &Arm, case: &Case, asked: &str) -> bool {
        match arm.asks {
            Asks::Today => self
                .words(arm, case)
                .is_some_and(|words| Arm::hash_of([words]) == asked),
            Asks::Steps(_) => true,
        }
    }
}

impl Plan {
    /// What today's arm asks about each of its cases by `questions`, with a case's code as a change that adds it whole.
    pub fn today(&self, questions: Option<&Questions>) -> Result<Today, ResearchError> {
        let mut today = Today::default();
        let (Some(questions), Some(arm)) = (
            questions,
            self.arms.iter().find(|arm| arm.asks == Asks::Today),
        ) else {
            return Ok(today);
        };
        let role = RoleKey::from(arm.role.as_str());
        for case in &self.cases {
            let texts = Code::texts(&case.code)?;
            let change: Vec<_> = texts.iter().map(Added::file).collect();
            // A case is code alone: no manifest tells of a library, so no scope of libraries holds.
            let words = questions.first_look(&role, &change, &HeadFiles::new());
            if !words.is_empty() {
                today.0.insert((arm.name.clone(), case.name.clone()), words);
            }
        }
        Ok(today)
    }
}

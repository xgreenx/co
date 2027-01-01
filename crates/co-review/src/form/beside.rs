//! What a reviewer says beside the form, in the call that hands it in: the form keeps it, so that a later call need not say it
//! again.

use std::path::{
    self,
    Path,
};

use co_core::{
    Refusal,
    Verdict,
};
use serde_json::value::to_raw_value;

use super::{
    Check,
    Entry as _,
    FormError,
    ReviewForm,
    edited,
};
use crate::{
    finish::MetAnswer,
    verdict::Judgment,
};

/// The words of one call.
#[derive(Clone, Copy, Debug)]
pub struct Beside<'s> {
    /// The checks that passed.
    pub checks: &'s [String],
    /// Why the company does not merge the request.
    pub critical: Option<&'s str>,
    /// What the reviewer says of each thing that its earlier reviews missed.
    pub met: &'s [MetAnswer],
    /// The clone in which the review was read.
    pub clone: Option<&'s Path>,
}

impl Beside<'_> {
    /// Whether the call says none.
    pub fn is_empty(&self) -> bool {
        self.checks.is_empty()
            && self.critical.is_none()
            && self.met.is_empty()
            && self.clone.is_none()
    }

    /// Whether it says the other of the two words on the decision that `check` speaks of.
    fn denies(&self, check: &str) -> bool {
        let words = [Verdict::COVERS, Verdict::NOT_COVERED];
        let other = words
            .iter()
            .zip(words.iter().rev())
            .find_map(|(word, other)| {
                let id = check.strip_prefix(word)?;
                Some(format!("{other}{id}"))
            });
        other.is_some_and(|other| self.checks.contains(&other))
    }
}

impl ReviewForm {
    /// Takes in what `said` says, in place of what an earlier call said of the same. Refused where a word on a decision names
    /// none.
    pub fn keeps(&mut self, said: Beside<'_>) -> Result<(), Refusal> {
        Judgment::names_decisions(said.checks)?;
        self.checks.retain(|raw| {
            let held: Option<Check> = raw.says();
            held.is_none_or(|held| !said.denies(&held.check))
        });
        if said.critical.is_some() {
            // The reason stands for what the same call leaves out.
            edited(&mut self.checks, |_, check: &mut Check| {
                let is_left = !check.named && !said.checks.contains(&check.check);
                if is_left {
                    check.passed = Some(false);
                }
                is_left
            })
            .map_err(FormError::Unwritten)?;
        }
        let turned = edited(&mut self.checks, |_, check: &mut Check| {
            let turns = check.passed != Some(true) && said.checks.contains(&check.check);
            if turns {
                check.passed = Some(true);
            }
            turns
        })
        .map_err(FormError::Unwritten)?;
        for check in said.checks {
            if self.each_check().all(|held| held.check != *check) {
                let named = to_raw_value(&Check {
                    check: check.clone(),
                    files: Vec::new(),
                    named: true,
                    passed: Some(true),
                });
                self.checks.push(named.map_err(FormError::Unwritten)?);
            }
        }
        // The reason stood for a check that passes now.
        let is_past =
            turned > 0 && self.each_check().all(|check| check.passed == Some(true));
        if said.critical.is_some() || is_past {
            self.critical = said.critical.map(str::to_owned);
        }
        self.met.retain(|raw| {
            let held = raw.says::<String>().and_then(|held| held.parse().ok());
            held.is_none_or(|held: MetAnswer| {
                !said.met.iter().any(|one| one.is_of_same(&held))
            })
        });
        for one in said.met {
            let one = to_raw_value(&one.to_string());
            self.met.push(one.map_err(FormError::Unwritten)?);
        }
        if let Some(clone) = said.clone {
            // A later call may stand in another folder.
            let whole = path::absolute(clone).unwrap_or_else(|_| clone.to_owned());
            self.clone = Some(whole);
        }
        Ok(())
    }

    /// Whether it holds a word on what the reviewer's earlier reviews missed.
    pub fn has_met(&self) -> bool {
        !self.met.is_empty()
    }

    /// Lets go of the words on what earlier reviews missed that were said before the list of these was numbered anew for the last
    /// of so many `times`: their numbers name places in an earlier list.
    pub fn numbers_met_by(&mut self, times: usize) {
        if self.met_after != Some(times) {
            self.met.clear();
            self.met_after = Some(times);
        }
    }

    /// Holds of all that a call may say beside it what `before` holds, and nothing else.
    pub fn takes_beside_of(&mut self, before: ReviewForm) {
        let ReviewForm {
            checks,
            critical,
            met,
            met_after,
            clone,
            ..
        } = before;
        self.checks = checks;
        self.critical = critical;
        self.met = met;
        self.met_after = met_after;
        self.clone = clone;
    }

    /// What it holds of all that a call may say beside it, each as the call says it.
    pub fn beside(&self) -> Vec<String> {
        let passed = self.each_check().filter(|check| check.passed == Some(true));
        let passed: Vec<String> = passed.map(|check| check.check).collect();
        let checks =
            (!passed.is_empty()).then(|| format!("--checks {}", passed.join(",")));
        let critical = self.critical.as_ref();
        let critical = critical.map(|why| format!("--critical \"{why}\""));
        let met = self.met.iter().filter_map(|raw| raw.says::<String>());
        let met = met.map(|one| format!("--met \"{one}\""));
        let clone = self.clone.as_ref();
        let clone = clone.map(|clone| format!("--clone {}", clone.display()));
        let held = checks.into_iter().chain(critical).chain(met).chain(clone);
        held.collect()
    }

    fn each_check(&self) -> impl Iterator<Item = Check> {
        self.checks.iter().filter_map(|raw| raw.says())
    }
}

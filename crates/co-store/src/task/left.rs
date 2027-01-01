//! What the reviews of merged changes left open, by what becomes of each finding.

use std::collections::HashMap;

use co_core::{
    At,
    Became,
    ChangeName,
    Leftover,
    Mend,
    Raised,
    Severity,
    Tags,
    Verdict,
};
use indexmap::IndexMap;
use jiff::{
    Timestamp,
    civil::Date,
    tz::TimeZone,
};

use super::{
    Given,
    Task,
};

/// What a merged change left open.
#[derive(Clone, Debug)]
pub struct LeftBy<'t> {
    /// The change.
    pub change: ChangeName,
    /// When it merged.
    pub merged: At,
    /// Its findings that nobody ended and no row holds.
    pub findings: Vec<MergedFinding<'t>>,
}

/// A review of a change that merged.
#[derive(Clone, Debug)]
pub struct MergedReview<'t> {
    /// The change that brought it into the main branch: its own, or the one that it went into.
    pub change: ChangeName,
    /// When that merged.
    pub merged: At,
    /// The review.
    pub given: Given<'t>,
    /// Its findings that say how severe they are.
    pub findings: Vec<MergedFinding<'t>>,
}

impl MergedReview<'_> {
    /// The day of the merge, UTC.
    pub fn day(&self) -> Date {
        Timestamp::from(self.merged).to_zoned(TimeZone::UTC).date()
    }
}

/// A finding of a [`MergedReview`], whatever became of it.
#[derive(Clone, Debug)]
pub struct MergedFinding<'t> {
    /// How the lines after it name it.
    pub raised: Raised,
    /// What it says.
    pub tags: &'t Tags,
    /// How severe its reviewer calls it.
    pub severity: Severity,
    /// What its reviewer wanted to become of it.
    pub mend: Mend,
    /// The verdict that raised it.
    pub verdict: &'t Verdict,
    /// What a later review says that it became; none where none judged it.
    pub became: Option<&'t Became>,
    /// The line that names the row that holds it; none where no row does.
    pub held: Option<&'t Leftover>,
}

impl MergedFinding<'_> {
    /// Whether no later review ended it and no row holds it.
    pub fn is_left(&self) -> bool {
        self.became.is_none() && self.held.is_none()
    }

    /// Whether it waits for a row, where its change is one `of` that task. A closed one has no plan to take it: where another
    /// task `gathers` them, those wait that say so themselves, since it closed over the others.
    pub fn waits(&self, of: &Task, gathers: bool) -> bool {
        self.mend == Mend::Later
            && self.is_left()
            && (of.open() || gathers && self.tags.mend.is_some())
    }
}

impl Task {
    /// The reviews of its merged changes, in the order given.
    pub fn merged_reviews(&self) -> Vec<MergedReview<'_>> {
        // Two verdicts of a member may come in one second, on two changes: the change tells their findings apart.
        let held = self.held_in_rows().flat_map(|held| {
            let change = self.merges_with(held.url.of(self).first().into_owned());
            let findings = held.findings.iter();
            findings.map(move |one| ((change.clone(), one.clone()), held))
        });
        let held: HashMap<(ChangeName, Raised), &Leftover> = held.collect();
        let mut reviews: Vec<MergedReview<'_>> = Vec::new();
        // What a verdict judges was raised before it: a member's next one may come in the same second and name its own alike.
        let mut places: HashMap<(ChangeName, Raised), (usize, usize)> = HashMap::new();
        for given in self.verdicts() {
            let Some(change) = given.body.subject.of(self).first().change() else {
                continue;
            };
            let change = self.merges_with(change);
            for judged in &given.body.judged {
                let place = places.get(&(change.clone(), judged.raised.clone()));
                let found = place.and_then(|(review, at)| {
                    reviews.get_mut(*review)?.findings.get_mut(*at)
                });
                if let Some(found) = found {
                    found.became = Some(&judged.became);
                }
            }
            let Some(settled) =
                self.settled.get(&change).filter(|_| self.merged(&change))
            else {
                continue;
            };
            let numbered = (1..).zip(&given.body.findings);
            let findings = numbered.filter_map(|(finding, tags)| {
                let raised = Raised {
                    by: self.member_id(given.session).to_owned(),
                    at: given.at,
                    finding,
                };
                Some(MergedFinding {
                    tags,
                    severity: tags.severity?,
                    mend: tags.mends()?,
                    verdict: given.body,
                    became: None,
                    held: held.get(&(change.clone(), raised.clone())).copied(),
                    raised,
                })
            });
            let findings: Vec<MergedFinding<'_>> = findings.collect();
            for (at, one) in findings.iter().enumerate() {
                let key = (change.clone(), one.raised.clone());
                places.insert(key, (reviews.len(), at));
            }
            reviews.push(MergedReview {
                change,
                merged: settled.at,
                given,
                findings,
            });
        }
        reviews
    }

    /// The merged changes that left a finding of those that `counts` takes, with these findings, in the order of their first
    /// verdict with one; one that went into another counts as that one. None of a coworker's: its author mends what we told them.
    fn left(&self, counts: impl Fn(&MergedFinding<'_>) -> bool) -> Vec<LeftBy<'_>> {
        let mut left: IndexMap<ChangeName, LeftBy<'_>> = IndexMap::new();
        for review in self.merged_reviews() {
            let MergedReview {
                change,
                merged,
                findings,
                ..
            } = review;
            if self.is_coworkers(&change) {
                continue;
            }
            let mut findings = findings.into_iter().filter(&counts).peekable();
            if findings.peek().is_some() {
                let one = left.entry(change.clone()).or_insert_with(|| LeftBy {
                    change,
                    merged,
                    findings: Vec::new(),
                });
                one.findings.extend(findings);
            }
        }
        left.into_values().collect()
    }

    /// What its merged changes left open that is to be mended now: a person merged over it.
    pub fn left_for_now(&self) -> Vec<LeftBy<'_>> {
        self.left(|one| one.mend == Mend::Now && one.is_left())
    }

    /// What they left for later, as [`MergedFinding::waits`] says it.
    pub fn left_for_later(&self, gathers: bool) -> Vec<LeftBy<'_>> {
        self.left(|one| one.waits(self, gathers))
    }
}

//! What the reviews of merged changes left open, by what becomes of each finding.

use std::collections::HashMap;

use co_core::{
    At,
    Became,
    ChangeName,
    Leftover,
    Mend,
    Raised,
    Tags,
};
use indexmap::IndexSet;
use jiff::{
    Timestamp,
    civil::Date,
    tz::TimeZone,
};

use super::{
    Given,
    OpenFinding,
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
    pub findings: Vec<OpenFinding<'t>>,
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
}

impl MergedReview<'_> {
    /// The day of the merge, UTC.
    pub fn day(&self) -> Date {
        Timestamp::from(self.merged).to_zoned(TimeZone::UTC).date()
    }
}

/// A finding of a [`MergedReview`], whatever became of it.
#[derive(Clone, Copy, Debug)]
pub struct MergedFinding<'t> {
    /// What it says.
    pub tags: &'t Tags,
    /// What its reviewer wanted to become of it.
    pub mend: Mend,
    /// What a later review says that it became; none where none judged it.
    pub became: Option<&'t Became>,
    /// The line that names the row that holds it; none where no row does.
    pub held: Option<&'t Leftover>,
}

impl Task {
    /// How later lines name the finding of this number in the review `given`.
    fn raised(&self, given: &Given<'_>, finding: usize) -> Raised {
        Raised {
            by: self.member_id(given.session).to_owned(),
            at: given.at,
            finding,
        }
    }

    /// The reviews of its merged changes, in the order given.
    pub fn merged_reviews(&self) -> Vec<MergedReview<'_>> {
        let reviews = self.verdicts().filter_map(|given| {
            let change = given.body.subject.of(self).first().change()?;
            let change = self.merges_with(change);
            let merged = self.settled.get(&change)?.at;
            self.merged(&change).then_some(MergedReview {
                change,
                merged,
                given,
            })
        });
        reviews.collect()
    }

    /// The findings of each of `reviews` that say how severe they are, by its place there.
    pub fn merged_findings<'t>(
        &'t self,
        reviews: &[MergedReview<'t>],
    ) -> Vec<Vec<MergedFinding<'t>>> {
        let judged = self.verdicts().flat_map(|given| &given.body.judged);
        let became: HashMap<&Raised, &Became> =
            judged.map(|one| (&one.raised, &one.became)).collect();
        let held = self.held_in_rows();
        let held = held.flat_map(|held| held.findings.iter().map(move |one| (one, held)));
        let held: HashMap<&Raised, &Leftover> = held.collect();
        let findings = reviews.iter().map(|MergedReview { given, .. }| {
            let numbered = (1..).zip(&given.body.findings);
            let found = numbered.filter_map(|(finding, tags)| {
                let raised = self.raised(given, finding);
                Some(MergedFinding {
                    tags,
                    mend: tags.mends()?,
                    became: became.get(&raised).copied(),
                    held: held.get(&raised).copied(),
                })
            });
            found.collect()
        });
        findings.collect()
    }

    /// The merged changes that left a finding open of those that `counts` takes, with these findings, in the order of their
    /// first verdict with one; one that went into another counts as that one.
    fn left(&self, counts: impl Fn(&Tags) -> bool) -> Vec<LeftBy<'_>> {
        let mut changes: IndexSet<ChangeName> = IndexSet::new();
        for given in self.verdicts() {
            let mut counted = (1..)
                .zip(&given.body.findings)
                .filter(|(_, tags)| counts(tags))
                .peekable();
            if counted.peek().is_none() {
                continue;
            }
            let Some(change) = given.body.subject.of(self).first().change() else {
                continue;
            };
            let change = self.merges_with(change);
            // To fold the thread of each change whose findings stand in rows takes long.
            let held = self.left_over.get(&change);
            let is_held = |finding: usize| {
                let raised = self.raised(&given, finding);
                held.is_some_and(|held| held.contains(&raised))
            };
            if self.merged(&change) && !counted.all(|(number, _)| is_held(number)) {
                changes.insert(change);
            }
        }
        let left = changes.into_iter().filter_map(|change| {
            let mut findings = self.kept_findings(&change);
            findings.retain(|one| counts(one.tags));
            let merged = self.settled.get(&change)?.at;
            (!findings.is_empty()).then_some(LeftBy {
                change,
                merged,
                findings,
            })
        });
        left.collect()
    }

    /// What its merged changes left open that is to be mended now: a person merged over it.
    pub fn left_for_now(&self) -> Vec<LeftBy<'_>> {
        self.left(|tags| tags.mends() == Some(Mend::Now))
    }

    /// What they left for later. Of a closed task those alone that say so themselves: it closed over the others.
    pub fn left_for_later(&self) -> Vec<LeftBy<'_>> {
        let open = self.open();
        self.left(|tags| {
            tags.mends() == Some(Mend::Later) && (open || tags.mend.is_some())
        })
    }
}

//! The rounds of a review: each hand-in of the form ends one, and the next one's question asks its reviewer to look again. The
//! form holds which round is open, so whoever goes on with the review goes on there.

use std::{
    num::NonZeroUsize,
    path::Path,
};

use co_core::{
    At,
    ReviewRound,
    Worked,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Entries,
    Entry as _,
    FoundAt,
    Gaps,
    ReviewForm,
    WrongFields,
};
use crate::reading::Reading;

/// How far a review is that is asked in rounds.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rounds {
    /// When the open round began.
    since: At,
    /// The place of each finding that the form held as the last round ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held: Vec<String>,
    /// The rounds that ended.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ended: Vec<ReviewRound>,
}

/// What an entry says of itself where its reviewer took it back.
#[derive(Deserialize)]
pub(crate) struct TakenBack {
    pub(crate) withdrawn: Option<String>,
}

/// The fields of a finding or a component that say what it is about.
#[derive(Deserialize)]
struct Says {
    #[serde(rename = "where")]
    place: Option<String>,
    name: Option<String>,
    text: Option<String>,
    why: Option<String>,
}

impl Rounds {
    /// The first one, begun at `now`.
    pub(crate) fn begun(now: Timestamp) -> Rounds {
        Rounds {
            since: now.into(),
            held: Vec::new(),
            ended: Vec::new(),
        }
    }
}

impl Entries {
    /// The place of each finding; empty for one that names none.
    fn places(&self) -> Vec<String> {
        let places = self.findings.iter().map(|raw| {
            let found: Option<FoundAt> = raw.says();
            found.map(|found| found.place).unwrap_or_default()
        });
        places.collect()
    }

    /// How many findings their reviewer took back.
    fn taken_back(&self) -> usize {
        let taken = self.findings.iter().filter(|raw| {
            let said: Option<TakenBack> = raw.says();
            said.is_some_and(|said| said.withdrawn.is_some())
        });
        taken.count()
    }
}

impl ReviewForm {
    /// The number of its open round, from 1; none for a review that is not asked in rounds.
    pub fn open_round(&self) -> Option<usize> {
        self.rounds.as_ref().map(|rounds| rounds.ended.len() + 1)
    }

    /// Whether it holds a finding that its reviewer did not take back.
    pub fn has_findings(&self) -> bool {
        self.review.findings.len() > self.review.taken_back()
    }

    /// What its reviewer says of the change so far, and then how the change begins that lies beside the form at `path`: the words by
    /// which a memory is found that bears on them.
    pub fn in_words(&self, path: &Path) -> String {
        let Entries {
            findings,
            components,
            ..
        } = &self.review;
        let stands = findings.iter().filter(|raw| {
            let said: Option<TakenBack> = raw.says();
            said.is_none_or(|said| said.withdrawn.is_none())
        });
        let lines = stands.chain(components).filter_map(|raw| {
            let Says {
                place,
                name,
                text,
                why,
            } = raw.says()?;
            let parts: Vec<String> =
                [place, name, text, why].into_iter().flatten().collect();
            Some(format!("- {}\n", parts.join(": ")))
        });
        let said: String = lines.collect();
        let change = Reading::part(&ReviewForm::text(path), NonZeroUsize::MIN);
        let change = change.unwrap_or_else(|error| {
            tracing::warn!(%error, "co_review::form::rounds: the change beside a form does not read");
            None
        });
        let change = change.map(|part| part.text).unwrap_or_default();
        format!(
            "I hand in my review of {}. What I found, and what holds:\n{said}\nThe change:\n{change}",
            self.request
        )
    }

    /// What names its open round in the call that hands it in; empty where that call needs no number.
    pub fn names_round(&self) -> String {
        let round = self.open_round().filter(|round| *round > 1);
        round.map_or_else(String::new, |round| format!(" --round {round}"))
    }

    /// Since when its open round is under way.
    pub fn round_since(&self) -> Option<Timestamp> {
        self.rounds.as_ref().map(|rounds| rounds.since.into())
    }

    /// Ends its open round at `now`, in which its reviewer `worked` so much, and answers all that ended. Refused where a
    /// finding is gone that stood in it as the round before ended. None for a review that is not asked in rounds.
    pub fn ends_round(
        &mut self,
        now: Timestamp,
        worked: Option<Worked>,
    ) -> Result<Vec<ReviewRound>, WrongFields> {
        let Some(rounds) = &mut self.rounds else {
            return Ok(Vec::new());
        };
        let places = self.review.places();
        let mut left = places.clone();
        let mut gaps = Gaps::default();
        for place in &rounds.held {
            match left.iter().position(|one| one == place) {
                Some(at) => drop(left.swap_remove(at)),
                None => gaps.wrong(
                    ".findings",
                    format_args!(
                        "the finding at {place:?} is gone, and a round only adds: put it back as it was, with \
                         `\"withdrawn\": \"<why>\"` where you find it wrong now"
                    ),
                ),
            }
        }
        gaps.none_in(Some(()))?;
        let before: usize = rounds.ended.iter().map(|round| round.withdrawn).sum();
        let took = now.duration_since(rounds.since.into());
        rounds.ended.push(ReviewRound {
            found: left.len(),
            withdrawn: self.review.taken_back().saturating_sub(before),
            minutes: took.max(SignedDuration::ZERO).as_mins().unsigned_abs(),
            worked,
        });
        rounds.held = places;
        rounds.since = now.into();
        Ok(rounds.ended.clone())
    }
}

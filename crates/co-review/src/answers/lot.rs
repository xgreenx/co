//! The lot by which half of the pull requests are asked one question in place of the sets', and how many of each half a
//! review asked for changes.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use co_core::{At, Body, Decision, PullRequestRef, Refusal};
use co_store::store::ReadStore;
use co_store::task::Tasks as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{AnswerLog, RowBody, SetName};
use crate::company::{Company, CompanyError};
use crate::sets::Questions;

/// How long after its first review another one still counts for a request.
const COUNTED: Duration = Duration::from_hours(24);

/// The half a pull request is in.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Half {
    /// It is asked the sets' questions.
    Questions,
    /// It is asked the lot's one question in their place.
    OnceMore,
}

impl Half {
    /// The half that the name of its branch draws.
    pub(crate) fn of(branch: &str) -> Half {
        match Sha256::digest(branch.as_bytes())[0] >> 7 {
            0 => Half::Questions,
            _ => Half::OnceMore,
        }
    }
}

/// A pull request as the logs of all tasks hold it.
struct Drawn {
    half: Half,
    /// When it was first asked a question of its half; none where no set fits it.
    asked: Option<At>,
    /// Each verdict but its author's.
    reviews: Vec<(At, Decision)>,
}

/// The requests of one half.
#[derive(Debug, Default)]
struct Tally {
    /// Those that count, by their first review, each with whether a review asked for changes in time.
    counted: Vec<(At, bool)>,
    /// Those whose time after the first review still runs.
    running: usize,
    unreviewed: usize,
    /// Those asked only after their first review.
    late: usize,
    /// Those no set fits.
    unasked: usize,
}

impl Tally {
    fn add(&mut self, drawn: &Drawn, now: At) {
        let Some(asked) = drawn.asked else {
            self.unasked += 1;
            return;
        };
        let Some(first) = drawn.reviews.iter().map(|(at, _)| *at).min() else {
            self.unreviewed += 1;
            return;
        };
        let end = first + COUNTED;
        if asked >= first {
            self.late += 1;
        } else if now < end {
            self.running += 1;
        } else {
            let mut reviews = drawn.reviews.iter();
            let changes = reviews.any(|(at, decision)| *decision == Decision::Changes && *at <= end);
            self.counted.push((first, changes));
        }
    }
}

/// How the two halves stand.
#[derive(Debug)]
pub struct Halves {
    questions: Tally,
    once_more: Tally,
    /// How many of each half are compared, the first by their first review.
    each: usize,
}

impl fmt::Display for Halves {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let halves = [("questions", &self.questions), ("once more", &self.once_more)];
        let full = halves.iter().all(|(_, tally)| tally.counted.len() >= self.each);
        for (name, tally) in halves {
            writeln!(
                f,
                "{name}: {} of {} count; left out: {} within 24 hours of their first review, {} without a review, {} \
                 asked after it, {} that no question fits",
                tally.counted.len(),
                self.each,
                tally.running,
                tally.unreviewed,
                tally.late,
                tally.unasked
            )?;
            if full {
                let changes = tally.counted.iter().take(self.each).filter(|(_, changes)| *changes);
                writeln!(
                    f,
                    "  a review asked for changes within 24 hours of the first one: {} of the first {}",
                    changes.count(),
                    self.each
                )?;
            }
        }
        if !full {
            writeln!(f, "How many were asked for changes is told once both halves are full.")?;
        }
        Ok(())
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// How the halves of the lot stand, over the logs of all tasks; refused where the settings draw none.
    pub fn halves(&self) -> Result<Halves, CompanyError> {
        let questions = Questions::of(self.build)?;
        let Some(lot) = questions.as_ref().and_then(Questions::by_lot) else {
            return Err(Refusal::new("no lot is on: questions.toml holds no `by_lot`.").into());
        };
        let store = self.store.as_ref().snapshot()?;
        let listing = store.tasks()?;
        let mut drawn: HashMap<PullRequestRef, Drawn> = HashMap::new();
        for task in listing.iter() {
            for row in AnswerLog::rows(&store, &task.id, task.prs.keys())? {
                let RowBody::Asked(asked) = row.body else { continue };
                let Some(half) = asked.half else { continue };
                let one = drawn.entry(row.url).or_insert(Drawn {
                    half,
                    asked: None,
                    reviews: Vec::new(),
                });
                if asked.points.iter().any(|point| point.set != SetName::calls()) {
                    one.asked = Some(one.asked.map_or(row.at, |before| before.min(row.at)));
                }
            }
        }
        for task in listing.iter() {
            for event in &task.events {
                let Body::Verdict(verdict) = &event.body else { continue };
                let Some(pr) = verdict.subject.pull_request() else {
                    continue;
                };
                let author = task.prs.get(pr).map(String::as_str);
                if let Some(one) = drawn.get_mut(pr)
                    && author != Some(task.member_id(&event.session))
                {
                    one.reviews.push((event.at, verdict.decision));
                }
            }
        }
        let mut halves = Halves {
            questions: Tally::default(),
            once_more: Tally::default(),
            each: lot.each,
        };
        let now = At::from(self.store.as_ref().now());
        for one in drawn.values() {
            match one.half {
                Half::Questions => halves.questions.add(one, now),
                Half::OnceMore => halves.once_more.add(one, now),
            }
        }
        halves.questions.counted.sort_unstable();
        halves.once_more.counted.sort_unstable();
        Ok(halves)
    }
}

//! What the reader answers about a note, and what code makes of it: a verdict rests on look-ups that were made and
//! answered.

use std::collections::BTreeMap;

use serde::Deserialize;
use thiserror::Error;

use co_ledger::notes::{Quotation, Topic};
use co_usage::Tokens;

/// The schema of an [`Answer`], as `--json-schema` takes it.
pub(crate) const SCHEMA: &str = include_str!("answer.json");

/// The reader's answer to one question about the note.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// Whether the note passes.
    pub holds: bool,
    /// Why, in one line.
    pub why: String,
    /// The numbers of the look-ups that show it.
    pub proof: Vec<u32>,
}

/// The reader's word on one shown place where the note's event fired.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hit {
    /// The place's number, from 1.
    pub place: u32,
    /// Whether the note would have changed for the better what the agent did next.
    pub useful: bool,
    /// Why, in one line.
    pub why: String,
}

/// Words of the note put right.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// The words of the text, which stand in it once.
    pub was: String,
    /// What stands in their place.
    pub now: String,
    /// The number of the look-up that shows it.
    pub proof: u32,
    /// The line of that look-up's answer that shows it.
    pub quote: String,
}

/// The reader's answer. A question it did not reach, once another had turned the note away, is missing.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    /// Whether it says more than what we have already.
    pub new: Option<Check>,
    /// Whether a member would do something different with it.
    pub worth: Option<Check>,
    /// Whether its source says it.
    pub source: Option<Check>,
    /// Whether it is true today.
    pub today: Option<Check>,
    /// Whether no decision of the owner's speaks against it.
    pub decisions: Option<Check>,
    /// Whether it covers each note it replaces, or shows it wrong; asked only of a note that replaces one.
    pub replaces: Option<Check>,
    /// Whether its event comes when it is needed, or its question is what a member would ask. A no turns that down and
    /// not the note.
    pub moment: Option<Check>,
    /// Each shown place, useful or not.
    pub places: Vec<Hit>,
    /// The words that would make the event hit the act; empty when it does, or when none would.
    pub event: String,
    /// What the note is found by once its event or question is turned down; asked of every note, since the shown places
    /// can turn an event down where `moment` holds.
    pub topic: Topic,
    /// What a program or a changed default could do in its place; empty when none could.
    pub program: String,
    /// What is wrong with the note, in one sentence its writer can act on; empty when nothing is.
    pub say: String,
    /// What puts its text right; empty when it needs nothing, or when nothing of it is left.
    pub changes: Vec<Change>,
    /// Whether the text put right tells members to do the same as before, with every condition and exception of its
    /// source; asked only with `changes`.
    pub same: Option<Check>,
}

/// An event or a question turned down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turned {
    /// The topic and question the note is found by.
    pub topic: Topic,
    /// Why, and which words would make the event hit the act.
    pub why: String,
}

/// A text put right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mended {
    /// The new text.
    pub text: String,
    /// What was wrong with the old one.
    pub why: String,
}

/// Whether the note goes live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It does.
    Live {
        /// What it is found by in place of its own event or question; none when its own stands.
        turned: Option<Turned>,
        /// Its text put right; none when its own stands.
        mended: Option<Mended>,
    },
    /// It does not.
    Refused {
        /// Why, in one sentence its writer can act on.
        why: String,
        /// The text that would go live, for a note whose writer decides whether it still says what was meant.
        text: Option<String>,
    },
}

/// What an answer is held against.
#[derive(Clone, Copy, Debug)]
pub struct Session<'s> {
    /// The note's text.
    pub text: &'s str,
    /// Whether the note names an event.
    pub event: bool,
    /// Whether it replaces other notes.
    pub replaces: bool,
    /// The look-ups that were answered, by number.
    pub answered: &'s BTreeMap<u32, String>,
}

/// A note read: the verdict, and what the reading cost.
#[derive(Clone, Debug, PartialEq)]
pub struct Judged {
    /// The verdict.
    pub verdict: Verdict,
    /// The reader's whole answer.
    pub answer: Answer,
    /// The look-ups that were answered.
    pub looked: usize,
    /// The reading's tokens, at the cost claude counted.
    pub spent: Tokens,
}

/// Why an answer is no verdict. The note stays as it was, and can be read again.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum Unproved {
    /// It passes the note but left a question out.
    #[error("the reader passed the note without an answer on {0}")]
    Missing(&'static str),
    /// It names no answered look-up for what only a look-up shows.
    #[error("the reader names no look-up that was answered for {0}")]
    Bare(&'static str),
    /// It changes words the note does not hold, or holds more than once.
    #[error("the reader changes words that do not stand in the note once")]
    Unplaced,
    /// It turns the note away and does not say why.
    #[error("the reader turned the note away without a reason")]
    Silent,
}

impl Change {
    /// Whether it only leaves words out.
    fn shortens(&self) -> bool {
        let old: Vec<&str> = self.was.split_whitespace().collect();
        self.now.split_whitespace().all(|word| old.contains(&word))
    }

    /// Whether a line of its look-up's answer shows it.
    fn proved(&self, answered: &BTreeMap<u32, String>) -> bool {
        let quote = Quotation::of(&self.quote);
        self.shortens() || answered.get(&self.proof).is_some_and(|text| quote.stands_in(text))
    }
}

impl Answer {
    /// The questions, by name, and whether only a look-up answers each.
    fn checks(&self) -> [(&'static str, Option<&Check>, bool); 7] {
        [
            ("new", self.new.as_ref(), false),
            ("worth", self.worth.as_ref(), false),
            ("replaces", self.replaces.as_ref(), false),
            ("source", self.source.as_ref(), false),
            ("today", self.today.as_ref(), true),
            ("decisions", self.decisions.as_ref(), true),
            ("moment", self.moment.as_ref(), false),
        ]
    }

    /// Whether one of `questions` was answered with a no.
    fn denied(&self, questions: &[&str]) -> bool {
        self.checks()
            .iter()
            .any(|(name, check, _)| questions.contains(name) && check.is_some_and(|check| !check.holds))
    }

    /// What the note is found by in place of its own event or question; none when its own stands. An event stands on a
    /// yes and on at least half of the shown places.
    fn turned(&self) -> Result<Option<Turned>, Unproved> {
        let useful = self.places.iter().filter(|hit| hit.useful).count();
        let noise = useful * 2 < self.places.len();
        let Some(moment) = self.moment.as_ref().filter(|check| noise || !check.holds) else {
            return Ok(None);
        };
        let hits = match self.places.len() {
            0 => String::new(),
            shown => format!(" It helps at {useful} of {shown} places."),
        };
        let words = match self.event.trim() {
            "" => String::new(),
            words => format!(" Better: {words}"),
        };
        if self.topic.topic.trim().is_empty() || self.topic.question.trim().is_empty() {
            return Err(Unproved::Missing("topic"));
        }
        Ok(Some(Turned {
            topic: self.topic.clone(),
            why: format!("{}{hits}{words}", moment.why.trim()),
        }))
    }

    /// `text` with its changes; none without one.
    fn mended(&self, text: &str) -> Result<Option<String>, Unproved> {
        let change = |text: String, change: &Change| match text.matches(&change.was).count() {
            1 if !change.was.is_empty() => Ok(text.replace(&change.was, &change.now)),
            _ => Err(Unproved::Unplaced),
        };
        let mended = self.changes.iter().try_fold(text.to_owned(), change)?;
        Ok((!self.changes.is_empty()).then_some(mended))
    }

    /// Why the note is turned away, or what was wrong with its old text.
    fn said(&self) -> Result<String, Unproved> {
        match self.say.trim() {
            "" => Err(Unproved::Silent),
            say => Ok(say.to_owned()),
        }
    }

    /// The verdict, once each look-up it rests on was answered in `session`.
    ///
    /// A no on what the note is worth, or on what it replaces, turns it away. So does a no on whether it is new, unless
    /// its own event brings it. A no on its source, on today or on the decisions turns it away too, unless changes the
    /// look-ups show put its text right and it still tells members to do the same. A no on its moment turns down its
    /// event or question alone.
    pub fn verdict(&self, session: Session<'_>) -> Result<Verdict, Unproved> {
        let known = self.denied(&["new"]);
        let lost = self.denied(&["worth", "replaces"]) || (known && !session.event);
        let wrong = self.denied(&["source", "today", "decisions"]);
        let refused = lost || (wrong && self.changes.is_empty());
        for (name, check, looked) in self.checks() {
            let Some(check) = check else {
                match refused || (name == "replaces" && !session.replaces) {
                    true => continue,
                    false => return Err(Unproved::Missing(name)),
                }
            };
            let rests = !refused || !check.holds;
            if looked && rests && !check.proof.iter().any(|number| session.answered.contains_key(number)) {
                return Err(Unproved::Bare(name));
            }
        }
        if refused {
            return Ok(Verdict::Refused {
                why: self.said()?,
                text: None,
            });
        }
        let turned = self.turned()?;
        if let Some(new) = self.new.as_ref().filter(|new| !new.holds && turned.is_some()) {
            return Ok(Verdict::Refused {
                why: format!(
                    "We have it already, and its event does not bring it when it is needed: {}",
                    new.why.trim()
                ),
                text: None,
            });
        }
        let Some(text) = self.mended(session.text)? else {
            return Ok(Verdict::Live { turned, mended: None });
        };
        if !self.changes.iter().all(|change| change.proved(session.answered)) {
            return Err(Unproved::Bare("a change"));
        }
        let why = self.said()?;
        Ok(match self.same.as_ref().ok_or(Unproved::Missing("same"))?.holds {
            true => Verdict::Live {
                turned,
                mended: Some(Mended { text, why }),
            },
            false => Verdict::Refused { why, text: Some(text) },
        })
    }
}

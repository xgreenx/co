//! The way by situations: the step itself is held against the situations that stand beside the texts, by meaning and by words. Of the
//! nearest a small model leaves those that settle what the step settles.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    time::{
        Duration,
        Instant,
    },
};

use super::{
    Answered,
    Helpers,
    Look,
    Mind,
    Named,
    Question,
    Readable,
    Unanswered,
};
use crate::{
    described::Measure,
    finder::About,
};

/// What the model is told.
const SIFT: &str = include_str!("sift.md");
/// The characters of a step whose meaning is looked for: more do not fit into the search's model.
const MEANT: usize = 3_000;
/// How many of the nearest are sifted.
const SIFTED: usize = 20;
/// The constant of the rankings' sum: a text at place r adds 1 / (60 + r).
const FUSION: f64 = 60.0;
/// The characters by which a text without a description is sifted.
const BEGINS: usize = 300;

impl About {
    /// The words of the step: of a call what its input says, a line each, without the names of the fields.
    fn words(&self) -> Cow<'_, str> {
        match self {
            About::Call { input, .. } => input.values().join("\n").into(),
            About::Prompt(words) | About::Words(words) | About::Review(words) => {
                words.into()
            }
        }
    }
}

/// JSON whose end may be cut off, which no parser reads.
pub(crate) trait CutJson {
    /// Its strings in their order, at any depth, without the names of fields. One that is cut counts as far as it goes.
    fn values(&self) -> Vec<String>;
}

impl CutJson for str {
    fn values(&self) -> Vec<String> {
        let mut values = Vec::new();
        let mut rest = self;
        // Outside a string JSON has no quotation mark.
        while let Some((_, begun)) = rest.split_once('"') {
            let mut escaped = false;
            let end = begun.find(|letter| {
                let ends = letter == '"' && !escaped;
                escaped = letter == '\\' && !escaped;
                ends
            });
            let (said, after) = match end {
                Some(end) => (&begun[..end], &begun[end + 1..]),
                None if escaped => (&begun[..begun.len() - 1], ""),
                None => (begun, ""),
            };
            rest = after;
            if !rest.trim_start().starts_with(':') {
                let read = serde_json::from_str(&format!("\"{said}\""));
                values.push(read.unwrap_or_else(|_| said.to_owned()));
            }
        }
        values
    }
}

impl Readable {
    /// It for the sifting, as the one at `nth`.
    fn sifted(&self, nth: usize) -> String {
        let gist = match self.gist.is_empty() {
            true => self.text.words.chars().take(BEGINS).collect(),
            false => self.gist.clone(),
        };
        format!("{nth}. {gist}\n   Written for: {}", self.when.join(" / "))
    }
}

impl Look {
    /// The texts whose situations the step is in, `now` being the state of the work. What nobody sifted goes on as it was found.
    pub(crate) fn by_situations(
        &self,
        helpers: &dyn Helpers,
        now: &str,
        within: Duration,
    ) -> Result<Named, Unanswered> {
        let began = Instant::now();
        let step = self.about.words();
        // Nothing is near to no words, yet each ranking would name its first.
        if step.trim().is_empty() {
            return Ok(Named {
                places: Vec::new(),
                dollars: 0.0,
                lost: None,
            });
        }
        let lines = [
            (Measure::Meaning, step.chars().take(MEANT).collect()),
            (Measure::Words, step.into_owned()),
        ];
        let places = nearest(helpers.nearest(&self.texts, &lines, self.texts.len())?);
        if places.is_empty() {
            return Ok(Named {
                places,
                dollars: 0.0,
                lost: None,
            });
        }
        let listed = places.iter().zip(1..).filter_map(|(place, nth)| {
            self.texts.get(*place).map(|text| text.sifted(nth))
        });
        let listed: Vec<String> = listed.collect();
        let answer = helpers.ask(&Question {
            mind: Mind::Quick,
            long: SIFT.to_owned(),
            asks: format!("{now}\n\nThe memories:\n\n{}", listed.join("\n\n")),
            schema: None,
            within: within.saturating_sub(began.elapsed()),
        });
        Ok(match answer {
            Ok(Answered { text, dollars }) => Named {
                places: kept(&text, &places),
                dollars,
                lost: None,
            },
            Err(Unanswered { dollars, lost }) => Named {
                places,
                dollars,
                lost: Some(lost),
            },
        })
    }
}

/// The [`SIFTED`] places that stand best in all rankings together.
fn nearest(ranked: Vec<Vec<(usize, f32)>>) -> Vec<usize> {
    let mut sums: BTreeMap<usize, f64> = BTreeMap::new();
    for ranking in ranked {
        for (rank, (place, _)) in ranking.into_iter().enumerate() {
            *sums.entry(place).or_default() += 1.0 / (FUSION + rank as f64 + 1.0);
        }
    }
    let mut places: Vec<(usize, f64)> = sums.into_iter().collect();
    places.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    let first = places.into_iter().take(SIFTED);
    first.map(|(place, _)| place).collect()
}

/// Those of `places` whose numbers, from 1, stand in the last line of `answer`, in its order.
fn kept(answer: &str, places: &[usize]) -> Vec<usize> {
    let last = answer.trim().lines().last().unwrap_or_default();
    let numbers = last.split(|letter: char| !letter.is_ascii_digit());
    let numbers = numbers.filter_map(|number| number.parse::<usize>().ok());
    let mut kept = Vec::new();
    for place in numbers.filter_map(|nth| places.get(nth.checked_sub(1)?)) {
        if !kept.contains(place) {
            kept.push(*place);
        }
    }
    kept
}

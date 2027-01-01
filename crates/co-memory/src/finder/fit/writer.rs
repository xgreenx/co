//! The one filter behind the ways: a stronger model reads what they name whole beside the last steps, and keeps what bears.

use std::{
    cmp::Reverse,
    time::Duration,
};

use serde::Deserialize;

use super::{
    Answered,
    Bears,
    Helpers,
    Look,
    Mind,
    Question,
    Quoted as _,
    Unanswered,
};
use crate::described::Text;

/// What the model is told.
const PROMPT: &str = include_str!("writer.md");
/// The form of its answer.
const SCHEMA: &str = include_str!("writer.json");
/// The most characters of a text that it reads.
const GIVEN: usize = 6_000;
/// The least of 0 to 3 that a text has to be worth to be kept.
const ENOUGH: u8 = 2;
/// How many are kept at the most, the worthiest first.
const MOST: usize = 2;

#[derive(Deserialize)]
struct Weighed {
    memories: Vec<Weigh>,
}

#[derive(Deserialize)]
struct Weigh {
    /// The number of the text, from 1.
    n: usize,
    /// Whether what the worker was started with says the same already.
    #[serde(default)]
    told: bool,
    /// The words of the state by which the work goes against it; empty where it keeps to it.
    #[serde(default)]
    against: String,
    /// From 0 to 3: how much the worker should have read it for its next hour.
    worth: u8,
    /// The words of the text that say so.
    proof: String,
    say: String,
}

impl Weigh {
    /// Whether the worker needs it no more: it was started with the same, and keeps to it.
    fn is_kept_to(&self) -> bool {
        self.told && self.against.trim().is_empty()
    }
}

/// What the writer made of the texts that it read.
#[derive(Default)]
pub(crate) struct Kept {
    /// Those that bear on the work, the worthiest first.
    pub(crate) bears: Vec<Bears>,
    /// The ids of those that the worker was started with and keeps to.
    pub(crate) told: Vec<String>,
}

impl Look {
    /// Those of its texts at `places` that bear on the work at the state `now` by the model `writer`, without those that the worker was
    /// started with and keeps to, and what the answer cost.
    pub(crate) fn kept(
        &self,
        (helpers, writer): (&dyn Helpers, String),
        places: &[usize],
        now: &str,
        within: Duration,
    ) -> Result<(Kept, f64), Unanswered> {
        let texts = places.iter().filter_map(|place| self.texts.get(*place));
        let texts: Vec<&Text> = texts.map(|one| &one.text).collect();
        let read: Vec<String> = (1..)
            .zip(&texts)
            .map(|(n, text)| {
                let since = text.from.map(|from| format!(", {from}"));
                let words: String = text.words.trim().chars().take(GIVEN).collect();
                format!(
                    "MEMORY {n} ({}{}, holds for {}):\n{words}",
                    text.kind,
                    since.unwrap_or_default(),
                    text.reach
                )
            })
            .collect();
        let started = self.state.started();
        let started = started.passages(texts.iter().map(|text| text.words.as_str()));
        let started = match started.is_empty() {
            true => "none is known".to_owned(),
            false => started.join("\n"),
        };
        let Answered { text, dollars } = helpers.ask(&Question {
            mind: Mind::Strong(writer),
            long: PROMPT.to_owned(),
            asks: format!(
                "THE MEMORIES:\n\n{}\n\n\nPASSAGES OF WHAT THE WORKER WAS STARTED WITH:\n\n{started}\n\n\nTHE STATE OF THE WORK:\n\n{now}",
                read.join("\n\n")
            ),
            schema: Some(SCHEMA),
            within,
        })?;
        let Ok(Weighed { memories }) = serde_json::from_str(&text) else {
            return Err(Unanswered::unread(dollars));
        };
        let of = |n: usize| memories.iter().find(|weigh| weigh.n == n);
        let told = (1..)
            .zip(&texts)
            .filter(|(n, _)| of(*n).is_some_and(Weigh::is_kept_to))
            .map(|(_, text)| text.id.clone())
            .collect();
        let bears = (1..).zip(&texts).filter_map(|(n, text)| {
            let weigh = of(n)?;
            let holds = !weigh.is_kept_to()
                && weigh.worth >= ENOUGH
                && !weigh.say.trim().is_empty();
            (holds && text.words.line_of(&weigh.proof).is_some()).then(|| {
                let (words, say) = (weigh.proof.clone(), weigh.say.clone());
                let (id, key) = (text.id.clone(), text.key());
                (
                    weigh.worth,
                    Bears {
                        id,
                        key,
                        words,
                        say,
                    },
                )
            })
        });
        let mut bears: Vec<(u8, Bears)> = bears.collect();
        bears.sort_by_key(|(worth, _)| Reverse(*worth));
        let worthiest = bears.into_iter().take(MOST);
        let bears = worthiest.map(|(_, one)| one).collect();
        Ok((Kept { bears, told }, dollars))
    }
}

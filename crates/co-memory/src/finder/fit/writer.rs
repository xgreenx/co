//! The one filter behind the ways: a stronger model reads what they name whole beside the last steps, and keeps what bears.

use std::time::Duration;

use serde::Deserialize;

use super::{
    Answered,
    Bears,
    Graded,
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
/// What of 0 to 3 a text has to be worth to be kept: one that is worth less comes at too many steps that need nothing.
pub(crate) const ENOUGH: u8 = 3;
/// How many are kept at the most.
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

    /// What it is worth to the worker. One that is kept to is not enough to be shown, and rests as such: a step of the same kind that
    /// goes against it within the next calls is not weighed.
    fn grade(&self) -> u8 {
        match self.is_kept_to() {
            true => self.worth.min(ENOUGH - 1),
            false => self.worth,
        }
    }
}

/// The model's answer.
#[derive(Default)]
pub(crate) struct Judged {
    /// What bears on the work.
    pub bears: Vec<Bears>,
    /// The model's own grade of each text that it was given, by its id; none where it passed over one.
    pub grades: Vec<(String, Option<u8>)>,
    /// All that it was given, each with what it is worth to the worker.
    pub weighed: Vec<Graded>,
    /// The ids of those that the worker was started with and keeps to.
    pub told: Vec<String>,
    /// What the answer cost.
    pub dollars: f64,
}

impl Look {
    /// What the model `writer` says of its texts at `places` for the work at the state `now`.
    pub(crate) fn kept(
        &self,
        (helpers, writer): (&dyn Helpers, String),
        places: &[usize],
        now: &str,
        within: Duration,
    ) -> Result<Judged, Unanswered> {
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
        let weighs = (1..).map(|n| memories.iter().find(|weigh| weigh.n == n));
        let weighs: Vec<(&Text, Option<&Weigh>)> =
            texts.into_iter().zip(weighs).collect();
        let grades = weighs
            .iter()
            .map(|(text, weigh)| (text.id.clone(), weigh.map(|weigh| weigh.worth)));
        let weighed = weighs.iter().map(|(text, weigh)| Graded {
            id: text.id.clone(),
            key: text.key(),
            worth: weigh.map(Weigh::grade),
        });
        let told = weighs
            .iter()
            .filter(|(_, weigh)| weigh.is_some_and(Weigh::is_kept_to))
            .map(|(text, _)| text.id.clone());
        let bears = weighs.iter().filter_map(|(text, weigh)| {
            let weigh = (*weigh)?;
            let holds = weigh.grade() >= ENOUGH && !weigh.say.trim().is_empty();
            (holds && text.words.line_of(&weigh.proof).is_some()).then(|| Bears {
                id: text.id.clone(),
                key: text.key(),
                words: weigh.proof.clone(),
                say: weigh.say.clone(),
            })
        });
        Ok(Judged {
            bears: bears.take(MOST).collect(),
            grades: grades.collect(),
            weighed: weighed.collect(),
            told: told.collect(),
            dollars,
        })
    }
}

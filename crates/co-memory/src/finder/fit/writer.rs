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
    /// From 0 to 3: how much the worker should have read it for its next hour.
    worth: u8,
    /// The words of the text that say so.
    proof: String,
    say: String,
}

/// The model's answer.
pub(crate) struct Judged {
    /// What bears on the work.
    pub bears: Vec<Bears>,
    /// All that it was given, with its grades.
    pub weighed: Vec<Graded>,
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
        let Answered { text, dollars } = helpers.ask(&Question {
            mind: Mind::Strong(writer),
            long: PROMPT.to_owned(),
            asks: format!(
                "THE MEMORIES:\n\n{}\n\n\nTHE STATE OF THE WORK:\n\n{now}",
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
        let weighed = weighs.iter().map(|(text, weigh)| Graded {
            id: text.id.clone(),
            key: text.key(),
            worth: weigh.map(|weigh| weigh.worth),
        });
        let bears = weighs.iter().filter_map(|(text, weigh)| {
            let weigh = (*weigh)?;
            let holds = weigh.worth >= ENOUGH && !weigh.say.trim().is_empty();
            (holds && text.words.line_of(&weigh.proof).is_some()).then(|| Bears {
                id: text.id.clone(),
                key: text.key(),
                words: weigh.proof.clone(),
                say: weigh.say.clone(),
            })
        });
        Ok(Judged {
            bears: bears.take(MOST).collect(),
            weighed: weighed.collect(),
            dollars,
        })
    }
}

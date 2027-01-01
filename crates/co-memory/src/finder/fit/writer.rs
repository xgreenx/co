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
    /// What goes wrong in the step for a worker who never reads it; empty where nothing does.
    without: String,
    /// From 0 to 3: how surely the step goes wrong without it.
    worth: u8,
    /// The words of the text that say so.
    proof: String,
    say: String,
}

impl Look {
    /// Those of its texts at `places` that bear on the work at the state `now` by the model `writer`, the worthiest first, and what the
    /// answer cost.
    pub(crate) fn kept(
        &self,
        (helpers, writer): (&dyn Helpers, String),
        places: &[usize],
        now: &str,
        within: Duration,
    ) -> Result<(Vec<Bears>, f64), Unanswered> {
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
        let bears = (1..).zip(&texts).filter_map(|(n, text)| {
            let weigh = memories.iter().find(|weigh| weigh.n == n)?;
            let says = [&weigh.without, &weigh.say];
            let holds =
                weigh.worth >= ENOUGH && says.iter().all(|part| !part.trim().is_empty());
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
        Ok((worthiest.map(|(_, one)| one).collect(), dollars))
    }
}

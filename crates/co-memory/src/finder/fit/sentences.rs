//! The way by sentences: a small model says in a few sentences what the worker is doing and comes to next, in the form in which the
//! situations stand beside the texts. Of the texts whose situations are nearest to each sentence it then leaves those that change what
//! the worker does.

use std::{
    collections::BTreeMap,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::ScopedAnswer as _;
use co_session::last::{
    Last,
    LastSteps,
};
use serde::Deserialize;

use super::{
    Answered,
    Cause,
    Helpers,
    Look,
    Lost,
    Mind,
    Named,
    Question,
    Readable,
    Unanswered,
    WorkState,
    state::Clipped as _,
};
use crate::{
    described::{
        Holds,
        Measure,
    },
    finder::About,
};

/// What the model is told that writes the sentences.
const SAYS: &str = include_str!("sentences.md");
/// What the model is told that weighs the texts.
const WEIGHS: &str = include_str!("weigh.md");
/// How many weigh at once.
const WEIGHERS: usize = 3;
/// How many questions it asks at the most.
pub(crate) const QUESTIONS: usize = 1 + WEIGHERS;
/// How many of the nearest texts count for each sentence.
const NEAR: usize = 3;
/// The same at a plan, at the end of a turn and at a review, where more of the work is in sight.
const NEAR_WHOLE: usize = 5;
/// The characters of the conversation's end that a model reads.
const TALK: usize = 9_000;
/// The characters of all that the worker changed.
const CHANGED: usize = 16_000;
/// The steps before these never fit into [`TALK`].
const STEPS: usize = 400;
/// The characters of a text that is weighed.
const WEIGHED: usize = 700;
/// The tool that hands in a plan.
const PLANS: &str = "ExitPlanMode";
/// The tools that change a file.
const CHANGES: [&str; 3] = ["Edit", "Write", "NotebookEdit"];
/// The tools that change nothing: nothing is looked for at their calls.
const ONLY_LOOK: [&str; 13] = [
    "Read",
    "Grep",
    "Glob",
    "LS",
    "LSP",
    "WebFetch",
    "WebSearch",
    "ToolSearch",
    "NotebookRead",
    "TodoWrite",
    "TaskList",
    "TaskGet",
    "TaskOutput",
];
/// Stands below a text that asked for a single act.
const ONCE: &str = "\n(This looks like an order for one act. It may be done long since: show it only if the worker is at that very act, or \
                    would undo it.)";

/// The model's sentences.
#[derive(Deserialize)]
struct Said {
    acts: Vec<String>,
}

impl Said {
    /// Those in `answer`, whatever stands around the JSON.
    fn read(answer: &str) -> Option<Said> {
        let (from, to) = (answer.find('{')?, answer.rfind('}')?);
        serde_json::from_str(answer.get(from..=to)?).ok()
    }
}

/// The texts that are searched.
struct Guides {
    /// The place of each in the look's texts.
    places: Vec<usize>,
    /// Each with its situations alone.
    texts: Vec<Readable>,
}

/// A text that is near to a sentence.
struct Near<'l> {
    /// Its place in the look's texts.
    place: usize,
    text: &'l Readable,
    /// The sentence that it is nearest to.
    sentence: &'l str,
    score: f32,
}

impl About {
    /// Whether it is a call that changes nothing.
    fn only_looks(&self) -> bool {
        matches!(self, About::Call { tool, .. } if ONLY_LOOK.contains(&tool.as_str()))
    }

    /// How many texts count for each sentence.
    fn near(&self) -> usize {
        match self {
            About::Call { tool, .. } if tool != PLANS => NEAR,
            About::Prompt(_) => NEAR,
            About::Call { .. } | About::Words(_) | About::Review(_) => NEAR_WHOLE,
        }
    }
}

impl WorkState {
    /// It with the step `about`, as the questions of this way have it. The models were tried with these very words: a call that
    /// ended stands there as one that is about to run.
    fn scene(&self, about: &About) -> String {
        let steps = match about {
            // What the worker changed may lie far back.
            About::Words(_) | About::Review(_) => usize::MAX,
            About::Call { .. } | About::Prompt(_) => STEPS,
        };
        let LastSteps {
            mut steps, folder, ..
        } = self.last(steps);
        // The hook of a prompt runs before its line is written.
        if let About::Prompt(words) = about
            && !matches!(steps.last(), Some(Last::Told(told)) if told == words)
        {
            steps.push(Last::Told(words.clone()));
        }
        let mut parts = vec![format!(
            "Role: {}. Folder: {}. Time: {}.",
            self.role.as_deref().unwrap_or("a member"),
            folder.as_deref().unwrap_or("not known"),
            self.at
        )];
        let talk = talk(&steps);
        if !talk.is_empty() {
            parts.push(format!(
                "<last steps, the newest at the end>\n{talk}\n</last steps>"
            ));
        }
        parts.push(match about {
            About::Call { tool, input, .. } if tool == PLANS => format!(
                "The worker has written this plan and is about to begin with it. Name the situations that its steps lead into:\n{}",
                input.clipped(9_000)
            ),
            About::Call { tool, input, .. } => format!(
                "The worker is about to run this now:\n{tool} {}",
                input.clipped(5_000)
            ),
            About::Prompt(_) => "The worker was just told the last thing above and begins to act on it.".to_owned(),
            About::Words(words) | About::Review(words) => format!(
                "The worker is about to hand in the work or to end their turn with an answer. Name the situations that the change and the \
                 answer show them to be in. The change:\n{}\n\nThe answer with which they are about to end their turn:\n{}",
                changes(&steps),
                words.clipped(5_000)
            ),
        });
        parts.join("\n\n")
    }
}

/// The end of the conversation `steps`, as much of it as [`TALK`] holds.
fn talk(steps: &[Last]) -> String {
    let mut left = TALK;
    let newest = steps.iter().rev().map(|step| match step {
        Last::Told(words) => format!("Told: {}", words.clipped(1_200)),
        Last::Said(words) => format!("Worker: {}", words.clipped(1_200)),
        Last::Called { tool, input } => {
            format!("Worker runs {tool}: {}", input.clipped(900))
        }
        Last::Got { text, .. } => format!("It printed: {}", text.clipped(500)),
    });
    let fits = newest.take_while(|said| {
        let rest = left.checked_sub(said.chars().count());
        left = rest.unwrap_or(0);
        rest.is_some()
    });
    let mut said: Vec<String> = fits.collect();
    said.reverse();
    said.join("\n")
}

/// What the worker changed in `steps`, the last [`CHANGED`] characters of it.
fn changes(steps: &[Last]) -> String {
    let inputs = steps.iter().filter_map(|step| match step {
        Last::Called { tool, input } if CHANGES.contains(&tool.as_str()) => {
            Some(input.clipped(3_000))
        }
        _ => None,
    });
    let all = inputs.collect::<Vec<_>>().join("\n");
    let before = all.chars().count().saturating_sub(CHANGED);
    all.chars().skip(before).collect()
}

impl Near<'_> {
    /// It for the weighing, as the one at `nth`.
    fn weighed(&self, nth: usize) -> String {
        let Readable { text, holds, .. } = self.text;
        let words = match &text.says {
            Some(says) => {
                let since = text.from.map(|from| format!(", {from}"));
                let since = since.unwrap_or_default();
                format!(
                    "The owner{since}: \"{}\"\nSettles: {}",
                    says.words, says.settles
                )
            }
            None => text.words.clone(),
        };
        let once = if *holds == Some(Holds::Once) {
            ONCE
        } else {
            ""
        };
        format!(
            "<memory n=\"{nth}\" found for=\"{}\">\n{}\n(for {}){once}\n</memory>",
            self.sentence,
            words.clipped(WEIGHED),
            text.reach
        )
    }
}

impl Look {
    /// The texts whose situations are nearest to what a model says of the step, and which change what the worker does. What nobody
    /// weighed is not named.
    pub(crate) fn by_sentences(
        &self,
        helpers: &dyn Helpers,
        within: Duration,
    ) -> Result<Named, Unanswered> {
        let began = Instant::now();
        let none = |dollars| Named {
            places: Vec::new(),
            dollars,
            lost: None,
        };
        let guides = self.guides();
        if self.about.only_looks() || guides.texts.is_empty() {
            return Ok(none(0.0));
        }
        let scene = self.state.scene(&self.about);
        let Answered { text, mut dollars } = helpers.ask(&Question {
            mind: Mind::Quick,
            long: SAYS.to_owned(),
            asks: scene.clone(),
            schema: None,
            within,
        })?;
        let Said { acts } =
            Said::read(&text).ok_or_else(|| Unanswered::unread(dollars))?;
        let near = self
            .near(helpers, &guides, &acts)
            .map_err(|error| Unanswered {
                dollars: dollars + error.dollars,
                ..error
            })?;
        let near: Vec<(usize, &Near<'_>)> = (1..)
            .zip(&near)
            .filter(|(_, one)| !self.without.contains(&one.text.text.id))
            .collect();
        // One that rests is named for the report alone, so nobody is paid to weigh it again.
        let (rests, near): (Vec<_>, Vec<_>) = near
            .into_iter()
            .partition(|(_, one)| self.rests.contains(&one.text.text.id));
        let rests = rests.into_iter().map(|(_, one)| one.place);
        if near.is_empty() {
            return Ok(Named {
                places: rests.collect(),
                ..none(dollars)
            });
        }
        let left = within.saturating_sub(began.elapsed());
        let answers: Vec<_> = thread::scope(|scope| {
            // The nearest are dealt out, so a part that is late loses not all of them.
            let asked = (0..WEIGHERS.min(near.len())).map(|first| {
                let part = near.iter().skip(first).step_by(WEIGHERS);
                let part: Vec<String> =
                    part.map(|(nth, one)| one.weighed(*nth)).collect();
                let question = Question {
                    mind: Mind::Quick,
                    long: WEIGHS.to_owned(),
                    asks: format!(
                        "{scene}\n\nThe memories found:\n\n{}",
                        part.join("\n\n")
                    ),
                    schema: None,
                    within: left,
                };
                scope.spawn(move || helpers.ask(&question))
            });
            let asked: Vec<_> = asked.collect();
            asked.into_iter().map(|asked| asked.joined()).collect()
        });
        let mut kept = Vec::new();
        let mut lost = None;
        let mut heard = false;
        for (first, answer) in answers.into_iter().enumerate() {
            match answer {
                Ok(answered) => {
                    dollars += answered.dollars;
                    let verdicts = verdicts(&answered.text);
                    if verdicts.is_empty() {
                        lost = Some(Lost::Failed(Cause::Unread));
                        continue;
                    }
                    heard = true;
                    let part = near.iter().skip(first).step_by(WEIGHERS);
                    kept.extend(part.filter(|(nth, _)| verdicts.contains(&(*nth, true))));
                }
                Err(error) => {
                    dollars += error.dollars;
                    lost = Some(error.lost);
                }
            }
        }
        // What the others weighed is named all the same, and the loss is told beside it.
        if let (Some(lost), false) = (lost, heard) {
            return Err(Unanswered { lost, dollars });
        }
        kept.sort_by_key(|(nth, _)| *nth);
        Ok(Named {
            places: kept
                .into_iter()
                .map(|(_, one)| one.place)
                .chain(rests)
                .collect(),
            dollars,
            lost,
        })
    }

    /// The texts that a sentence can be held against: each has a situation and guides later work.
    fn guides(&self) -> Guides {
        let guide = self.texts.iter().enumerate();
        let guide = guide
            .filter(|(_, one)| !one.when.is_empty() && one.holds != Some(Holds::Past));
        let (places, texts): (Vec<usize>, Vec<Readable>) = guide
            .map(|(place, one)| {
                let mut one = one.clone();
                // What its writer said of when it matters is in another form.
                one.text.moments.clear();
                (place, one)
            })
            .unzip();
        Guides { places, texts }
    }

    /// Those of `guides` that are nearest to each of `sentences` by their situations alone, every one once, the nearest first.
    fn near<'l>(
        &'l self,
        helpers: &dyn Helpers,
        guides: &Guides,
        sentences: &'l [String],
    ) -> Result<Vec<Near<'l>>, Unanswered> {
        let Guides { places, texts } = guides;
        if sentences.is_empty() {
            return Ok(Vec::new());
        }
        let lines: Vec<(Measure, String)> = sentences
            .iter()
            .map(|sentence| (Measure::Meaning, sentence.clone()))
            .collect();
        let found = helpers.nearest(texts, &lines, self.about.near())?;
        let mut best: BTreeMap<usize, Near<'l>> = BTreeMap::new();
        for (sentence, ranking) in sentences.iter().zip(found) {
            for (nth, score) in ranking {
                let Some(place) = places.get(nth).copied() else {
                    continue;
                };
                let Some(text) = self.texts.get(place) else {
                    continue;
                };
                if best.get(&place).is_none_or(|one| one.score < score) {
                    best.insert(
                        place,
                        Near {
                            place,
                            text,
                            sentence,
                            score,
                        },
                    );
                }
            }
        }
        let mut near: Vec<Near<'l>> = best.into_values().collect();
        near.sort_by(|a, b| b.score.total_cmp(&a.score));
        Ok(near)
    }
}

/// Each number that `answer` judges, and whether it says yes: a line for each, `<number> | no | <why>` or
/// `<number> | yes | <the act> | <what changes>`.
fn verdicts(answer: &str) -> Vec<(usize, bool)> {
    let lines = answer.lines().filter_map(|line| {
        let mut cells = line.split('|').map(str::trim);
        let (nth, says) = (cells.next()?, cells.next()?);
        cells.next()?;
        let says = match says {
            "yes" => true,
            "no" => false,
            _ => return None,
        };
        Some((nth.parse().ok()?, says))
    });
    lines.collect()
}

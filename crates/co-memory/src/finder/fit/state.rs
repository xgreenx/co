//! The state of the work at a step, in words for a model.

use std::path::PathBuf;

use co_session::{
    last::{
        Last,
        LastSteps,
    },
    session::Thread,
    transcript::Transcript,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::super::About;

/// How many of the last steps a model reads.
pub(crate) const STEPS: usize = 16;
/// How many of the last words that the worker was told: they say where its work goes.
const TOLD: usize = 3;

/// Where the work stands at a step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkState {
    /// The worker's role.
    pub role: Option<String>,
    /// Who of the conversation works.
    pub thread: Thread,
    /// The transcript; none before the first line of a conversation.
    pub transcript: Option<PathBuf>,
    /// How long it was at the step.
    pub length: u64,
    /// When the step came.
    pub at: Timestamp,
}

/// The characters that a text may take, from its two ends.
pub(crate) trait Clipped {
    fn clipped(&self, most: usize) -> String;
}

impl Clipped for str {
    fn clipped(&self, most: usize) -> String {
        let text = self.trim();
        let length = text.chars().count();
        if length <= most {
            return text.to_owned();
        }
        let begins: String = text.chars().take(most * 2 / 3).collect();
        let ends: String = text.chars().skip(length - most / 3).collect();
        format!("{begins} […] {ends}")
    }
}

impl WorkState {
    /// The `most` last steps before it, and the last words that the worker was told; none of a transcript that does not read.
    pub(crate) fn last(&self, most: usize) -> LastSteps {
        let last = self.transcript.clone().map(|path| {
            Transcript::at(path).last_steps(&self.thread, self.length, most, TOLD)
        });
        let last = last.transpose().unwrap_or_else(|error| {
            tracing::warn!(%error, "co memory: the last steps do not read");
            None
        });
        last.unwrap_or_default()
    }

    /// It with the step `about`, whose `last` steps before it may be empty.
    pub(crate) fn told(&self, about: &About, last: LastSteps) -> String {
        let LastSteps {
            steps,
            told,
            folder,
        } = last;
        let event = match about {
            About::Call { .. } => "a call just ended",
            About::Prompt(_) => "it was told something",
            About::Words(_) => "it ended its turn",
            About::Review(_) => {
                "it hands in its review of a change, to which it can still add a finding"
            }
        };
        let mut parts = vec![format!(
            "The worker: {}, in the folder {}. Now: {event}, {}.",
            self.role.as_deref().unwrap_or("a member"),
            folder.as_deref().unwrap_or("not known"),
            self.at
        )];
        if !told.is_empty() {
            let told: Vec<String> =
                told.iter().map(|words| words.clipped(2_000)).collect();
            parts.push(format!(
                "WHAT IT WAS TOLD, the newest last:\n{}",
                told.join("\n---\n")
            ));
        }
        if !steps.is_empty() {
            let steps: Vec<String> = steps
                .iter()
                .map(|step| match step {
                    Last::Told(words) => format!("TOLD: {}", words.clipped(1_200)),
                    Last::Said(words) => format!("SAYS: {}", words.clipped(1_200)),
                    Last::Called { tool, input } => {
                        format!("CALLS {tool}: {}", input.clipped(1_500))
                    }
                    Last::Got { text, failed } => {
                        let got = if *failed { "FAILED" } else { "GOT" };
                        format!("{got}: {}", text.clipped(600))
                    }
                })
                .collect();
            parts.push(format!(
                "ITS LAST STEPS, the newest last:\n{}",
                steps.join("\n")
            ));
        }
        parts.push(match about {
            About::Call {
                tool,
                input,
                failed,
                ..
            } => format!(
                "THE CALL THAT JUST ENDED{}:\n{tool} {}",
                if *failed { ", which failed" } else { "" },
                input.clipped(6_000)
            ),
            About::Prompt(words) => {
                format!("WHAT IT IS TOLD NOW:\n{}", words.clipped(6_000))
            }
            About::Words(words) => {
                format!("WHAT IT SAYS NOW:\n{}", words.clipped(6_000))
            }
            About::Review(words) => {
                format!("THE REVIEW THAT IT HANDS IN:\n{}", words.clipped(6_000))
            }
        });
        parts.join("\n\n")
    }
}

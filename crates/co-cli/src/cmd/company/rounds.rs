//! `co verdict <link> --round <n>`: a review that is asked in rounds hands its form in after each, reads the next question, and
//! records its verdict with the last.

use std::{
    fmt,
    path::Path,
};

use co_core::{
    PullRequestRef,
    Worked,
};
use co_session::transcript::Transcript;
use jiff::Timestamp;

use crate::cmd::hook::{
    call::{
        ToolCall,
        ToolInput,
    },
    post::Conversation,
    searched::Searches as _,
};

/// The questions of a review of `pr`, each of which opens a round after the first. The last one has the findings sorted, so a
/// form without any is not asked it.
pub(crate) struct Questions<'q> {
    pub(crate) pr: &'q PullRequestRef,
    /// The file of its form.
    pub(crate) form: &'q Path,
    /// What the form holds of all that a call says beside it.
    pub(crate) beside: Vec<String>,
    /// Whether the form holds a finding.
    pub(crate) has_findings: bool,
    /// What the settings ask.
    pub(crate) texts: Vec<String>,
}

impl Questions<'_> {
    /// The one that opens `round`; none for the first, and past the last.
    pub(crate) fn opens(&self, round: usize) -> Option<Question<'_>> {
        let of = self.texts.len() + 1;
        if round == of && !self.has_findings {
            return None;
        }
        Some(Question {
            pr: self.pr,
            form: self.form,
            beside: &self.beside,
            round,
            of,
            text: self.texts.get(round.checked_sub(2)?)?,
        })
    }
}

/// The question of a round, as its reviewer reads it.
pub(crate) struct Question<'q> {
    pr: &'q PullRequestRef,
    form: &'q Path,
    beside: &'q [String],
    round: usize,
    /// How many rounds the review has.
    of: usize,
    text: &'q str,
}

impl fmt::Display for Question<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Question {
            pr,
            form,
            beside,
            round,
            of,
            text,
        } = self;
        let ends = match of - round {
            0 => "It is the last, and records your verdict.",
            1 => {
                "Another question comes after it where the form holds a finding; else it records your verdict."
            }
            _ => "Another question comes after it.",
        };
        let beside = match beside {
            [] => String::new(),
            held => format!(
                "\nFor the verdict it holds what your calls said: `{}`. Say none of it again; what is wrong now, change there.",
                held.join("`, `")
            ),
        };
        writeln!(
            f,
            "Round {round} of {of} of your review of {pr}. No verdict is recorded yet, and nobody is told of one. Your form keeps \
             all that you wrote: {}{beside}\n\n{}\n\nA round only adds findings. One that you find wrong now stays in the form with \
             `\"withdrawn\": \"<why>\"`, and nobody else reads it. Then hand the form in: `co verdict {pr} --round {round} \
             --last`. {ends}",
            form.display(),
            text.trim()
        )
    }
}

impl crate::Company<'_> {
    /// What its member did in its conversation from `since` on; none where that does not read, logged.
    pub(crate) fn worked(&self, since: Timestamp) -> Option<Worked> {
        let conversation = Conversation::of_env(self.env())?;
        let id = conversation.as_str().parse().ok()?;
        let projects = self.home().ok()?.claude_projects();
        let calls = Transcript::of_session(&projects, &id)
            .and_then(|found| found.map(|one| one.calls::<ToolInput>(since)).transpose());
        let calls = calls.unwrap_or_else(|error| {
            tracing::warn!(%error, "co_cli::cmd::company::rounds: what the round took is not known");
            None
        });
        let calls = calls.flatten()?;
        let mut worked = Worked {
            steps: calls.answers,
            ..Worked::default()
        };
        for called in calls.calls {
            let call = ToolCall {
                tool_name: called.tool,
                tool_input: called.input,
                ..ToolCall::default()
            };
            worked.code += usize::from(call.reads_by_name());
            worked.searched += usize::from(call.searches());
        }
        Some(worked)
    }
}

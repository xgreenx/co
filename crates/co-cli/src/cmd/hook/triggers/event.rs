//! What a trigger can fire on: a tool call, a company message, a prompt, or the reply before it.

use std::sync::LazyLock;

use co_core::pattern;
use regex::Regex;

use crate::cmd::hook::triggers::called::Call;

/// Where a company message starts in a text that carries some: its header line.
static HEADER: LazyLock<Regex> = pattern!(r"(?m)^M-\d+ from [\w-]+ to ");

/// What a trigger can fire on.
pub(crate) enum Event {
    /// A tool call, at the line of its result.
    Call {
        /// The line of the call.
        line: usize,
        /// The line of its result.
        delivered: usize,
        /// The call and its output.
        call: Box<Call>,
    },
    /// A company message, at the line that carries it.
    Message {
        /// Its line.
        line: usize,
        /// Its header line, then its text.
        text: String,
    },
    /// A person's prompt.
    Prompt {
        /// Its line.
        line: usize,
        /// Its words.
        text: String,
    },
    /// The last words before a person's prompt.
    Reply {
        /// Their line.
        line: usize,
        /// The line of the prompt.
        delivered: usize,
        /// The words.
        text: String,
    },
}

impl Event {
    /// The company messages in `text`, which stands at `line`, each without the marks that quote its lines.
    pub(crate) fn messages(text: &str, line: usize) -> Vec<Event> {
        let starts: Vec<usize> = HEADER
            .find_iter(text)
            .map(|header| header.start())
            .collect();
        let ends = starts.iter().skip(1).copied().chain([text.len()]);
        let said = |message: &str| {
            let lines = message
                .lines()
                .map(|line| line.strip_prefix("> ").unwrap_or(line));
            lines.collect::<Vec<_>>().join("\n")
        };
        starts
            .iter()
            .zip(ends)
            .filter_map(|(start, end)| text.get(*start..end))
            .map(|message| Event::Message {
                line,
                text: said(message),
            })
            .collect()
    }
}

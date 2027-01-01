//! What fires a rule: each kind of trigger, and the event it fires on.

use std::slice;

use co_core::Repo;
use co_store::Row;
use co_sys::Bytes;
use serde::Deserialize;

use crate::cmd::hook::triggers::{
    event::Event,
    number::BareNumber,
    pattern::Pattern,
    sleep::Length,
};

/// What fires a rule.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// A tool call that touches Rust, by `co hook post`'s own test, or a row whose files are of Rust.
    Rust,
    /// A row whose work is in this repository, as its chat comes to it: its files name it, or its task has no other. A replay
    /// knows no row, so it never fires there.
    Row(Repo),
    /// A pattern found in a tool call's name, or in a path, pattern, skill, search or command line the call names.
    Call(Pattern),
    /// A pattern found in the path of the file a tool wrote.
    Wrote(Pattern),
    /// A pattern found in what a tool writes to a program's file, or in a command line.
    Program(Pattern),
    /// A pattern found in a tool's output, a failed call's too.
    Output(Pattern),
    /// A pattern found in a company message: its header line, then its text.
    Message(Pattern),
    /// A pattern found in a person's prompt.
    Prompt(Pattern),
    /// A command that sleeps this long or longer while the turn waits for it.
    Sleep(Length),
    /// An error that shows a word zsh cut, as it read `$VAR:` as a modifier.
    CutVariable,
    /// A build, or a look at the disk, while the disk has fewer GB free than this. A replay does not know the space,
    /// so it never fires there.
    DiskUnder(u64),
    /// An output too long for the conversation, which went to a file.
    LongOutput,
    /// A reply to a person that names a pull request without its link.
    BareNumber,
    /// The Mac's battery, without power, down to one of these percents. A replay does not know it, so it never fires
    /// there.
    Battery(Vec<u8>),
    /// Power that is back, for a conversation told of the battery. It never fires in a replay.
    PowerBack,
}

impl Trigger {
    /// Whether it fires at a call, a row or a company message, the events that bring a rule's file.
    pub(crate) fn brings_a_file(&self) -> bool {
        !matches!(
            self,
            Trigger::Prompt(_)
                | Trigger::BareNumber
                | Trigger::Battery(_)
                | Trigger::PowerBack
        )
    }

    /// The pattern it looks for.
    pub(crate) fn pattern(&self) -> Option<&Pattern> {
        match self {
            Trigger::Call(pattern)
            | Trigger::Wrote(pattern)
            | Trigger::Program(pattern)
            | Trigger::Output(pattern)
            | Trigger::Message(pattern)
            | Trigger::Prompt(pattern) => Some(pattern),
            Trigger::Rust
            | Trigger::Row(_)
            | Trigger::Sleep(_)
            | Trigger::CutVariable
            | Trigger::DiskUnder(_)
            | Trigger::LongOutput
            | Trigger::BareNumber
            | Trigger::Battery(_)
            | Trigger::PowerBack => None,
        }
    }

    /// Whether the trigger fires as the chat of `row` comes to it, a row of a task in `repos`.
    pub(crate) fn fires_at(&self, row: &Row, repos: &[Repo]) -> bool {
        match self {
            Trigger::Rust => row.holds_rust(),
            Trigger::Row(repo) => row.names_repo(repo) || repos == slice::from_ref(repo),
            _ => false,
        }
    }

    /// Whether the trigger fires on `event`.
    pub(crate) fn fires_on(&self, event: &Event) -> bool {
        match (self, event) {
            (Trigger::Rust, Event::Call { call, .. }) => call.tool.touches_rust(),
            (Trigger::Call(pattern), Event::Call { call, .. }) => {
                call.names().any(|name| pattern.is_in(name))
            }
            (Trigger::Wrote(pattern), Event::Call { call, .. }) => {
                call.wrote().is_some_and(|path| pattern.is_in(&path))
            }
            (Trigger::Program(pattern), Event::Call { call, .. }) => {
                call.programs().any(|text| pattern.is_in(text))
            }
            (Trigger::Output(pattern), Event::Call { call, .. }) => {
                pattern.is_in(call.output())
            }
            (Trigger::Message(pattern), Event::Message { text, .. })
            | (Trigger::Prompt(pattern), Event::Prompt { text, .. }) => {
                pattern.is_in(text)
            }
            (Trigger::Sleep(least), Event::Call { call, .. }) => {
                call.slept().is_some_and(|slept| slept >= least.0)
            }
            (Trigger::CutVariable, Event::Call { call, .. }) => {
                call.shows_a_cut_variable()
            }
            (Trigger::DiskUnder(gb), Event::Call { call, .. }) => {
                call.minds_the_disk()
                    && call
                        .free()
                        .is_some_and(|free| free < gb.saturating_mul(Bytes::GB))
            }
            (Trigger::LongOutput, Event::Call { call, .. }) => call.went_to_a_file(),
            (Trigger::BareNumber, Event::Reply { text, .. }) => {
                BareNumber::of(text).is_some()
            }
            _ => false,
        }
    }
}

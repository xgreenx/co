//! What fires a rule: each kind of trigger, and the event it fires on.

use co_sys::Bytes;
use serde::Deserialize;

use crate::cmd::hook::triggers::event::Event;
use crate::cmd::hook::triggers::exit::Checked;
use crate::cmd::hook::triggers::number::BareNumber;
use crate::cmd::hook::triggers::pattern::Pattern;
use crate::cmd::hook::triggers::sleep::Length;

/// What fires a rule.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// A tool call that touches Rust, by `co hook post`'s own test.
    Rust,
    /// A pattern found in a tool call's name, or in a path, pattern, skill, search or command line the call names.
    Call(Pattern),
    /// A pattern found in a command a Bash line runs: the program without its folder, then its arguments, with one
    /// blank between them and without their quotes. A heredoc's text is no command.
    Command(Pattern),
    /// A pattern found in the path of a file the call wrote, with a tool or in a Bash line, by the same test as a note's
    /// event.
    Wrote(Pattern),
    /// A pattern found in the text of a program the call writes, or hands to an interpreter in a heredoc or an argument.
    /// A program that stands in a file already is not read.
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
    /// A line that goes on with `&&` after a pipe took the exit code of one of these commands.
    HiddenExit(Vec<Checked>),
    /// A reply to a person that names a pull request without its link.
    BareNumber,
    /// The Mac's battery, without power, down to one of these percents. A replay does not know it, so it never fires
    /// there.
    Battery(Vec<u8>),
    /// Power that is back, for a conversation told of the battery. It never fires in a replay.
    PowerBack,
}

impl Trigger {
    /// Whether it fires at a call or a company message, the events that bring a rule's file.
    pub(crate) fn brings_a_file(&self) -> bool {
        !matches!(
            self,
            Trigger::Prompt(_) | Trigger::BareNumber | Trigger::Battery(_) | Trigger::PowerBack
        )
    }

    /// Whether the trigger fires on `event`.
    pub(crate) fn fires_on(&self, event: &Event) -> bool {
        match (self, event) {
            (Trigger::Rust, Event::Call { call, .. }) => call.tool.touches_rust(),
            (Trigger::Call(pattern), Event::Call { call, .. }) => call.names().any(|name| pattern.is_in(&name)),
            (Trigger::Command(pattern), Event::Call { call, .. }) => {
                call.ran().iter().any(|ran| pattern.is_in(&ran.to_string()))
            }
            (Trigger::Wrote(pattern), Event::Call { call, .. }) => call.wrote().iter().any(|path| pattern.is_in(path)),
            (Trigger::Program(pattern), Event::Call { call, .. }) => {
                call.tool.programs().iter().any(|text| pattern.is_in(text))
            }
            (Trigger::Output(pattern), Event::Call { call, .. }) => pattern.is_in(call.output()),
            (Trigger::Message(pattern), Event::Message { text, .. })
            | (Trigger::Prompt(pattern), Event::Prompt { text, .. }) => pattern.is_in(text),
            (Trigger::Sleep(least), Event::Call { call, .. }) => call.slept().is_some_and(|slept| slept >= least.0),
            (Trigger::CutVariable, Event::Call { call, .. }) => call.shows_a_cut_variable(),
            (Trigger::DiskUnder(gb), Event::Call { call, .. }) => {
                call.minds_the_disk() && call.free().is_some_and(|free| free < gb.saturating_mul(Bytes::GB))
            }
            (Trigger::LongOutput, Event::Call { call, .. }) => call.went_to_a_file(),
            (Trigger::HiddenExit(checked), Event::Call { call, .. }) => call.hides_the_exit_of(checked),
            (Trigger::BareNumber, Event::Reply { text, .. }) => BareNumber::of(text).is_some(),
            _ => false,
        }
    }
}

//! What a model does for the application: it says what a message wants, and answers a question.

use co_reader::{
    Ask,
    AskError,
    Earlier,
    GivenFile,
    Replied,
    ReplyError,
    Shelf,
    SlackLevel,
    Written,
};

use crate::settings::SlackSettings;

/// A question, with what its answer goes by.
#[derive(Clone, Copy, Debug)]
pub struct ChatQuestion<'q> {
    /// The words of whoever asks.
    pub question: &'q str,
    /// What was said before in its thread, the oldest first.
    pub thread: &'q [Earlier],
    /// The files that came with it and before it.
    pub files: &'q [GivenFile],
    /// What the answer is drawn from.
    pub shelf: &'q Shelf,
    /// How much of it whoever asks may read.
    pub level: SlackLevel,
    /// What an answer keeps to besides, in the team's words.
    pub rules: &'q str,
    /// The model and the limits of an answer.
    pub settings: &'q SlackSettings,
}

/// A model that reads messages, each in a session of its own.
pub trait Mind: Send + Sync {
    /// What the words of `written` want.
    fn sort(
        &self,
        written: Written<'_>,
        settings: &SlackSettings,
    ) -> Result<Ask, AskError>;
    /// The answer to a question.
    fn reply(&self, asked: &ChatQuestion<'_>) -> Result<Replied, ReplyError>;
    /// Leaves out each of `files` that costs a model too much to read, before one does.
    fn weigh(&self, files: &mut [GivenFile], settings: &SlackSettings);
    /// Leaves out each of `files` that may show a credential.
    fn clean(&self, files: &mut [GivenFile], settings: &SlackSettings);
}

//! The act that a member ends its turn with. Any command called with `--last` notes for its conversation that it went through,
//! unless what it printed asks for more, and `co hook post` takes the note with the call's result: the turn ends there,
//! without closing words, where `co hook stop` would let it end. A take whose piece goes on in another conversation notes the
//! same without the option. A command that failed or asks for more notes that too: a call can hold several, and the last one
//! tells nothing of those before it.

use co_store::roster::Session;
use jiff::Timestamp;

use crate::{
    Company,
    cmd::hook::{
        bare::Bare,
        call::{
            ToolCall,
            ToolInput,
        },
        lines::{
            Lines,
            LinesError,
        },
        post::Conversation,
    },
};

/// The option that says that a call is the turn's last.
const OPTION: &str = "--last";
/// The word of each command that can move a chat: `co take` and `co pr take`.
const TAKE: &str = "take";

impl Company<'_> {
    /// Keeps the turn from ending with this command: what it printed asks its caller for more.
    pub(crate) fn leaves_more(&self) {
        self.leaves_more.set(true);
    }

    /// Notes that the last act of the calling conversation's turn went through. Outside of a conversation no hook takes a note;
    /// where it fails the turn goes on, as without the option.
    pub(crate) fn note_last_act(&self) {
        self.notes(Lines::note_last);
    }

    /// Notes that this command failed, or asks its caller for more: another command of the same call then ends no turn over it.
    pub(crate) fn note_goes_on(&self) {
        self.notes(Lines::note_goes_on);
    }

    /// Has `note` write the time down for the calling conversation.
    fn notes(
        &self,
        note: fn(&Lines, &Conversation, Timestamp) -> Result<(), LinesError>,
    ) {
        let session = Session::from_env(self.env(), None).ok();
        let conversation = session.and_then(|session| session.claude?.parse().ok());
        let (Some(conversation), Ok(home)) = (conversation, self.home()) else {
            return;
        };
        if let Err(error) = note(&Lines::of(home), &conversation, self.now()) {
            tracing::warn!(%error, "co_cli::cmd::hook::last: how the command ended is not noted for the turn");
        }
    }
}

impl ToolCall {
    /// Whether its command line calls something the turn's last act, also behind a text that it hands another command. Calls that
    /// run beside each other share the conversation's note.
    pub(crate) fn is_last(&self) -> bool {
        self.types(&[OPTION])
    }

    /// Whether its command line can leave that note: one that calls itself the last act, or a take.
    pub(crate) fn may_be_last(&self) -> bool {
        self.types(&[OPTION, TAKE])
    }

    /// Whether its command line has one of `words` outside of quotes and of the texts that it hands a command.
    fn types(&self, words: &[&str]) -> bool {
        let line = self.tool_input.command.as_deref().unwrap_or_default();
        let typed = Bare::of(line);
        ToolInput::split(&typed).any(|word| words.contains(&word))
    }
}

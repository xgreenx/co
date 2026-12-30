//! The act that a member ends its turn with. A command called with `--last` notes for its conversation that it went through
//! whole, and `co hook post` takes the note with the call's result: the turn ends there, without closing words, where
//! `co hook stop` would let it end.

use co_store::roster::Session;

use crate::{
    Company,
    cmd::hook::{
        call::ToolCall,
        lines::Lines,
    },
};

/// The option that says that a call is the turn's last.
const OPTION: &str = "--last";

impl Company<'_> {
    /// Notes that the last act of the calling conversation's turn went through. Outside of a conversation no hook takes a note;
    /// where it fails the turn goes on, as without the option.
    pub(crate) fn note_last_act(&self) {
        let session = Session::from_env(self.env(), None).ok();
        let conversation = session.and_then(|session| session.claude?.parse().ok());
        let (Some(conversation), Ok(home)) = (conversation, self.home()) else {
            return;
        };
        if let Err(error) = Lines::of(home).note_last(&conversation, self.now()) {
            tracing::warn!(%error, "co_cli::cmd::hook::last: the turn does not end with its last act");
        }
    }
}

impl ToolCall {
    /// Whether its command line calls something the turn's last act. Calls that run beside each other share the
    /// conversation's note.
    pub(crate) fn is_last(&self) -> bool {
        self.tool_input.typed().any(|word| word == OPTION)
    }
}

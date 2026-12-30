//! The act that a member ends its turn with. Any command called with `--last` notes for its conversation that it went through,
//! unless what it printed asks for more, and `co hook post` takes the note with the call's result: the turn ends there,
//! without closing words, where `co hook stop` would let it end. A take whose piece goes on in another conversation notes the
//! same without the option.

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

    /// Whether its command line can leave that note: one that calls itself the last act, or a take.
    pub(crate) fn may_be_last(&self) -> bool {
        self.is_last() || self.tool_input.typed().any(|word| word == TAKE)
    }
}

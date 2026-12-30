//! The act that a member ends its turn with. A command called with `--last` notes for its conversation that it went through
//! whole, and `co hook post` takes the note with the call's result: the turn ends there, without closing words, where
//! `co hook stop` would let it end.

use std::{
    fs,
    io,
    path::PathBuf,
};

use co_core::Home;
use co_store::roster::Session;

use crate::{
    Company,
    cmd::hook::{
        call::ToolCall,
        post::{
            Conversation,
            Kept,
        },
    },
};

/// The folder in the home's cache of one empty file per Claude conversation whose last act went through.
const LAST: &str = "co/last";
/// The option that says that a call is the turn's last.
const OPTION: &str = "--last";

/// The note of one conversation.
pub struct LastAct {
    file: PathBuf,
}

impl LastAct {
    /// The note of `conversation` in `home`.
    pub fn of(home: &Home, conversation: &Conversation) -> LastAct {
        LastAct {
            file: home.cache(LAST).join(conversation.as_str()),
        }
    }

    /// That of the conversation that calls `co` as `place`, where `last` says that this call is its last; a note of an earlier
    /// call goes. None outside of a conversation, where no hook takes one.
    pub(crate) fn begun(place: &Company<'_>, last: bool) -> Option<LastAct> {
        if !last {
            return None;
        }
        let conversation = Session::from_env(place.env(), None).ok()?.claude?;
        let act = LastAct::of(place.home().ok()?, &conversation.parse().ok()?);
        act.take();
        Some(act)
    }

    /// Notes that the act went through. Where that fails the turn goes on, as without the option.
    pub(crate) fn note(&self) {
        if let Err(error) = Kept(&self.file).replace(b"") {
            tracing::warn!(%error, "co_cli::cmd::hook::last: the turn does not end with its last act");
        }
    }

    /// Whether the act went through; the note is gone then.
    pub fn take(&self) -> bool {
        match fs::remove_file(&self.file) {
            Ok(()) => true,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    tracing::warn!(%error, "co_cli::cmd::hook::last: the note of a last act stays");
                }
                false
            }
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

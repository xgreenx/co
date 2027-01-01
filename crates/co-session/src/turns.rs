//! What was said in a session: a person's prompts and the model's answers, their words as they stand in the transcript.

use std::{
    collections::HashSet,
    fs::File,
    io,
    iter,
};

use co_core::IfThere as _;
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    backwards::Backwards,
    prompt::{
        Begins,
        Line,
    },
    transcript::Transcript,
};

/// The lines that may be a turn.
const KINDS: &[&[u8]] = &[
    br#""type":"user""#,
    br#""type":"assistant""#,
    br#""queued_command""#,
];
/// How much older than asked for a line has to be before the read stops: a transcript is not quite in the order of time.
pub(crate) const APART: SignedDuration = SignedDuration::from_hours(1);

/// Who said it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// A person who typed it.
    Person,
    /// The model.
    Model,
}

/// A text of the main conversation, the app's own notes in it left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    /// Its entry's id.
    pub entry: String,
    /// When it was said.
    pub at: Timestamp,
    /// By whom.
    pub by: By,
    /// Its words, each line and space as written.
    pub text: String,
}

/// What a conversation began after a moment, each by when.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Begun {
    /// The prompts, whoever sent them: a person, a member, `co` or the app, with a command's end.
    pub prompts: Vec<Timestamp>,
    /// The calls of tools.
    pub calls: Vec<Timestamp>,
}

impl Transcript {
    /// The turns from `from` on and before `to`, in the transcript's order, read from its end. None of a transcript that
    /// is gone.
    pub fn turns(&self, from: Timestamp, to: Timestamp) -> io::Result<Vec<Turn>> {
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(Vec::new());
        };
        let mut seen = HashSet::new();
        let mut turns = Vec::new();
        for line in Backwards::<Line>::before(file, u64::MAX, KINDS)? {
            let Some((uuid, at, by, text)) = line?.spoken() else {
                continue;
            };
            if at.duration_until(from) > APART {
                break;
            }
            if (from..to).contains(&at) && seen.insert(uuid.clone()) {
                turns.push(Turn {
                    entry: uuid,
                    at,
                    by,
                    text,
                });
            }
        }
        turns.reverse();
        Ok(turns)
    }

    /// What the main conversation began after `since`. Nothing of a transcript that is gone.
    pub fn begun_after(&self, since: Timestamp) -> io::Result<Begun> {
        let mut begun = Begun::default();
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(begun);
        };
        let mut seen = HashSet::new();
        for line in Backwards::<Line>::before(file, u64::MAX, KINDS)? {
            let line = line?;
            let Some((uuid, at, begins)) = line.begins() else {
                continue;
            };
            if at.duration_until(since) > APART {
                break;
            }
            if at <= since || !seen.insert(uuid.to_owned()) {
                continue;
            }
            match begins {
                Begins::Prompt => begun.prompts.push(at),
                Begins::Calls(calls) => begun.calls.extend(iter::repeat_n(at, calls)),
                Begins::Nothing => {}
            }
        }
        Ok(begun)
    }
}

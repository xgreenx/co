//! What a session did or was told, read from its transcript.

use std::io::{
    self,
    BufRead,
};

use jiff::Timestamp;

use crate::cmd::hook::{
    call::ToolCall,
    triggers::{
        entry::{
            Entry,
            Lines,
        },
        event::Event,
    },
};

/// One thing a session did or was told.
pub enum Told {
    /// A tool call, with its answer.
    Call(Box<ToolCall>),
    /// A company message, or a person's prompt.
    Message(String),
}

/// A transcript's calls and messages, each with the entry that brought it.
pub struct Tellings<R> {
    /// The transcript.
    transcript: Lines<R>,
    /// What the entry read last told, the next one last.
    ready: Vec<Telling>,
}

/// A call or a message, and where it stands.
pub struct Telling {
    /// The uuid of the entry that holds the answer or the message; empty when it has none.
    pub entry: String,
    /// That entry's line, from 1, counted from where the reading began.
    pub line: usize,
    /// When that entry was written; none when it does not say.
    pub at: Option<Timestamp>,
    /// What it is.
    pub told: Told,
}

impl<R: BufRead> Tellings<R> {
    /// What the transcript `reader` tells; a line that is no transcript entry tells nothing.
    pub fn of(reader: R) -> Tellings<R> {
        Tellings {
            transcript: Lines::of(reader),
            ready: Vec::new(),
        }
    }

    /// What `entry` tells, in order.
    fn tellings(&mut self, mut entry: Entry) -> Vec<Telling> {
        let uuid = entry.uuid.take().unwrap_or_default();
        let at = entry.timestamp;
        let line = self.transcript.read;
        let events = entry
            .events(line, &mut self.transcript.pending, &mut None)
            .into_iter();
        let told = events.filter_map(|event| match event {
            Event::Call { call, .. } => Some(Told::Call(Box::new(call.tool))),
            Event::Message { text, .. } | Event::Prompt { text, .. } => {
                Some(Told::Message(text))
            }
            Event::Reply { .. } => None,
        });
        told.map(|told| Telling {
            entry: uuid.clone(),
            line,
            at,
            told,
        })
        .collect()
    }
}

impl<R: BufRead> Iterator for Tellings<R> {
    type Item = io::Result<Telling>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(telling) = self.ready.pop() {
                return Some(Ok(telling));
            }
            match self.transcript.step() {
                Ok(true) => {}
                Ok(false) => return None,
                Err(error) => return Some(Err(error)),
            }
            if let Some(entry) = self.transcript.entry() {
                self.ready = self.tellings(entry);
                self.ready.reverse();
            }
        }
    }
}

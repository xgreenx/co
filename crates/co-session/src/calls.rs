//! What a member called in its session from a moment on.

use std::{
    collections::HashSet,
    io,
};

use co_core::Lenient;
use jiff::Timestamp;
use serde::{
    Deserialize,
    de::DeserializeOwned,
};

use crate::{
    content::Content,
    steps::Own,
    transcript::Transcript,
};

/// The calls of a member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calls<I> {
    /// How many answers its model gave, with a call or without one.
    pub answers: usize,
    /// The calls in them, the newest first.
    pub calls: Vec<Called<I>>,
}

/// One call of a tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Called<I> {
    /// The tool.
    pub tool: String,
    /// What it was given.
    pub input: I,
}

/// One block of an answer.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block<I> {
    ToolUse {
        name: String,
        input: Lenient<I>,
    },
    #[serde(other)]
    Other,
}

impl Transcript {
    /// What the member itself called from `since` on, each input read as an `I`, or as the empty one where it is none. None of a
    /// transcript that is gone.
    pub fn calls<I: DeserializeOwned + Default>(
        &self,
        since: Timestamp,
    ) -> io::Result<Option<Calls<I>>> {
        let Some(mut own) = Own::<Block<I>>::of(self, since)? else {
            return Ok(None);
        };
        let mut answers = HashSet::new();
        let mut unnamed = 0;
        let mut calls = Vec::new();
        while let Some((_, message)) = own.answer()? {
            match message.id {
                Some(id) => drop(answers.insert(id)),
                None => unnamed += 1,
            }
            let Content::Blocks(blocks) = message.content else {
                continue;
            };
            let called = blocks.into_iter().rev().filter_map(|block| match block {
                Block::ToolUse { name, input } => Some(Called {
                    tool: name,
                    input: input.into_option().unwrap_or_default(),
                }),
                Block::Other => None,
            });
            calls.extend(called);
        }
        Ok(Some(Calls {
            answers: answers.len() + unnamed,
            calls,
        }))
    }
}

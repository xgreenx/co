//! `co`'s message log, folded as it grows: each message's sender, the members that marked it read, and what its text
//! names with whom it reached, by the message's number.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::{fs, io};

use co_core::IfThere as _;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::json::object;
use crate::lines::Reader;
use crate::refs::refs;

/// The bytes of the message log read in one piece.
const PIECE: u64 = 16 * 1024 * 1024;

/// One line of the log, by the fields the fold reads: Python's co wrote its lines in this shape, and the daemon's log
/// keeps each of those whole as an `imported` line.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Line {
    Sent {
        #[serde(default)]
        id: String,
        #[serde(default)]
        sender: String,
        #[serde(default)]
        to: Vec<String>,
        #[serde(default)]
        text: String,
    },
    Read {
        #[serde(default)]
        id: String,
        #[serde(default)]
        reader: String,
    },
    Imported {
        line: String,
    },
    #[serde(other)]
    Other,
}

/// Who marked a message read: one member, or more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Readers {
    One(u32),
    Several,
}

/// Texts held once each, by a number in the order first seen.
#[derive(Debug, Default)]
struct Interner {
    all: Vec<String>,
    ids: HashMap<String, u32>,
}

impl Interner {
    /// The number of `text`, given it when first seen.
    fn id(&mut self, text: String) -> u32 {
        if let Some(id) = self.ids.get(&text) {
            return *id;
        }
        let id = u32::try_from(self.all.len()).unwrap_or(u32::MAX);
        self.all.push(text.clone());
        self.ids.insert(text, id);
        id
    }

    /// The text numbered `id`.
    fn text(&self, id: u32) -> Option<&str> {
        self.all.get(id as usize).map(String::as_str)
    }
}

/// A message id's number, without the `M-` and the zeros before it; kept on disk as the id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "Cow<'_, str>", into = "String")]
pub struct MessageNumber(u64);

/// A text that is no message id.
#[derive(Debug, Error)]
#[error("no message id")]
pub struct NoMessageId;

impl FromStr for MessageNumber {
    type Err = NoMessageId;

    fn from_str(id: &str) -> Result<MessageNumber, NoMessageId> {
        let digits = id.strip_prefix("M-").ok_or(NoMessageId)?;
        digits.parse().map(MessageNumber).map_err(|_| NoMessageId)
    }
}

impl TryFrom<Cow<'_, str>> for MessageNumber {
    type Error = NoMessageId;

    fn try_from(id: Cow<'_, str>) -> Result<MessageNumber, NoMessageId> {
        id.parse()
    }
}

impl From<MessageNumber> for String {
    fn from(number: MessageNumber) -> String {
        format!("M-{:04}", number.0)
    }
}

/// The log folded: senders, readers and what each text names, members and names held once each.
#[derive(Debug, Default)]
pub(crate) struct Mail {
    /// Each file's offset after its last whole line read.
    read: BTreeMap<String, u64>,
    members: Interner,
    names: Interner,
    senders: HashMap<MessageNumber, u32>,
    readers: HashMap<MessageNumber, Readers>,
    named: HashMap<MessageNumber, Named>,
}

/// What a message's text names, and the members it reached.
#[derive(Debug)]
struct Named {
    to: Box<[u32]>,
    names: Box<[u32]>,
}

impl Mail {
    /// Folds every line the log's files hold past what was read, read with `reader`: the files sorted by name. Returns
    /// whether any grew; a folder that is not there holds none.
    pub(crate) fn grow(&mut self, folder: &Path, reader: &mut Reader) -> io::Result<bool> {
        let Some(entries) = fs::read_dir(folder).if_there()? else {
            return Ok(false);
        };
        let mut files = entries
            .map(|entry| Ok(entry?.path()))
            .collect::<io::Result<Vec<PathBuf>>>()?;
        files.retain(|path| path.extension().is_some_and(|extension| extension == "jsonl"));
        files.sort();
        let mut grew = false;
        for file in files {
            let Some(name) = file.file_name().and_then(|name| name.to_str()).map(str::to_owned) else {
                continue;
            };
            let Ok(size) = fs::symlink_metadata(&file).map(|meta| meta.len()) else {
                continue;
            };
            let mut offset = self.read.get(&name).copied().unwrap_or_default();
            if size < offset {
                offset = 0;
            }
            while offset < size {
                let piece = reader.read(&file, offset, PIECE, true);
                if piece.end == offset {
                    break;
                }
                for line in piece.each() {
                    self.fold(line, true);
                }
                offset = piece.end;
                grew = true;
            }
            self.read.insert(name, offset);
        }
        Ok(grew)
    }

    fn fold(&mut self, line: &[u8], outer: bool) {
        let Some(line) = object::<Line>(line) else {
            return;
        };
        match line {
            Line::Sent { id, sender, to, text } => {
                let Ok(number) = id.parse::<MessageNumber>() else {
                    return;
                };
                let sender = self.members.id(sender);
                self.senders.insert(number, sender);
                let names: Box<[u32]> = refs(&text).into_iter().map(|name| self.names.id(name)).collect();
                if !names.is_empty() {
                    let to = to.into_iter().map(|member| self.members.id(member)).collect();
                    self.named.insert(number, Named { to, names });
                }
            }
            Line::Read { id, reader } => {
                let Ok(number) = id.parse::<MessageNumber>() else {
                    return;
                };
                let reader = self.members.id(reader);
                self.readers
                    .entry(number)
                    .and_modify(|readers| {
                        if *readers != Readers::One(reader) {
                            *readers = Readers::Several;
                        }
                    })
                    .or_insert(Readers::One(reader));
            }
            Line::Imported { line } if outer => self.fold(line.as_bytes(), false),
            Line::Imported { .. } | Line::Other => {}
        }
    }

    /// Who sent message `id`.
    pub(crate) fn sender(&self, id: MessageNumber) -> Option<&str> {
        let member = self.senders.get(&id)?;
        self.members.text(*member)
    }

    /// The one member that marked message `id` read; none when none or several did.
    pub(crate) fn only_reader(&self, id: MessageNumber) -> Option<&str> {
        match self.readers.get(&id)? {
            Readers::One(member) => self.members.text(*member),
            Readers::Several => None,
        }
    }

    /// What message `id`'s text names, when it reached one of `members`: a launcher records the tasks of its turns
    /// only by the messages that summoned them.
    pub(crate) fn named(&self, id: &str, members: &[&str]) -> Vec<String> {
        let Some(named) = id
            .parse()
            .ok()
            .and_then(|number: MessageNumber| self.named.get(&number))
        else {
            return Vec::new();
        };
        let reached = named.to.iter().any(|member| {
            self.members
                .text(*member)
                .is_some_and(|member| members.contains(&member))
        });
        if !reached {
            return Vec::new();
        }
        named
            .names
            .iter()
            .filter_map(|name| self.names.text(*name).map(str::to_owned))
            .collect()
    }
}

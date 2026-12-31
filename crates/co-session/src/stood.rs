//! Where a session's transcript stood when a text was delivered to it, and what it took
//! since: a hook's text reaches the
//! model only as a line of the transcript, so a delivery is known to have reached the session once that line is there.

use std::{
    fs::File,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::IfThere as _;
use memchr::memmem;
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};

use crate::{
    added::Added,
    backwards::Backwards,
    content::Content,
    loose::JsonLine,
    place::{
        Forward,
        Place,
    },
    refusal::ANSWER,
    transcript::Transcript,
};

/// The texts a line that brings the session a text, or a request to answer, holds.
const BROUGHT: [&[u8]; 2] = [br#""type":"user""#, br#""hook_additional_context""#];

/// How a transcript stood at one moment: its end, and the last answer in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stood {
    path: PathBuf,
    place: Place,
    /// The id of the last message the model wrote, whose later lines are the same answer going on.
    said: Option<String>,
}

/// What a transcript took since it [`Stood`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Since {
    /// The texts the session was brought: each prompt, hook feedback and text a hook added, in order. Of a tool's
    /// own result only what `co` added behind it, and nothing of what a hook printed.
    pub brought: Vec<Brought>,
    /// Whether a request made since ended, answered or refused: a text delivered before it is in `brought`, or never
    /// came.
    pub over: bool,
}

/// A text a session was brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brought {
    /// The text.
    pub text: String,
    /// What became of it.
    pub fate: Fate,
}

/// How far a text its transcript holds came to the model, the least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fate {
    /// The API refused its request, on a usage limit or an error, and the model wrote nothing after it.
    Refused,
    /// Its request runs, or was cut off.
    Pending,
    /// The model wrote an answer after it.
    Answered,
}

/// The fields read of a transcript's entry.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    is_sidechain: Option<bool>,
    /// Whether Claude Code wrote the line in the model's place, for a request the API refused.
    is_api_error_message: Option<bool>,
    message: Option<Message>,
    attachment: Option<Attachment>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    content: Option<Content<Block>>,
}

/// An entry's attachment: a text a hook added, or another kind.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Attachment {
    HookAdditionalContext {
        content: Content<Block>,
    },
    #[serde(other)]
    Other,
}

/// One block of a list: a plain text, a text block, a tool's result, or another kind.
#[derive(Deserialize)]
#[serde(untagged)]
enum Block {
    Plain(String),
    Text {
        text: String,
    },
    Result {
        #[serde(rename = "tool_use_id")]
        _call: IgnoredAny,
        content: Content<Block>,
    },
    Other(IgnoredAny),
}

impl Content<Block> {
    /// Its texts.
    fn texts(self) -> Vec<String> {
        match self {
            Content::Text(text) => vec![text],
            Content::Blocks(blocks) => blocks
                .into_iter()
                .flat_map(|block| match block {
                    Block::Plain(text) | Block::Text { text } => vec![text],
                    Block::Result { content, .. } => {
                        let texts = content.texts().into_iter();
                        let added =
                            texts.filter_map(|text| Added::of(&text).map(str::to_owned));
                        added.collect()
                    }
                    Block::Other(IgnoredAny) => Vec::new(),
                })
                .collect(),
        }
    }
}

impl Entry {
    /// The id of the model's message this entry is part of; none for another entry, a refusal or a subagent's.
    fn answer(&self) -> Option<&str> {
        self.message
            .as_ref()
            .filter(|_| self.replies() && !self.refuses())
            .and_then(|message| message.id.as_deref())
    }

    /// Whether it stands where the main conversation's model answers.
    fn replies(&self) -> bool {
        self.kind == "assistant" && self.is_sidechain != Some(true)
    }

    /// Whether it says the API refused a request.
    fn refuses(&self) -> bool {
        self.is_api_error_message == Some(true)
    }
}

impl Stood {
    /// The transcript's file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Transcript {
    /// How the transcript stands now.
    pub fn stands(&self) -> io::Result<Stood> {
        let file = File::open(self.path())?;
        let place = Place::end(&file)?;
        let mut said = None;
        for entry in Backwards::<Entry>::before(file, place.offset, &[ANSWER])? {
            said = entry?.answer().map(str::to_owned);
            if said.is_some() {
                break;
            }
        }
        Ok(Stood {
            path: self.path().to_owned(),
            place,
            said,
        })
    }

    /// How the transcript stood before its first line.
    pub fn unwritten(&self) -> Stood {
        Stood {
            path: self.path().to_owned(),
            // No file has this inode, so the read starts at the first line.
            place: Place {
                ino: 0,
                offset: 0,
                seal: Vec::new(),
            },
            said: None,
        }
    }
}

impl Stood {
    /// What the transcript took since. One written anew is read whole, and one that is gone takes no text any more, so
    /// it reads as over.
    pub fn since(&self) -> io::Result<Since> {
        let Some(file) = File::open(&self.path).if_there()? else {
            return Ok(Since {
                over: true,
                ..Since::default()
            });
        };
        let mut lines = Forward::open(file, Some(&self.place))?;
        let mut since = Since::default();
        // The answers begun so far, whose later lines answer nothing new. One begun before the first line that brought
        // something to answer was under way when it stood.
        let mut going: Vec<String> = self.said.iter().cloned().collect();
        let mut brought = false;
        while let Some(read) = lines.line()? {
            let holds = |kind: &[u8]| memmem::find(read.line, kind).is_some();
            if !read.whole || !(holds(ANSWER) || BROUGHT.iter().any(|kind| holds(kind))) {
                continue;
            }
            let Ok(entry) = JsonLine(read.line).parse::<Entry>() else {
                continue;
            };
            if let Some(id) = entry.answer() {
                if !going.iter().any(|known| known == id) {
                    going.push(id.to_owned());
                    if brought {
                        since.end(Fate::Answered);
                    }
                }
                continue;
            }
            if entry.replies() {
                if entry.refuses() && brought {
                    since.end(Fate::Refused);
                }
                continue;
            }
            if entry.is_sidechain == Some(true) {
                continue;
            }
            let content = match (entry.kind.as_str(), entry.attachment, entry.message) {
                ("user", _, message) => {
                    brought = true;
                    message.and_then(|message| message.content)
                }
                (_, Some(Attachment::HookAdditionalContext { content }), _) => {
                    brought = true;
                    Some(content)
                }
                _ => None,
            };
            let texts = content.map(Content::texts).unwrap_or_default();
            since.brought.extend(texts.into_iter().map(|text| Brought {
                text,
                fate: Fate::Pending,
            }));
        }
        Ok(since)
    }
}

impl Since {
    /// Ends the request under way as `fate`. An answer covers every text before it, a refused one too, as the model
    /// reads the whole conversation.
    fn end(&mut self, fate: Fate) {
        self.over = true;
        for brought in &mut self.brought {
            if fate == Fate::Answered || brought.fate == Fate::Pending {
                brought.fate = fate;
            }
        }
    }
}

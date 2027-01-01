//! The answers Claude Code's safeguards refused in a transcript, and how each turn went on: another model answered,
//! or the turn ended unanswered. Read from Claude Code's own line fields, never from a message's content.

use std::{
    fs::File,
    io,
    time::SystemTime,
};

use co_core::IfThere as _;
use memchr::memmem;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    loose::JsonLine,
    place::{
        Forward,
        Place,
    },
    transcript::Transcript,
};

/// The field Claude Code writes on an answer its safeguards refused; inside a message's content it stands escaped.
const REFUSED: &[u8] = br#""stop_reason":"refusal""#;
/// The field every answer's line carries.
pub(crate) const ANSWER: &[u8] = br#""type":"assistant""#;
/// The model Claude Code names on an answer line it wrote itself, such as an API error.
const SYNTHETIC: &str = "<synthetic>";

/// Whether Claude Code wrote an answer line itself rather than a model, by the line's mark of an API error and the
/// model it names.
pub(crate) fn is_synthetic(is_api_error_message: bool, model: Option<&str>) -> bool {
    is_api_error_message || model == Some(SYNTHETIC)
}

/// An answer the safeguards refused: its message's id, when, and the model that wrote it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// The refused message's id, which each of its lines carries.
    pub id: String,
    /// When its first line was written.
    pub at: SystemTime,
    /// The model that wrote it.
    pub model: String,
}

/// How a turn went on after a refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum After {
    /// This other model answered.
    Switched(String),
    /// The retry was refused as well, and the turn ended unanswered.
    Unanswered,
}

/// A refusal whose outcome a later line told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    /// The refused answer.
    pub refusal: Refusal,
    /// How its turn went on.
    pub after: After,
}

/// What reads of a transcript's refusals keep: the place past the last whole line read, and the refusal whose outcome
/// no line read has told yet.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusals {
    /// Past the last whole line read; none before a read.
    pub place: Option<Place>,
    /// The refusal still waiting on its outcome.
    pub open: Option<Refusal>,
}

/// One read of a transcript's refusals: the stops its lines told, oldest first, and what the next read starts from.
pub struct Refused {
    /// The stops told.
    pub stops: Vec<Stop>,
    /// What the next read starts from.
    pub kept: Refusals,
}

/// An answer line's fields a refusal is read from.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Option<String>,
    #[serde(default)]
    is_api_error_message: bool,
    /// The model whose refusal a line Claude Code wrote itself reports.
    refusing_model: Option<String>,
    message: Option<Said>,
}

/// An answer's message fields a refusal is read from.
#[derive(Deserialize)]
struct Said {
    id: Option<String>,
    model: Option<String>,
    stop_reason: Option<String>,
}

impl Answer {
    /// Whether Claude Code wrote the line itself rather than a model.
    fn synthetic(&self, said: &Said) -> bool {
        is_synthetic(self.is_api_error_message, said.model.as_deref())
    }

    /// Whether the line ends its answer as refused.
    fn refused(said: &Said) -> bool {
        said.stop_reason.as_deref() == Some("refusal")
    }

    /// The refusal the line is, when its stop reason is a refusal and it carries an id, a time and the refusing
    /// model: a model's own line, or one Claude Code wrote itself, which names the model it reports.
    fn refusal(&self, said: &Said) -> Option<Refusal> {
        if !Self::refused(said) {
            return None;
        }
        let model = if self.synthetic(said) {
            self.refusing_model.clone()
        } else {
            said.model.clone()
        };
        Some(Refusal {
            id: said.id.clone()?,
            at: Transcript::time(self.timestamp.as_deref()?)?,
            model: model?,
        })
    }
}

impl Refusals {
    /// Takes one whole answer line in the transcript's order, and answers the stop it tells.
    fn take(&mut self, answer: &Answer) -> Option<Stop> {
        let said = answer.message.as_ref()?;
        let refusal = answer.refusal(said);
        if answer.synthetic(said) {
            // Claude Code's own line: a refusal it reports ends the turn, the open one's or one no model line showed;
            // another error of the API leaves the open refusal to the next model's line.
            if !Answer::refused(said) {
                return None;
            }
            return Some(Stop {
                refusal: self.open.take().or(refusal)?,
                after: After::Unanswered,
            });
        }
        let Some(open) = self.open.take() else {
            self.open = refusal;
            return None;
        };
        let model = said.model.as_deref().unwrap_or_default();
        if model == open.model {
            // Another line of the same answer, or the same model's retry, refused or answered.
            if refusal.is_some() {
                self.open = Some(open);
            }
            return None;
        }
        self.open = refusal;
        Some(Stop {
            refusal: open,
            after: After::Switched(model.to_owned()),
        })
    }
}

impl Transcript {
    /// The stops in the lines past `kept`'s place, or in the whole transcript when that place no longer holds; a
    /// transcript removed before the read holds none. Only lines that carry a refusal, and while one waits on its
    /// outcome the answer lines after it, are parsed.
    pub fn refused(&self, kept: Refusals) -> io::Result<Refused> {
        let mut refused = Refused {
            stops: Vec::new(),
            kept: Refusals::default(),
        };
        let Some(file) = File::open(self.path()).if_there()? else {
            return Ok(refused);
        };
        let mut lines = Forward::open(file, kept.place.as_ref())?;
        if lines.began() > 0 {
            refused.kept.open = kept.open;
        }
        while let Some(read) = lines.line()? {
            let parse = memmem::find(read.line, REFUSED).is_some()
                || refused.kept.open.is_some()
                    && memmem::find(read.line, ANSWER).is_some();
            if !read.whole || !parse {
                continue;
            }
            let Ok(answer) = JsonLine(read.line).parse::<Answer>() else {
                continue;
            };
            if answer.kind == "assistant"
                && let Some(stop) = refused.kept.take(&answer)
            {
                refused.stops.push(stop);
            }
        }
        refused.kept.place = Some(lines.place());
        Ok(refused)
    }
}

//! Prompt lines whose fields may take any JSON shape, written as a transcript and read back as what each line says.

use std::{
    fs,
    path::PathBuf,
};

use jiff::Timestamp;
use serde::Serialize;
use tempfile::TempDir;

use co_session::{
    place::Place,
    prompt::{
        Said,
        Why,
    },
    transcript::{
        Prompts,
        Transcript,
    },
};

/// The `co` command a summons names.
pub(crate) const CO: &str = "/opt/co/bin/co";
/// The id every prompt line carries.
pub(crate) const UUID: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
/// The time every prompt line carries.
pub(crate) const AT: &str = "2026-11-26T10:00:00.123Z";

/// A JSON value of any shape; `Absent` leaves its field out.
#[derive(Serialize, Default, Clone)]
#[serde(untagged)]
pub(crate) enum Shape {
    #[default]
    Absent,
    Null,
    Text(String),
    Number(i64),
    Flag(bool),
    List(Vec<Shape>),
    Object(Box<Fields>),
}

impl Shape {
    fn absent(&self) -> bool {
        matches!(self, Self::Absent)
    }

    pub(crate) fn text(text: &str) -> Self {
        Self::Text(text.to_owned())
    }

    pub(crate) fn object(fields: Fields) -> Self {
        Self::Object(Box::new(fields))
    }

    /// A content block of `kind`, with `text` when it is no `Absent`.
    pub(crate) fn block(kind: &str, text: Shape) -> Self {
        Self::object(Fields {
            kind: Self::text(kind),
            text,
            ..Fields::default()
        })
    }

    /// One text block.
    pub(crate) fn blocks(text: &str) -> Self {
        Self::List(vec![Self::block("text", Self::text(text))])
    }

    /// An origin of `kind`.
    pub(crate) fn origin(kind: Shape) -> Self {
        Self::object(Fields {
            origin_kind: kind,
            ..Fields::default()
        })
    }
}

/// The fields of a transcript line, or of an object inside one, each of any shape.
#[derive(Serialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Fields {
    #[serde(rename = "type", skip_serializing_if = "Shape::absent")]
    pub(crate) kind: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) uuid: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) timestamp: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) cwd: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) is_sidechain: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) is_meta: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) is_compact_summary: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) prompt_source: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) origin: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) message: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) attachment: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) content: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) prompt: Shape,
    #[serde(skip_serializing_if = "Shape::absent")]
    pub(crate) text: Shape,
    /// An origin's kind.
    #[serde(rename = "kind", skip_serializing_if = "Shape::absent")]
    pub(crate) origin_kind: Shape,
}

impl Fields {
    /// A user entry of no known origin whose message holds `content`.
    pub(crate) fn user(content: Shape) -> Self {
        let message = Fields {
            content,
            ..Fields::default()
        };
        Self {
            kind: Shape::text("user"),
            uuid: Shape::text(UUID),
            timestamp: Shape::text(AT),
            message: Shape::object(message),
            ..Self::default()
        }
    }

    /// A user entry a person typed, whose message holds `content`.
    pub(crate) fn person(content: Shape) -> Self {
        Self {
            origin: Shape::origin(Shape::text("human")),
            ..Self::user(content)
        }
    }

    /// A prompt queued into a running turn, from origin `kind`.
    pub(crate) fn queued(prompt: &str, kind: &str) -> Self {
        let queued = Fields {
            kind: Shape::text("queued_command"),
            prompt: Shape::text(prompt),
            origin: Shape::origin(Shape::text(kind)),
            ..Fields::default()
        };
        Self {
            kind: Shape::text("attachment"),
            uuid: Shape::text(UUID),
            timestamp: Shape::text(AT),
            attachment: Shape::object(queued),
            ..Self::default()
        }
    }

    /// This entry, from origin `kind`.
    pub(crate) fn from(self, kind: &str) -> Self {
        Self {
            origin: Shape::origin(Shape::text(kind)),
            ..self
        }
    }

    fn line(&self) -> String {
        serde_json::to_string(self).expect("a line")
    }
}

/// What a line says, as a test compares it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    Nothing,
    Cut,
    Prompt {
        person: bool,
        words: String,
        own: String,
        cwd: String,
    },
    Unparsed(Why),
}

impl Seen {
    /// A person's prompt whose words are all their own.
    pub(crate) fn typed(words: &str) -> Self {
        Self::Prompt {
            person: true,
            words: words.to_owned(),
            own: words.to_owned(),
            cwd: String::new(),
        }
    }

    /// A prompt no person typed.
    pub(crate) fn nobodys() -> Self {
        Self::Prompt {
            person: false,
            words: String::new(),
            own: String::new(),
            cwd: String::new(),
        }
    }

    fn of(said: &Said) -> Self {
        match said {
            Said::Cut(_) => Self::Cut,
            Said::Prompted(prompted) => Self::Prompt {
                person: prompted.person,
                words: prompted.words.clone(),
                own: prompted.own(),
                cwd: prompted.cwd.clone(),
            },
        }
    }
}

/// A temporary transcript of prompt lines.
pub(crate) struct Asked {
    folder: TempDir,
}

impl Asked {
    pub(crate) fn new() -> Self {
        Self {
            folder: tempfile::tempdir().expect("a temporary folder"),
        }
    }

    pub(crate) fn transcript_path(&self) -> PathBuf {
        self.folder.path().join("asked.jsonl")
    }

    pub(crate) fn transcript(&self) -> Transcript {
        Transcript::at(self.transcript_path())
    }

    /// Writes the lines, each ended, then `tail` unended.
    pub(crate) fn write(&self, lines: &[&str], tail: &str) {
        let mut text = String::new();
        for line in lines {
            text.push_str(line);
            text.push('\n');
        }
        text.push_str(tail);
        fs::write(self.folder.path().join("asked.jsonl"), text).expect("a transcript");
    }

    /// Appends the lines, each ended.
    pub(crate) fn append(&self, lines: &[&str]) {
        let path = self.folder.path().join("asked.jsonl");
        let mut text = fs::read_to_string(&path).expect("the transcript");
        for line in lines {
            text.push_str(line);
            text.push('\n');
        }
        fs::write(path, text).expect("a transcript");
    }

    /// What the transcript says past `after`.
    pub(crate) fn read(&self, after: Option<&Place>) -> Prompts {
        self.transcript().prompted(CO, after).expect("a read")
    }

    /// What each line the transcript holds says, in its order: what it said, then the lines not read.
    /// When each line read past `after` that did not parse was written.
    pub(crate) fn dates(&self, after: Option<&Place>) -> Vec<String> {
        self.read(after)
            .unparsed
            .iter()
            .map(|unparsed| {
                Timestamp::try_from(unparsed.at)
                    .expect("a time")
                    .to_string()
            })
            .collect()
    }

    pub(crate) fn seen(prompts: &Prompts) -> Vec<Seen> {
        let said = prompts.said.iter().map(Seen::of);
        said.chain(
            prompts
                .unparsed
                .iter()
                .map(|unparsed| Seen::Unparsed(unparsed.why)),
        )
        .collect()
    }

    /// What one line says.
    pub(crate) fn one(line: &Fields) -> Seen {
        Self::raw(&line.line())
    }

    /// What one line, as written, says.
    pub(crate) fn raw(line: &str) -> Seen {
        let asked = Self::new();
        asked.write(&[line], "");
        let mut seen = Self::seen(&asked.read(None));
        assert!(seen.len() <= 1, "{seen:?}");
        seen.pop().unwrap_or(Seen::Nothing)
    }
}

impl From<&Fields> for String {
    fn from(fields: &Fields) -> Self {
        fields.line()
    }
}

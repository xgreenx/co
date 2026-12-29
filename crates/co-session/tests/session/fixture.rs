//! Transcript lines in the shape Claude Code writes them, and folders that hold them.

use std::{
    fs,
    path::Path,
};

use serde::Serialize;
use tempfile::TempDir;

use co_session::{
    session::SessionId,
    transcript::Transcript,
};

/// One transcript line; absent fields are left out, as Claude Code leaves them out.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Line {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    uuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subtype: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timestamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<Message>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_api_error_message: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refusing_model: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_sidechain: Option<bool>,
}

#[derive(Serialize, Default)]
struct Message {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<Usage>,
}

/// The tokens of a call, as the model's answer has them.
#[derive(Serialize)]
struct Usage {
    input_tokens: u64,
    cache_creation_input_tokens: u64,
    cache_read_input_tokens: u64,
}

impl Line {
    /// The model's answer to a call that read `new`, `written` and `kept` tokens: new ones, those it wrote into the cache
    /// and those it had there. Of a subagent where `aside`.
    pub(crate) fn read(uuid: &str, [new, written, kept]: [u64; 3], aside: bool) -> Self {
        Self {
            message: Some(Message {
                usage: Some(Usage {
                    input_tokens: new,
                    cache_creation_input_tokens: written,
                    cache_read_input_tokens: kept,
                }),
                ..Message::default()
            }),
            is_sidechain: Some(aside),
            ..Self::entry("assistant", uuid)
        }
    }

    /// The time every fixture line carries.
    pub(crate) const AT: &'static str = "2026-11-02T00:45:29.519Z";

    fn entry(kind: &'static str, uuid: &str) -> Self {
        Self {
            kind,
            uuid: Some(uuid.to_owned()),
            timestamp: Some(Self::AT.to_owned()),
            ..Self::default()
        }
    }

    /// A person's prompt.
    pub(crate) fn prompt(uuid: &str, text: &str) -> Self {
        let message = Message {
            content: Some(text.to_owned()),
            ..Message::default()
        };
        Self {
            message: Some(message),
            ..Self::entry("user", uuid)
        }
    }

    /// The model's answer.
    pub(crate) fn answer(uuid: &str) -> Self {
        let message = Message {
            model: Some("claude-opus-5-5"),
            ..Message::default()
        };
        Self {
            message: Some(message),
            ..Self::entry("assistant", uuid)
        }
    }

    /// A model's answer `id`, ended as `stop` says, such as `end_turn` or `refusal`.
    pub(crate) fn answered(
        uuid: &str,
        id: &str,
        model: &'static str,
        stop: &'static str,
    ) -> Self {
        let message = Message {
            id: Some(id.to_owned()),
            model: Some(model),
            stop_reason: Some(stop),
            content: None,
            usage: None,
        };
        Self {
            message: Some(message),
            ..Self::entry("assistant", uuid)
        }
    }

    /// The line Claude Code writes itself when the safeguards refuse `model`'s retry too: an API error, which ends the
    /// turn.
    pub(crate) fn refused_again(uuid: &str, model: &'static str) -> Self {
        let message = Message {
            id: Some(uuid.to_owned()),
            model: Some("<synthetic>"),
            stop_reason: Some("refusal"),
            content: Some("API Error".to_owned()),
            usage: None,
        };
        Self {
            message: Some(message),
            is_api_error_message: Some(true),
            refusing_model: Some(model),
            ..Self::entry("assistant", uuid)
        }
    }

    /// This line, dated `at`, or undated with none.
    pub(crate) fn at(self, at: Option<String>) -> Self {
        Self {
            timestamp: at,
            ..self
        }
    }

    /// The line with `text` for its message's content.
    pub(crate) fn saying(mut self, text: &str) -> Self {
        if let Some(message) = self.message.as_mut() {
            message.content = Some(text.to_owned());
        }
        self
    }

    /// The line as a transcript holds it, with its newline.
    pub(crate) fn written(&self) -> String {
        serde_json::to_string(self).expect("a line") + "\n"
    }
}

/// A temporary folder of transcripts.
pub(crate) struct Transcripts {
    folder: TempDir,
}

impl Transcripts {
    pub(crate) fn new() -> Self {
        Self {
            folder: tempfile::tempdir().expect("a temporary folder"),
        }
    }

    /// The projects folder sessions are written under.
    pub(crate) fn projects(&self) -> &Path {
        self.folder.path()
    }

    /// A transcript opening on a person's prompt, then `lines`.
    pub(crate) fn transcript(&self, lines: &[Line]) -> Transcript {
        let path = self.folder.path().join("c.jsonl");
        Self::write(&path, lines);
        Transcript::at(path)
    }

    /// Appends `lines` to the transcript [`Transcripts::transcript`] wrote.
    pub(crate) fn append(&self, lines: &[Line]) {
        let path = self.folder.path().join("c.jsonl");
        let mut text = fs::read_to_string(&path).expect("the transcript");
        text.extend(lines.iter().map(Line::written));
        fs::write(&path, text).expect("a grown transcript");
    }

    /// A transcript opening on a person's prompt, then recorded lines as they were written.
    pub(crate) fn recorded(&self, lines: &[impl AsRef<str>]) -> Transcript {
        let path = self.folder.path().join("recorded.jsonl");
        Self::write(&path, &[]);
        let mut text = fs::read_to_string(&path).expect("the opening prompt");
        for line in lines {
            text.push_str(line.as_ref());
            text.push('\n');
        }
        fs::write(&path, text).expect("a recorded transcript");
        Transcript::at(path)
    }

    /// An empty transcript.
    pub(crate) fn empty(&self) -> Transcript {
        let path = self.folder.path().join("empty.jsonl");
        fs::write(&path, "").expect("an empty transcript");
        Transcript::at(path)
    }

    /// A session's transcript in a project folder.
    pub(crate) fn session(&self, project: &str, id: &SessionId, lines: &[Line]) {
        let folder = self.folder.path().join(project);
        fs::create_dir_all(&folder).expect("a project folder");
        Self::write(&folder.join(id.file_name()), lines);
    }

    fn write(path: &Path, lines: &[Line]) {
        let text: String = std::iter::once(&Line::prompt("u0", ""))
            .chain(lines)
            .map(Line::written)
            .collect();
        fs::write(path, text).expect("a transcript");
    }
}

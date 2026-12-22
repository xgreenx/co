//! Transcripts as Claude Code writes them, a catalog of roles, cards of a known length, and posts on the
//! staffed task's PR.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use co_core::{Body, Decision, Lenient, Message, Verdict};
use co_fidelity::agents::{CardLines, Input, Roles};
use co_fixtures::tasks::{HEAD, TaskFolder, URL, session, verdict_of};
use co_store::task::Task;
use serde::Serialize;

/// A test's result: any error fails it with its message.
pub(crate) type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The pin of the security auditor's card in the transcripts.
pub(crate) const PIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// A head before [`HEAD`].
pub(crate) const OLD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// When each transcript's brief came, and when its calls run unless a test dates them.
pub(crate) const BRIEFED: &str = "2026-11-04T00:00:00Z";

/// The security auditor's card at [`PIN`].
pub(crate) fn card() -> String {
    format!("personality/{PIN}.agents/security-auditor.md")
}

/// The roles catalog: four titled roles and one on a company brief.
pub(crate) fn roles() -> Roles {
    Roles::titled([
        ("manager", Some("Manager")),
        ("security-auditor", Some("Security auditor")),
        ("reviewer", Some("Reviewer")),
        ("developer", Some("Developer")),
        ("assistant", None),
    ])
}

/// Cards whose length nothing knows, as on a machine without the main checkout's pins.
pub(crate) struct Unknown;

impl CardLines for Unknown {
    fn lines(&self, _role: &str, _pin: Option<&str>) -> Option<usize> {
        None
    }
}

/// The security auditor's card at [`PIN`] is 348 lines; no other card's length is known.
pub(crate) struct Counted;

impl CardLines for Counted {
    fn lines(&self, role: &str, pin: Option<&str>) -> Option<usize> {
        (role == "security-auditor" && pin == Some(PIN)).then_some(348)
    }
}

/// A Read call's arguments.
pub(crate) fn read(path: &str, offset: Option<i64>, limit: Option<i64>) -> Input {
    Input {
        file_path: Lenient::Read(path.to_owned()),
        offset: offset.map_or_else(Lenient::default, Lenient::Read),
        limit: limit.map_or_else(Lenient::default, Lenient::Read),
        ..Input::default()
    }
}

/// A Bash call's arguments.
pub(crate) fn bash(command: &str) -> Input {
    Input {
        command: Lenient::Read(command.to_owned()),
        ..Input::default()
    }
}

/// One tool call in a transcript: its tool, its arguments, the text it returned, if any, and when it ran.
pub(crate) struct Call {
    /// The tool.
    pub(crate) name: &'static str,
    /// Its arguments.
    pub(crate) args: Args,
    /// What it returned; none for a call with no result yet.
    pub(crate) result: Option<String>,
    /// When it ran and returned.
    pub(crate) at: &'static str,
}

impl Call {
    /// A Read of `path`, whole, which returned `result`.
    pub(crate) fn read(path: &str, limit: Option<i64>) -> Call {
        Call {
            name: "Read",
            args: Args {
                file_path: Some(path.to_owned()),
                limit,
                ..Args::default()
            },
            result: Some("card".to_owned()),
            at: BRIEFED,
        }
    }

    /// A Bash call of `command`, which returned `result`.
    pub(crate) fn bash(command: &str, result: &str) -> Call {
        Call {
            name: "Bash",
            args: Args {
                command: Some(command.to_owned()),
                ..Args::default()
            },
            result: Some(result.to_owned()),
            at: BRIEFED,
        }
    }

    /// This call, run at `at`.
    pub(crate) fn at(self, at: &'static str) -> Call {
        Call { at, ..self }
    }
}

/// A tool call's arguments as Claude Code records them.
#[derive(Default, Serialize)]
pub(crate) struct Args {
    #[serde(skip_serializing_if = "Option::is_none")]
    file_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
}

/// A transcript line.
#[derive(Serialize)]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    subtype: Option<&'a str>,
    #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
    session_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timestamp: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<Said<'a>>,
}

#[derive(Serialize)]
struct Said<'a> {
    content: Content<'a>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Content<'a> {
    Text(&'a str),
    Blocks(Vec<Block<'a>>),
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block<'a> {
    ToolUse {
        id: String,
        name: &'a str,
        input: &'a Args,
    },
    ToolResult {
        tool_use_id: String,
        content: Vec<Block<'a>>,
    },
    Text {
        text: &'a str,
    },
}

/// A subagent's `.meta.json`.
#[derive(Serialize)]
pub(crate) struct Meta<'a> {
    #[serde(rename = "agentType")]
    pub(crate) agent_type: &'a str,
    pub(crate) description: &'a str,
}

/// A transcript at `path`: `brief` as its first user message, then each call with its result, and its meta file.
pub(crate) fn transcript(path: &Path, brief: &str, calls: &[Call], meta: Option<Meta<'_>>) -> Outcome<PathBuf> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let opening = Line::said("user", Content::Text(brief));
    let mut lines = vec![Line {
        session_id: Some("s-1"),
        timestamp: Some(BRIEFED),
        ..opening
    }];
    lines.extend(Line::calls(calls, 0));
    write(path, String::new(), &lines)?;
    if let Some(meta) = meta {
        fs::write(path.with_extension("meta.json"), serde_json::to_string(&meta)?)?;
    }
    Ok(path.to_path_buf())
}

/// `calls` added to the transcript at `path`, their ids after those of the calls it holds.
pub(crate) fn call(path: &Path, calls: &[Call]) -> Outcome {
    let written = fs::read_to_string(path)?;
    let first = written.lines().count();
    write(path, written, &Line::calls(calls, first))
}

/// A compaction at `at` added to the transcript at `path`: the context after it starts there.
pub(crate) fn compact(path: &Path, at: &str) -> Outcome {
    let line = Line {
        kind: "system",
        subtype: Some("compact_boundary"),
        session_id: None,
        timestamp: Some(at),
        content: Some("Conversation compacted"),
        message: None,
    };
    write(path, fs::read_to_string(path)?, &[line])
}

/// `lines` written after `written` to `path`.
fn write(path: &Path, mut written: String, lines: &[Line<'_>]) -> Outcome {
    for line in lines {
        written.push_str(&serde_json::to_string(line)?);
        written.push('\n');
    }
    Ok(fs::write(path, written)?)
}

impl<'a> Line<'a> {
    /// An undated line of `kind` saying `content`.
    fn said(kind: &'a str, content: Content<'a>) -> Line<'a> {
        Line {
            kind,
            subtype: None,
            session_id: None,
            timestamp: None,
            content: None,
            message: Some(Said { content }),
        }
    }

    /// Each call's tool use, then its result if it has one, numbered from `first`.
    fn calls(calls: &'a [Call], first: usize) -> Vec<Line<'a>> {
        let mut lines = Vec::new();
        for (n, call) in (first..).zip(calls) {
            let used = Block::ToolUse {
                id: format!("t{n}"),
                name: call.name,
                input: &call.args,
            };
            lines.push(Line {
                timestamp: Some(call.at),
                ..Line::said("assistant", Content::Blocks(vec![used]))
            });
            if let Some(result) = &call.result {
                let returned = Block::ToolResult {
                    tool_use_id: format!("t{n}"),
                    content: vec![Block::Text { text: result }],
                };
                lines.push(Line {
                    timestamp: Some(call.at),
                    ..Line::said("user", Content::Blocks(vec![returned]))
                });
            }
        }
        lines
    }
}

/// `text` added to the transcript at `path` as the agent's last words.
pub(crate) fn say(path: &Path, text: &str) -> Outcome {
    let line = Line::said("assistant", Content::Blocks(vec![Block::Text { text }]));
    write(path, fs::read_to_string(path)?, &[line])
}

/// `local_<key>` posting on PR 9 in the position `role`.
pub(crate) struct Poster<'a> {
    folder: &'a TaskFolder,
    task: &'a Task,
    session: String,
    role: &'a str,
}

impl<'a> Poster<'a> {
    pub(crate) fn new(folder: &'a TaskFolder, task: &'a Task, key: &str, role: &'a str) -> Poster<'a> {
        Poster {
            folder,
            task,
            session: format!("local_{key}"),
            role,
        }
    }

    /// Its verdict at `sha`, with `text` in the thread.
    pub(crate) fn verdict(&self, decision: Decision, sha: &str, text: &str) -> Outcome {
        let verdict = Verdict {
            sha: Some(sha.to_owned()),
            ..verdict_of(self.role, decision)
        };
        self.folder
            .append(&self.task.id, &session(&self.session), verdict.into(), Some(text))?;
        Ok(())
    }

    /// Its message at [`HEAD`].
    pub(crate) fn message(&self, text: &str) -> Outcome {
        let message = Message {
            subject: URL.to_owned(),
            sha: HEAD.to_owned(),
            role: self.role.to_owned(),
            required: Vec::new(),
            name: String::new(),
        };
        self.folder.append(
            &self.task.id,
            &session(&self.session),
            Body::Message(message),
            Some(text),
        )?;
        Ok(())
    }
}

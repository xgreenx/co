//! Logs as Claude Code, its process records, `co`'s message log, Kimi Code and the launchers write them, in the
//! folders a tally reads, and the tasks and staff the board asks with.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Build,
    Live,
    Pid,
    PrState,
    Presence,
    SessionRecord,
    SessionRecords,
    StaffRow,
};
use co_store::{
    Does,
    Mover,
    board::{
        Listed,
        ListedStep,
        Member,
        Pr,
    },
    task::{
        Asks,
        Step,
        Turn,
    },
};
use co_usage::{
    Ask,
    Document,
    JobSpend,
    Jobs,
    Places,
    Prices,
    Reviewed,
    Tally,
    Tokens,
    Verdicts,
    document::TaskSpend,
    lines::Reader,
    log::{
        Log as Read,
        LogReader,
    },
    prices::FILE,
    refs::Words,
};
use indexmap::IndexMap;
use jiff::Timestamp;
use serde::Serialize;
use std::collections::BTreeMap;
use tempfile::TempDir;

pub(crate) const PR_7: &str = "https://github.com/o/r/pull/7";
pub(crate) const PR_9: &str = "https://github.com/o/r/pull/9";
pub(crate) const MODEL: &str = "claude-opus-5-5";

/// One transcript record.
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(crate) enum Line {
    User {
        timestamp: String,
        #[serde(rename = "isMeta", skip_serializing_if = "std::ops::Not::not")]
        meta: bool,
        message: Said,
    },
    Assistant {
        #[serde(rename = "requestId")]
        request: String,
        timestamp: String,
        message: Answered,
    },
    Attachment {
        timestamp: String,
        attachment: Attached,
    },
}

/// A record that is no message.
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Attached {
    HookAdditionalContext { content: Vec<String> },
}

#[derive(Clone, Serialize)]
pub(crate) struct Said {
    role: &'static str,
    content: Content,
}

#[derive(Clone, Serialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Blocks(Vec<Block>),
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    ToolResult {
        tool_use_id: String,
        content: String,
    },
    ToolUse {
        name: String,
        id: String,
        input: Input,
    },
    Text {
        text: String,
    },
}

/// A tool call's input.
#[derive(Clone, Serialize)]
#[serde(untagged)]
pub(crate) enum Input {
    Description { description: String },
    Command { command: String },
    File { file_path: String },
}

#[derive(Clone, Serialize)]
pub(crate) struct Answered {
    model: String,
    content: Vec<Block>,
    usage: Usage,
}

/// A Claude request's `usage`.
#[derive(Clone, Default, Serialize)]
pub(crate) struct Usage {
    pub(crate) input_tokens: u64,
    pub(crate) output_tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cache_creation_input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cache_read_input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cache_creation: Option<CacheCreation>,
}

/// How a request's cache writes split by lifetime.
#[derive(Clone, Default, Serialize)]
pub(crate) struct CacheCreation {
    pub(crate) ephemeral_1h_input_tokens: u64,
    pub(crate) ephemeral_5m_input_tokens: u64,
}

/// A tool call: its name, id and input.
pub(crate) struct Tool(pub(crate) &'static str, pub(crate) String, pub(crate) Input);

impl Tool {
    pub(crate) fn agent(id: &str, description: &str) -> Tool {
        Tool(
            "Agent",
            id.to_owned(),
            Input::Description {
                description: description.to_owned(),
            },
        )
    }

    pub(crate) fn bash(id: &str, command: &str) -> Tool {
        Tool(
            "Bash",
            id.to_owned(),
            Input::Command {
                command: command.to_owned(),
            },
        )
    }

    pub(crate) fn file(name: &'static str, id: &str) -> Tool {
        Tool(
            name,
            id.to_owned(),
            Input::File {
                file_path: "/x".to_owned(),
            },
        )
    }

    /// `co msg inbox` as the member runs it.
    pub(crate) fn inbox(id: &str) -> Tool {
        Tool::bash(id, "/home/acme/bin/co msg inbox")
    }
}

/// A time on 2026-11-01, `hh:mm`, as the transcripts stamp it.
fn on_the_first(at: &str) -> String {
    format!("2026-11-01T{at}:00Z")
}

impl Line {
    /// A prompt at `hh:mm` on 2026-11-01.
    pub(crate) fn user(text: &str, at: &str) -> Line {
        Line::User {
            timestamp: on_the_first(at),
            meta: false,
            message: Said {
                role: "user",
                content: Content::Text(text.to_owned()),
            },
        }
    }

    /// The feedback of a hook that kept the turn going, at `hh:mm` on 2026-11-01.
    pub(crate) fn feedback(text: &str, at: &str) -> Line {
        Line::User {
            timestamp: on_the_first(at),
            meta: true,
            message: Said {
                role: "user",
                content: Content::Text(format!("Stop hook feedback:\n{text}")),
            },
        }
    }

    /// A text a hook added to a prompt or a tool's result, at `hh:mm` on 2026-11-01.
    pub(crate) fn added(text: &str, at: &str) -> Line {
        Line::Attachment {
            timestamp: on_the_first(at),
            attachment: Attached::HookAdditionalContext {
                content: vec![text.to_owned()],
            },
        }
    }

    /// A tool's result at `hh:mm` on 2026-11-01.
    pub(crate) fn result(tool_use: &str, text: &str, at: &str) -> Line {
        Line::User {
            timestamp: on_the_first(at),
            meta: false,
            message: Said {
                role: "user",
                content: Content::Blocks(vec![Block::ToolResult {
                    tool_use_id: tool_use.to_owned(),
                    content: text.to_owned(),
                }]),
            },
        }
    }

    /// One record of request `request`: `tokens` input tokens and the tool calls, at `hh:mm`, or unstamped for "".
    pub(crate) fn assistant(
        request: &str,
        tokens: u64,
        tools: Vec<Tool>,
        at: &str,
    ) -> Line {
        let content = if tools.is_empty() {
            vec![Block::Text {
                text: "…".to_owned(),
            }]
        } else {
            tools
                .into_iter()
                .map(|Tool(name, id, input)| Block::ToolUse {
                    name: name.to_owned(),
                    id,
                    input,
                })
                .collect()
        };
        Line::Assistant {
            request: request.to_owned(),
            timestamp: if at.is_empty() {
                String::new()
            } else {
                on_the_first(at)
            },
            message: Answered {
                model: MODEL.to_owned(),
                content,
                usage: Usage {
                    input_tokens: tokens,
                    ..Usage::default()
                },
            },
        }
    }

    /// The request answered by `model`.
    pub(crate) fn by(mut self, model: &str) -> Line {
        if let Line::Assistant { message, .. } = &mut self {
            message.model = model.to_owned();
        }
        self
    }

    /// The record stamped at `when`, a whole ISO time.
    pub(crate) fn stamped(mut self, when: &str) -> Line {
        match &mut self {
            Line::User { timestamp, .. }
            | Line::Assistant { timestamp, .. }
            | Line::Attachment { timestamp, .. } => {
                *timestamp = when.to_owned();
            }
        }
        self
    }

    /// A `co msg` call and what it printed, both at `when`.
    pub(crate) fn send(
        tool_use: &str,
        command: &str,
        printed: &str,
        when: &str,
    ) -> [Line; 2] {
        [
            Line::assistant(
                &format!("q{tool_use}"),
                0,
                vec![Tool::bash(tool_use, command)],
                "",
            )
            .stamped(when),
            Line::result(tool_use, printed, "12:00").stamped(when),
        ]
    }
}

/// A message as `co msg inbox` prints it.
pub(crate) fn message(id: &str, body: &str) -> String {
    format!("{id} from lead-1 to rev-1 (rev-1) at 2026-11-01T12:00:00+00:00\n{body}\n")
}

/// A message as a hook or a prompt carries it: its text quoted under its header line, after a line that says whose
/// words follow.
pub(crate) fn carried(id: &str, body: &str) -> String {
    let quoted: String = body.lines().map(|line| format!("\n> {line}")).collect();
    format!(
        "Company messages for you.\n\n{id} from lead-1 to rev-1 (rev-1) at 2026-11-01T12:00:00+00:00{quoted}"
    )
}

/// A subagent's `.meta.json`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Meta {
    pub(crate) tool_use_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<String>,
    pub(crate) spawn_depth: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) finished: Option<Finished>,
}

/// A meta's `finished`, as Claude Code writes it or as a number.
#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum Finished {
    Said(bool),
    Counted(f64),
}

/// A line of `co`'s message log.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Mail {
    Sent {
        v: u32,
        id: String,
        sender: String,
        to: Vec<String>,
        #[serde(skip_serializing_if = "String::is_empty")]
        text: String,
    },
    Read {
        v: u32,
        id: String,
        reader: String,
    },
}

impl Mail {
    pub(crate) fn sent(id: &str, sender: &str, to: &[&str], text: &str) -> Mail {
        Mail::Sent {
            v: 1,
            id: id.to_owned(),
            sender: sender.to_owned(),
            to: to.iter().map(|member| (*member).to_owned()).collect(),
            text: text.to_owned(),
        }
    }

    pub(crate) fn read(id: &str, reader: &str) -> Mail {
        Mail::Read {
            v: 1,
            id: id.to_owned(),
            reader: reader.to_owned(),
        }
    }
}

/// A turn a launcher recorded in `usage.jsonl`.
#[derive(Serialize)]
pub(crate) struct Spent {
    pub(crate) at: String,
    pub(crate) model: String,
    pub(crate) asked: Vec<String>,
    #[serde(flatten)]
    pub(crate) tokens: SpentTokens,
}

/// The tokens of a [`Spent`] turn.
#[derive(Clone, Copy, Default, Serialize)]
pub(crate) struct SpentTokens {
    pub(crate) input: u64,
    pub(crate) cache_read: u64,
    pub(crate) output: u64,
}

impl Spent {
    pub(crate) fn of(
        at: &str,
        model: &str,
        asked: &[&str],
        tokens: SpentTokens,
    ) -> Spent {
        Spent {
            at: at.to_owned(),
            model: model.to_owned(),
            asked: asked.iter().map(|id| (*id).to_owned()).collect(),
            tokens,
        }
    }
}

/// A log file of JSON lines.
pub(crate) struct Log(pub(crate) PathBuf);

impl Log {
    /// Writes `lines`, one JSON object each, in place of what it held.
    pub(crate) fn write<T: Serialize>(&self, lines: &[T]) {
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)
                .unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
        }
        fs::write(&self.0, Log::text(lines))
            .unwrap_or_else(|e| panic!("{}: {e}", self.0.display()));
    }

    /// Adds `lines` at its end.
    pub(crate) fn append<T: Serialize>(&self, lines: &[T]) {
        self.append_bytes(Log::text(lines).as_bytes());
    }

    /// Adds `bytes` at its end.
    pub(crate) fn append_bytes(&self, bytes: &[u8]) {
        let mut file = OpenOptions::new()
            .append(true)
            .open(&self.0)
            .unwrap_or_else(|e| panic!("{}: {e}", self.0.display()));
        file.write_all(bytes)
            .unwrap_or_else(|e| panic!("{}: {e}", self.0.display()));
    }

    fn text<T: Serialize>(lines: &[T]) -> String {
        lines
            .iter()
            .map(|line| {
                serde_json::to_string(line).unwrap_or_else(|e| panic!("{e}")) + "\n"
            })
            .collect()
    }
}

/// The folders a tally reads, under one temporary root.
pub(crate) struct Company {
    root: TempDir,
    /// The verdicts its members gave.
    given: Arc<Given>,
    /// What its tallies count tokens at.
    pub(crate) prices: Live<Prices>,
}

/// Verdicts as the store tells them.
#[derive(Default)]
pub(crate) struct Given(Mutex<Vec<Reviewed>>);

impl Verdicts for Given {
    fn given(&self) -> Vec<Reviewed> {
        self.0.lock().unwrap_or_else(|e| panic!("{e}")).clone()
    }
}

impl Company {
    pub(crate) fn new() -> Company {
        let root = TempDir::new().unwrap_or_else(|e| panic!("{e}"));
        let company = Company {
            root,
            given: Arc::default(),
            prices: Live::default(),
        };
        fs::create_dir_all(company.places().sessions.0).unwrap_or_else(|e| panic!("{e}"));
        company
    }

    pub(crate) fn root(&self) -> &Path {
        self.root.path()
    }

    pub(crate) fn places(&self) -> Places {
        let root = self.root();
        Places {
            projects: root.join("projects"),
            stored: root.join("conversations"),
            sessions: SessionRecords(root.join("sessions")),
            harness: root.join("co-harness"),
            jobs: Jobs::of(&root.join("members"), root),
            messages: root.join("messages"),
            build: Build::at(root.join("build")),
            history: root.join("api-history.jsonl"),
            kept: root.join("kept"),
        }
    }

    /// Has `session` give a verdict on `task` at `hh:mm`.
    pub(crate) fn verdict(&self, session: &str, task: &str, at: &str) {
        self.given
            .0
            .lock()
            .unwrap_or_else(|e| panic!("{e}"))
            .push(Reviewed {
                task: task.to_owned(),
                session: session.to_owned(),
                at: on_the_first(at).parse().unwrap_or_else(|e| panic!("{e}")),
            });
    }

    /// Those given so far.
    pub(crate) fn verdicts(&self) -> Arc<dyn Verdicts> {
        Arc::clone(&self.given) as Arc<_>
    }

    /// Writes the build's roles file, `text`.
    pub(crate) fn roles(&self, text: &str) {
        let build = self.places().build;
        fs::create_dir_all(build.path()).unwrap_or_else(|e| panic!("{e}"));
        fs::write(build.path().join("roles.toml"), text)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// Writes `text` as the build's file of prices and has the tallies go by it.
    pub(crate) fn reprice(&self, text: &str) {
        let build = self.places().build;
        fs::create_dir_all(build.path()).unwrap_or_else(|e| panic!("{e}"));
        fs::write(build.path().join(FILE), text).unwrap_or_else(|e| panic!("{e}"));
        self.prices
            .take(Prices::of(&build).unwrap_or_else(|e| panic!("{e}")));
    }

    /// A tally reading whole logs, from what earlier tallies kept.
    pub(crate) fn tally(&self) -> Tally {
        Tally::new(self.places(), self.verdicts(), self.prices.clone())
    }

    /// A new tally's answer to `ask` now, once its first pass ended: as a restarted daemon answers.
    pub(crate) fn answer(&self, ask: &Ask) -> Document {
        let tally = self.tally();
        tally.first_pass();
        tally.answer(ask, Timestamp::now())
    }

    /// The project folder the members' transcripts are in.
    pub(crate) fn project(&self) -> PathBuf {
        self.places().projects.join("-home-acme")
    }

    /// A member's launcher folder.
    pub(crate) fn launcher(&self, member: &str) -> PathBuf {
        self.places().harness.join(member)
    }

    /// Claude session `name`'s transcript.
    pub(crate) fn transcript(&self, name: &str) -> Log {
        Log(self.project().join(format!("{name}.jsonl")))
    }

    /// Records this test's own process as the claude of app id `host`, running Claude session `session`.
    pub(crate) fn running(
        &self,
        session: &str,
        host: &str,
        status: Option<&str>,
    ) -> SessionRecord {
        let own = Pid::own()
            .read()
            .unwrap_or_else(|| panic!("this process is not listed"));
        let record = SessionRecord {
            pid: Some(own.pid.0),
            proc_start: Some(own.start().started),
            session_id: Some(session.to_owned()),
            host_session_id: Some(host.to_owned()),
            status: status.map(str::to_owned),
            ..SessionRecord::default()
        };
        self.record(&record);
        record
    }

    /// Writes `record` as claude does, in place of the last one written.
    pub(crate) fn record(&self, record: &SessionRecord) {
        let text = serde_json::to_string(record).unwrap_or_else(|e| panic!("{e}"));
        fs::write(self.places().sessions.0.join("1.json"), text)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// Writes subagent `agent`'s transcript and meta under Claude session `session`.
    pub(crate) fn agent(
        &self,
        session: &str,
        agent: &str,
        lines: &[Line],
        meta: &Meta,
    ) -> Log {
        let folder = self.project().join(session).join("subagents");
        let log = Log(folder.join(format!("{agent}.jsonl")));
        log.write(lines);
        let text = serde_json::to_string(meta).unwrap_or_else(|e| panic!("{e}"));
        fs::write(folder.join(format!("{agent}.meta.json")), text)
            .unwrap_or_else(|e| panic!("{e}"));
        log
    }

    /// Adds `job` to the jobs of `session`.
    pub(crate) fn ran(&self, session: &str, job: &JobSpend) {
        self.places()
            .jobs
            .add(session, job)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// Copies the suite's data file `name` to `to`.
    pub(crate) fn copy(&self, name: &str, to: &Path) {
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder).unwrap_or_else(|e| panic!("{e}"));
        }
        fs::copy(Company::data(name), to).unwrap_or_else(|e| panic!("{name}: {e}"));
    }

    /// The suite's data file `name`.
    pub(crate) fn data(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("usage")
            .join("data")
            .join(name)
    }
}

/// A job that ended at `at`, on Sonnet with one web search: `input` input tokens at `usd` in all.
pub(crate) fn job(at: &str, input: u64, usd: f64) -> JobSpend {
    JobSpend {
        at: at.parse().unwrap_or_else(|e| panic!("{e}")),
        model: "claude-sonnet-5-5".to_owned(),
        tokens: Tokens {
            usd,
            ..Tokens::counted(input, 0, 0, 0)
        },
        searches: 1,
    }
}

/// A member row.
pub(crate) fn seat(session: &str, role: &str) -> Member {
    Member {
        session: session.to_owned(),
        role: role.to_owned(),
        name: String::new(),
        repo: None,
        claude: Vec::new(),
    }
}

/// Task `id` as the board lists it, in execution, with no step, member or PR.
pub(crate) fn listed(id: &str) -> Listed {
    Listed {
        id: id.to_owned(),
        title: String::new(),
        step: Step::Execution,
        route: None,
        steps: Vec::new(),
        members: Vec::new(),
        prs: Vec::new(),
        blockers: Vec::new(),
        orbit: None,
        placed: None,
        decisions: 0,
    }
}

/// When the tasks opened, and each PR was linked.
pub(crate) fn opened() -> At {
    "2026-11-01T11:00:00+00:00".parse().expect("a moment")
}

/// The PR at `url` as the board lists it, on its author's move.
pub(crate) fn linked(url: &str) -> Pr {
    Pr {
        url: url.parse().expect("a pull request"),
        author: String::new(),
        linked: opened(),
        state: PrState::Open,
        mover: Some(Mover::Author(Does::Review)),
        turn: Some(Turn {
            asks: Some(Asks::Own),
            since: opened(),
            sha: None,
            notify: Vec::new(),
            missing: Vec::new(),
            decide: Vec::new(),
        }),
        seats: Vec::new(),
        rounds: Vec::new(),
        rests_on: None,
    }
}

/// A standing member, idle, named as its session is without `local_`.
pub(crate) fn standing(session: &str, role: &str) -> StaffRow {
    StaffRow {
        session: session.to_owned(),
        name: session.strip_prefix("local_").unwrap_or(session).to_owned(),
        role: role.to_owned(),
        hired: String::new(),
        state: Presence::Idle,
        since: None,
        unread: 0,
        woke: None,
        limits: Vec::new(),
        older_settings: false,
    }
}

/// `co task list --json`'s tasks, `co` filing the developer of the second task once more under its Claude id, and a
/// standing reviewer on no task.
pub(crate) fn co() -> Ask {
    Ask {
        tasks: vec![
            Listed {
                steps: vec![ListedStep {
                    step: Step::Intake,
                    at: opened(),
                    note: String::new(),
                }],
                members: vec![seat("local_m", "manager"), seat("local_d", "developer")],
                ..listed("T-0001")
            },
            Listed {
                prs: vec![linked(PR_7)],
                members: vec![
                    seat("local_m", "manager"),
                    seat("local_d", "developer"),
                    seat("cd", "developer"),
                    seat("local_r", "reviewer"),
                ],
                ..listed("T-0002")
            },
            Listed {
                prs: vec![linked(PR_9)],
                ..listed("T-0003")
            },
        ],
        staff: Some(vec![standing("local_s", "reviewer")]),
        since: None,
    }
}

/// What the tests read off a document.
pub(crate) trait Counts {
    /// `task`'s input tokens; 0 where it counts none.
    fn input(&self, task: &str) -> u64;
    /// `key`'s input tokens on `task`; 0 where it counts none.
    fn member_input(&self, task: &str, key: &str) -> u64;
    /// `key`'s USD on `task`.
    fn member_usd(&self, task: &str, key: &str) -> f64;
    /// Each task's input tokens.
    fn inputs(&self) -> Vec<(String, u64)>;
    /// What it counts: tasks, untied and days.
    fn spend(
        &self,
    ) -> (
        IndexMap<String, TaskSpend>,
        IndexMap<String, Tokens>,
        BTreeMap<String, f64>,
    );
}

impl Counts for Document {
    fn input(&self, task: &str) -> u64 {
        self.tasks.get(task).map_or(0, |spend| spend.total.input)
    }

    fn member_input(&self, task: &str, key: &str) -> u64 {
        self.tasks
            .get(task)
            .and_then(|spend| spend.members.get(key))
            .map_or(0, |member| member.tokens.input)
    }

    fn member_usd(&self, task: &str, key: &str) -> f64 {
        self.tasks[task].members[key].tokens.usd
    }

    fn inputs(&self) -> Vec<(String, u64)> {
        self.tasks
            .iter()
            .map(|(task, spend)| (task.clone(), spend.total.input))
            .collect()
    }

    fn spend(
        &self,
    ) -> (
        IndexMap<String, TaskSpend>,
        IndexMap<String, Tokens>,
        BTreeMap<String, f64>,
    ) {
        (self.tasks.clone(), self.untied.clone(), self.days.clone())
    }
}

/// A log read directly, a piece at a time, as the tally reads it.
pub(crate) trait Reading {
    /// Reads one piece of up to `piece` bytes of `path` past its cursor.
    fn read_piece(&mut self, path: &Path, piece: u64);
    /// Reads `path` past its cursor to its end, `piece` bytes at a time: the offset after each read.
    fn read_on(&mut self, path: &Path, piece: u64) -> Vec<u64>;
    /// Each turn's named tasks and input tokens.
    fn turns(&self) -> Vec<(Vec<String>, u64)>;
}

impl Reading for Read {
    fn read_piece(&mut self, path: &Path, piece: u64) {
        let size = fs::metadata(path).map_or(0, |meta| meta.len());
        let grown = self.cursor.grow(
            path,
            size,
            LogReader {
                reader: &mut Reader::default(),
                piece,
                prices: &Prices::default(),
                launchers: path.parent().unwrap_or(path),
            },
        );
        self.cursor = grown.cursor;
        self.add(&grown.entries, &mut Words::default());
    }

    fn read_on(&mut self, path: &Path, piece: u64) -> Vec<u64> {
        let size = fs::metadata(path).map_or(0, |meta| meta.len());
        let mut ends = Vec::new();
        while self.cursor.offset() < size {
            let before = self.cursor.offset();
            self.read_piece(path, piece);
            ends.push(self.cursor.offset());
            if self.cursor.offset() == before {
                break;
            }
        }
        ends
    }

    fn turns(&self) -> Vec<(Vec<String>, u64)> {
        self.every_turn()
            .map(|turn| {
                (
                    turn.named().iter().map(ToString::to_string).collect(),
                    turn.tokens().input,
                )
            })
            .collect()
    }
}

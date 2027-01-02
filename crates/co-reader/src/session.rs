//! One reading: a headless Claude session given the note, whose only tools are the look-ups.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    Replace as _,
    RunError,
    attached::FileKind,
    company::OWNER,
};
use co_ledger::notes::Event;
use co_usage::{
    Fault,
    Headless,
    HeadlessEnd,
    SignedIn as _,
    Tokens,
};
use serde::{
    Deserialize,
    Serialize,
    de::{
        DeserializeOwned,
        IgnoredAny,
    },
};
use thiserror::Error;

use crate::{
    config::ReaderToml,
    files::FileBytes,
    reading::{
        Answer,
        EventIs,
        Judged,
        SCHEMA,
        Session,
        Unproved,
    },
    screen::Screen,
};

/// The session's whole system prompt, the owner's name written `{owner}`.
const PROMPT: &str = include_str!("prompt.md");
/// The most characters of a text of a writer's that a session is given.
const GIVEN: usize = 8_000;
/// The tool server's name, and the rule that lets the session call each of its tools.
const SERVER: &str = "look";
pub(crate) const TOOLS: &str = "mcp__look";
/// How long one reading may take.
const DEADLINE: Duration = Duration::from_secs(10 * 60);
/// The caller's variables the session keeps: its PATH, home and user, so it signs in as the user does, and its locale.
const KEPT: [&str; 4] = ["PATH", "HOME", "USER", "LANG"];

/// The surroundings of a claude without a window.
pub(crate) trait Bare {
    /// The environment a session runs with: [`KEPT`] of these.
    fn bare(&self) -> Env;
}

impl Bare for Env {
    fn bare(&self) -> Env {
        Headless::env(self, &KEPT)
    }
}

/// What a session that answers in a schema is held to.
pub(crate) struct Bounds<'b> {
    /// The answer's schema.
    pub(crate) schema: &'b str,
    /// The most it may cost, in dollars at list price; none where its model costs nothing.
    pub(crate) dollars: Option<&'b str>,
    /// The look-ups it is served, as [`served`] writes them; none for a session without a tool.
    pub(crate) looks: Option<&'b str>,
    /// Whether it is given [`Block`]s, as [`Block::line`] writes them, and no plain text.
    pub(crate) blocks: bool,
}

impl<'b> Bounds<'b> {
    /// Its flags. With look-ups or blocks it prints each step, as [`Heard`] reads them, else its [`HeadlessEnd`] alone.
    pub(crate) fn flags(&self) -> Vec<&'b str> {
        let mut flags = vec!["--json-schema", self.schema.trim_end()];
        if let Some(dollars) = self.dollars {
            flags.extend(["--max-budget-usd", dollars]);
        }
        if let Some(servers) = self.looks {
            flags.extend(["--allowedTools", TOOLS, "--mcp-config", servers]);
        }
        if self.blocks {
            flags.extend(["--input-format", "stream-json"]);
        }
        match self.looks.is_some() || self.blocks {
            true => flags.extend(["--output-format", "stream-json", "--verbose"]),
            false => flags.extend(["--output-format", "json"]),
        }
        flags
    }
}

/// The file of the key, in the folder of the application it pays for.
pub const API_KEY: &str = "api-key";

/// The key of an API account, which pays for a session in place of the user's sign-in. It is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

/// A text that is no key: empty, or with a space or a line break in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("no API key: it is empty, or holds a space or a line break")]
pub struct NoApiKey;

impl FromStr for ApiKey {
    type Err = NoApiKey;

    fn from_str(text: &str) -> Result<ApiKey, NoApiKey> {
        let key = text.trim();
        match key.is_empty() || !key.chars().all(|c| c.is_ascii_graphic()) {
            true => Err(NoApiKey),
            false => Ok(ApiKey(key.to_owned())),
        }
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(..)")
    }
}

impl ApiKey {
    /// The key that [`ApiKey::keep`] left in `folder`.
    pub fn read(folder: &Path) -> io::Result<ApiKey> {
        let text = fs::read_to_string(folder.join(API_KEY))?;
        text.parse()
            .map_err(|error: NoApiKey| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// Writes it into `folder`, in a file that this account alone reads.
    pub fn keep(&self, folder: &Path) -> io::Result<()> {
        folder.join(API_KEY).replace_with(self.0.as_bytes())
    }

    /// The header that a call of the API carries it in.
    pub(crate) fn header(&self) -> String {
        format!("x-api-key: {}", self.0)
    }

    /// The environment of a session this key pays for: [`Bare::bare`] of `caller`, at home in `home`, a folder without a
    /// sign-in, so that a refused key ends the session. It writes nowhere else, and claude leaves out the
    /// calls that no answer needs: telemetry, error reports and the look for a newer version. [`Headless`] leaves these on
    /// for the sessions of the company's own.
    fn session(&self, caller: &Env, home: &Path) -> Env {
        let mut env = caller.bare();
        env.0.remove(&OsString::from("USER"));
        for name in ["HOME", "CLAUDE_CONFIG_DIR", "TMPDIR", "CLAUDE_CODE_TMPDIR"] {
            env.0.insert(name.into(), home.into());
        }
        env.0.insert(
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(),
            "1".into(),
        );
        env.0
            .insert("ANTHROPIC_API_KEY".into(), self.0.clone().into());
        env
    }
}

/// Who pays for a session, and by that where it is at home.
#[derive(Clone, Debug)]
pub enum Payer {
    /// An API account.
    Key {
        /// Its key.
        key: ApiKey,
        /// The sessions' home, which holds no sign-in.
        home: PathBuf,
        /// The curl that asks the API for what no session is needed for.
        curl: PathBuf,
    },
    /// Whoever calls, by their own sign-in to Claude.
    Caller,
}

impl Payer {
    /// The flags of claude that go with it: `--bare` takes no sign-in but the key.
    pub(crate) fn flags(&self) -> &'static [&'static str] {
        match self {
            Payer::Key { .. } => &["--bare"],
            Payer::Caller => &[],
        }
    }

    /// The environment of a session it pays for, out of `caller`'s.
    pub(crate) fn session(&self, caller: &Env) -> Env {
        match self {
            Payer::Key { key, home, .. } => key.session(caller, home),
            Payer::Caller => caller.bare().signed_in(),
        }
    }
}

/// `document` as the JSON a session is given, each `@` escaped.
pub(crate) fn input(document: &impl Serialize) -> Result<String, serde_json::Error> {
    Ok(serde_json::to_string_pretty(document)?.replace('@', "\\u0040"))
}

/// A part of what a session is given at once.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Block<'b> {
    Image { source: Source<'b> },
    Document { source: Source<'b> },
    Text { text: String },
}

/// A message to a model.
#[derive(Serialize)]
pub(crate) struct Said<'b> {
    role: &'static str,
    content: &'b [Block<'b>],
}

impl<'b> Said<'b> {
    /// That of a user, who gives `blocks`.
    pub(crate) fn by_user(blocks: &'b [Block<'b>]) -> Said<'b> {
        Said {
            role: "user",
            content: blocks,
        }
    }
}

/// The bytes of a [`Block`].
#[derive(Serialize)]
pub(crate) struct Source<'b> {
    r#type: &'static str,
    media_type: &'static str,
    data: &'b FileBytes,
}

impl<'b> Block<'b> {
    /// The file `data` of `kind`, a picture or a PDF.
    pub(crate) fn of(kind: FileKind, data: &'b FileBytes) -> Block<'b> {
        let source = Source {
            r#type: "base64",
            media_type: kind.content_type(),
            data,
        };
        match kind {
            FileKind::Pdf => Block::Document { source },
            _ => Block::Image { source },
        }
    }

    /// `text`, which [`input`] wrote.
    pub(crate) fn text(text: String) -> Block<'b> {
        Block::Text { text }
    }

    /// `blocks` as the one line that a session with `--input-format stream-json` reads.
    pub(crate) fn line(blocks: &[Block<'_>]) -> Result<String, serde_json::Error> {
        #[derive(Serialize)]
        struct Line<'l> {
            r#type: &'static str,
            message: Said<'l>,
        }
        let line = Line {
            r#type: "user",
            message: Said::by_user(blocks),
        };
        Ok(serde_json::to_string(&line)? + "\n")
    }
}

/// What the reader is given of one note.
#[derive(Clone, Debug, Serialize)]
pub struct Asked<'n, N> {
    /// The note, as its ledger holds it.
    pub note: &'n N,
    /// Its text.
    #[serde(skip)]
    pub text: &'n str,
    /// What we have already that is nearest to it.
    pub have: Vec<Opened>,
    /// The live notes it ends once it is live, each whole.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<&'n N>,
    /// The event that brings it, wherever its ledger holds that; none for a note found by its words alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<&'n Event>,
    /// What its event is to it.
    #[serde(skip)]
    pub event_is: EventIs,
    /// Its source and what shows the harm, opened: the text around each quote.
    pub opened: Vec<Opened>,
    /// How often its event fired in the last week; none when nobody counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fired: Option<u32>,
    /// Places where it fired; the reader numbers them from 1.
    pub places: Vec<Opened>,
}

/// A place a note names, and the text that stands there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    /// Where.
    pub place: String,
    /// What stands there; what was looked for and not found is said in words.
    pub text: String,
}

impl Opened {
    /// The place as the reader may see it.
    pub fn shown(self, screen: &Screen<'_>) -> Opened {
        Opened {
            place: screen.shown(self.place),
            text: screen.shown(self.text),
        }
    }
}

/// Starts readings.
pub struct Reader<'r> {
    /// What runs `claude`.
    pub runner: &'r dyn CommandRunner,
    /// The program to run, `Home::claude`.
    pub program: PathBuf,
    /// The model and its cap.
    pub config: &'r ReaderToml,
    /// The command line that serves the look-ups.
    pub server: Vec<String>,
    /// The caller's environment, of which the session keeps [`KEPT`].
    pub env: Env,
    /// The folder it runs in.
    pub folder: PathBuf,
}

/// Why a reading gave no verdict. The note stays as it was.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The question did not write, or an answer did not read.
    #[error("the reader's {what}: {source}")]
    Json {
        /// Which text.
        what: &'static str,
        /// Why.
        source: serde_json::Error,
    },
    /// claude did not run to its end.
    #[error("the reader: {0}")]
    Run(#[from] RunError),
    /// The model had no look-ups, so it judged from the note alone.
    #[error("the reader's look-ups did not reach it")]
    Unserved {
        /// What it cost.
        spent: Tokens,
    },
    /// claude ended without an answer.
    #[error("the reader gave no answer: {said}")]
    Unanswered {
        /// What it says.
        said: String,
        /// What kept it from one.
        fault: Fault,
        /// What it cost until then.
        spent: Tokens,
    },
    /// claude ended and printed no result, so nobody knows what it cost.
    #[error("the reader gave no answer: claude printed no result")]
    Silent,
    /// Its answer is no verdict.
    #[error("{source}")]
    Unproved {
        /// Why.
        source: Unproved,
        /// What it cost.
        spent: Tokens,
    },
    /// Its answer fits its schema and says nothing that holds together.
    #[error("the answer does not hold together: {why}")]
    Askew {
        /// Why.
        why: &'static str,
        /// What it cost.
        spent: Tokens,
    },
}

impl ReadError {
    /// What the reading cost before it failed; none where claude never said.
    pub fn spent(&self) -> Option<&Tokens> {
        match self {
            ReadError::Unserved { spent }
            | ReadError::Unanswered { spent, .. }
            | ReadError::Unproved { spent, .. }
            | ReadError::Askew { spent, .. } => Some(spent),
            ReadError::Json { .. } | ReadError::Run(_) | ReadError::Silent => None,
        }
    }

    /// The same in dollars, and 0 where claude did not start.
    pub fn dollars(&self) -> Option<f64> {
        match self {
            ReadError::Run(RunError::Spawn { .. }) => Some(0.0),
            _ => self.spent().map(|tokens| tokens.usd),
        }
    }

    /// Whether it keeps every note from a verdict for now, and not the one that was read alone.
    pub fn stops_all(&self) -> bool {
        match self {
            ReadError::Run(error) => matches!(error, RunError::Spawn { .. }),
            ReadError::Unanswered { fault, .. } => match fault {
                Fault::SignIn | Fault::Model | Fault::Limit | Fault::Service => true,
                Fault::Money | Fault::Other => false,
            },
            ReadError::Json { .. }
            | ReadError::Unserved { .. }
            | ReadError::Silent
            | ReadError::Unproved { .. }
            | ReadError::Askew { .. } => false,
        }
    }

    /// Its kind, without a word of the session's, which may quote what it was shown.
    pub fn kind(&self) -> String {
        match self {
            ReadError::Json { what, .. } => format!("the reader's {what} does not read"),
            ReadError::Run(RunError::Spawn { .. }) => "claude did not start".to_owned(),
            ReadError::Run(RunError::Timeout { deadline, .. }) => {
                format!("claude ran past {deadline:?} and was ended")
            }
            ReadError::Run(_) => "claude did not run to its end".to_owned(),
            ReadError::Unanswered { fault, .. } => {
                let why = match fault {
                    Fault::SignIn => {
                        "claude's sign-in is refused, or nobody is signed in"
                    }
                    Fault::Model => "its model is not there, or not for this account",
                    Fault::Money => "it spent all that one reading may cost",
                    Fault::Limit => "the account's limit is reached",
                    Fault::Service => "the vendor's service failed",
                    Fault::Other => "its session ended without one",
                };
                format!("the reader gave no answer: {why}")
            }
            ReadError::Unserved { .. }
            | ReadError::Silent
            | ReadError::Unproved { .. }
            | ReadError::Askew { .. } => self.to_string(),
        }
    }
}

/// `--mcp-config`'s text.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Servers<'s> {
    mcp_servers: BTreeMap<&'static str, Served<'s>>,
}

/// The text of `--mcp-config` for the command line `server`, which serves the look-ups.
pub(crate) fn served(server: &[String]) -> Result<String, serde_json::Error> {
    let (command, args) = server
        .split_first()
        .map_or(("", &[][..]), |(c, a)| (c.as_str(), a));
    serde_json::to_string(&Servers {
        mcp_servers: BTreeMap::from([(
            SERVER,
            Served {
                command,
                args,
                always_load: true,
            },
        )]),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Served<'s> {
    command: &'s str,
    args: &'s [String],
    /// claude waits for this server, and gives the model its tools, before the first turn.
    always_load: bool,
}

/// A line of `--output-format stream-json`.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line<A> {
    System {
        /// The model's tools, on the session's first line.
        #[serde(default)]
        tools: Vec<String>,
    },
    User {
        message: Message,
    },
    Result(Box<HeadlessEnd<A>>),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Message {
    content: Content,
}

/// A message's content: blocks, or a plain text no look-up wrote.
#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Blocks(Vec<Printed>),
    Other(IgnoredAny),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Printed {
    ToolResult {
        #[serde(default)]
        is_error: bool,
        content: Parts,
    },
    #[serde(other)]
    Other,
}

/// A tool's answer: parts, or one text.
#[derive(Deserialize)]
#[serde(untagged)]
enum Parts {
    Many(Vec<Part>),
    One(String),
}

#[derive(Deserialize)]
struct Part {
    #[serde(default)]
    text: String,
}

/// What a session with look-ups printed.
pub(crate) struct Heard<A> {
    /// What the look-ups answered, by number; one that was refused is not there.
    pub(crate) answered: BTreeMap<u32, String>,
    /// Whether the look-ups reached the model.
    pub(crate) served: bool,
    /// Its last line; none where it printed none.
    pub(crate) ending: Option<HeadlessEnd<A>>,
}

/// The answer of a session that ended.
pub(crate) trait Given<A> {
    /// The answer in its schema, and what the session cost; else why there is none.
    fn given(self) -> Result<(A, Tokens), ReadError>;
}

impl<A> Given<A> for HeadlessEnd<A> {
    fn given(self) -> Result<(A, Tokens), ReadError> {
        let (spent, fault) = (self.spent(), self.fault());
        match self.structured_output {
            Some(answer) => Ok((answer, spent)),
            None => Err(ReadError::Unanswered {
                fault,
                said: self
                    .result
                    .unwrap_or_else(|| "claude ended without one".to_owned()),
                spent,
            }),
        }
    }
}

/// What a session that looks nothing up answered.
pub(crate) trait Answered {
    /// The answer in its schema, else the session's exit code. Its price is logged beside `work`, what it was asked to
    /// do.
    fn answer<A: DeserializeOwned>(&self, work: &str) -> Result<A, Option<i32>>;
}

impl Answered for Done {
    fn answer<A: DeserializeOwned>(&self, work: &str) -> Result<A, Option<i32>> {
        let ending: HeadlessEnd<A> =
            serde_json::from_slice(&self.stdout).map_err(|_| self.code)?;
        tracing::info!(
            work,
            usd = ending.spent().usd,
            "co_reader::session: a session answered"
        );
        ending.structured_output.ok_or(self.code)
    }
}

impl<A: DeserializeOwned> Heard<A> {
    /// What `stdout`, a stream of JSON lines, says.
    pub(crate) fn of(stdout: &[u8]) -> Result<Heard<A>, serde_json::Error> {
        let mut heard = Heard {
            answered: BTreeMap::new(),
            served: false,
            ending: None,
        };
        for line in stdout
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
        {
            match serde_json::from_slice::<Line<A>>(line)? {
                Line::User {
                    message:
                        Message {
                            content: Content::Blocks(blocks),
                        },
                } => heard
                    .answered
                    .extend(blocks.iter().filter_map(Printed::answered)),
                Line::System { tools } => {
                    heard.served |= tools.iter().any(|tool| tool.starts_with(TOOLS))
                }
                Line::Result(last) => heard.ending = Some(*last),
                Line::User { .. } | Line::Other => {}
            }
        }
        Ok(heard)
    }
}

impl Printed {
    /// A look-up's number, with which its answer starts, and the answer, when it was answered.
    fn answered(&self) -> Option<(u32, String)> {
        let Printed::ToolResult {
            is_error: false,
            content,
        } = self
        else {
            return None;
        };
        let text = match content {
            Parts::Many(parts) => &parts.first()?.text,
            Parts::One(text) => text,
        };
        let (number, answer) = text.strip_prefix('#')?.split_once('\n')?;
        Some((number.parse().ok()?, answer.to_owned()))
    }
}

impl Reader<'_> {
    /// What the reader says of `asked`.
    pub fn read<N: Serialize>(&self, asked: &Asked<'_, N>) -> Result<Judged, ReadError> {
        let question = input(asked).map_err(|source| ReadError::Json {
            what: "question",
            source,
        })?;
        let command = Command::new(self.argv()?, DEADLINE)
            .env(self.session())
            .cwd(&self.folder)
            .input(question);
        let done = self.runner.run(&command)?;
        let Heard {
            answered,
            served,
            ending,
        } = Heard::<Answer>::of(&done.stdout).map_err(|source| ReadError::Json {
            what: "stream",
            source,
        })?;
        let Some(ending) = ending else {
            done.checked()?;
            return Err(ReadError::Silent);
        };
        let (answer, spent) = ending.given()?;
        if !served {
            return Err(ReadError::Unserved { spent });
        }
        let session = Session {
            text: asked.text,
            replaces: !asked.replaces.is_empty(),
            event: asked.event_is,
            answered: &answered,
        };
        match answer.verdict(session) {
            Ok(verdict) => Ok(Judged {
                verdict,
                answer,
                looked: answered.len(),
                spent,
            }),
            Err(source) => Err(ReadError::Unproved { source, spent }),
        }
    }

    fn argv(&self) -> Result<Vec<String>, ReadError> {
        let servers = served(&self.server).map_err(|source| ReadError::Json {
            what: "tool server",
            source,
        })?;
        let dollars = self.config.dollars.to_string();
        let prompt = PROMPT.replace("{owner}", &OWNER);
        let bounds = Bounds {
            schema: SCHEMA,
            dollars: Some(&dollars),
            looks: Some(&servers),
            blocks: false,
        };
        let session = Headless {
            program: &self.program,
            model: &self.config.model,
            prompt: prompt.as_str().into(),
            tools: "",
        };
        Ok(session.argv(&[&["--effort", "medium"], &bounds.flags()[..]].concat()))
    }

    fn session(&self) -> Env {
        self.env.bare().signed_in()
    }
}

/// As much of a writer's `text` as a session is given.
pub(crate) fn cut(text: &str) -> String {
    text.chars().take(GIVEN).collect()
}

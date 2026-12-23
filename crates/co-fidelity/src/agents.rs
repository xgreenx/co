//! The agents Claude Code ran, from their transcripts: what each was asked, which personality cards it read and which
//! issues it filed.
//!
//! A main session is `<project>/<session>.jsonl`; a subagent is `<project>/<session>/subagents/agent-<id>.jsonl` beside
//! its `.meta.json`, which names its agent type and description.
//!
//! A window is read from the context an agent had at its start: the transcript from its last compaction before the
//! window, or from its first line. Its brief and start come from its first lines either way.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use co_core::{Command, CommandRunner, Env, Lenient, PyLines, PythonText};
use co_roles::roles::Catalog;
use co_session::transcript::Transcript;
use indexmap::{IndexMap, IndexSet};
use jiff::Timestamp;
use memchr::memmem;
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// A card a member or subagent reads: `personality/<pin>.agents/<role>.md`, the composed prompt at a commit of the
/// company; in older tasks, `personality/<personality sha>/agents/<role>.md`.
static CARD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"personality/(?:([0-9a-f]{40})[./])?agents/([a-z-]+)\.md").expect("a valid pattern"));
/// A task id.
static TASK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bT-\d{4}\b").expect("a valid pattern"));
/// The brief file a manager or team lead writes for one role: `brief-<task or PR>-<role>.md`.
static BRIEF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"brief-[\w.]*?-([a-z]+(?:-[a-z]+)*)\.md").expect("a valid pattern"));
/// The pin a session's assignment gave it: `co roles sync --pin <commit> --task <name>`, or Python's `bin/roles sync`.
static SYNC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\broles sync\b.*--pin[ =]([0-9a-f]{40})").expect("a valid pattern"));
/// An issue GitHub answered with.
static ISSUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"https://github\.com/[\w.-]+/[\w.-]+/issues/\d+").expect("a valid pattern"));
/// A PR a brief links.
static PULL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"https://github\.com/[\w.-]+/[\w.-]+/pull/\d+").expect("a valid pattern"));
/// What ends one step of a shell command; a card read is judged on the step that names the card.
static STEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&&|\|\||;|\n").expect("a valid pattern"));
/// A step that reads a card whole: `cat`, not piped on.
static WHOLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*cat\s+[^|]*$").expect("a valid pattern"));
/// A step that reads part of a card, unless its line range covers the whole card: `sed`, `head` or `tail`.
static PART: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:cat\s[^|]*\|\s*)?(?:sed|head|tail)\b").expect("a valid pattern"));
/// `sed -n 1,348p`'s line range.
static SED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\bsed\s+-n\s+['"]?(\d+),(\d+)p"#).expect("a valid pattern"));
/// `head -n 400`'s line count.
static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bhead\s+(?:-n\s*)?-?(\d+)\b").expect("a valid pattern"));
/// How long a `git show` of a card may take.
const GIT_DEADLINE: Duration = Duration::from_secs(30);

/// The number of lines in a role's card at a pin, or at the unpinned export; none when it cannot be read.
pub trait CardLines {
    /// The line count of `role`'s card at `pin`.
    fn lines(&self, role: &str, pin: Option<&str>) -> Option<usize>;
}

/// A role's card at a pin, or at the unpinned export.
type CardAt = (String, Option<String>);

/// The cards of the main checkout: at a commit of it, its `.claude/agents/<role>.md`; at a personality commit, which
/// older tasks pin, its `agents/<role>.md` in the machine's personality cache; with no pin, the export. Each count is
/// read once.
pub struct Cards<'r> {
    main: Option<PathBuf>,
    runner: &'r dyn CommandRunner,
    env: Env,
    known: RefCell<HashMap<CardAt, Option<usize>>>,
}

impl<'r> Cards<'r> {
    /// The cards of the main checkout `main`, read with `runner`'s git under `env`; none counted without one.
    pub fn of(main: Option<PathBuf>, runner: &'r dyn CommandRunner, env: Env) -> Cards<'r> {
        Cards {
            main,
            runner,
            env,
            known: RefCell::new(HashMap::new()),
        }
    }

    fn read(&self, role: &str, pin: Option<&str>) -> Option<usize> {
        let main = self.main.as_deref()?;
        let Some(pin) = pin else {
            let path = main.join("personality").join("agents").join(format!("{role}.md"));
            return fs::read_to_string(path).ok().map(|text| text.py_lines().len());
        };
        [
            (main.join(".git"), format!(".claude/agents/{role}.md")),
            (main.join(".git").join("personality.git"), format!("agents/{role}.md")),
        ]
        .into_iter()
        .find_map(|(git_dir, path)| {
            let argv = [
                "git".to_owned(),
                format!("--git-dir={}", git_dir.display()),
                "show".to_owned(),
                format!("{pin}:{path}"),
            ];
            let shown = self
                .runner
                .run(&Command::new(argv, GIT_DEADLINE).env(self.env.clone()))
                .ok()?
                .checked()
                .ok()?;
            Some(String::from_utf8_lossy(&shown.stdout).py_lines().len())
        })
    }
}

impl CardLines for Cards<'_> {
    fn lines(&self, role: &str, pin: Option<&str>) -> Option<usize> {
        let key = (role.to_owned(), pin.map(str::to_owned));
        if let Some(known) = self.known.borrow().get(&key) {
            return *known;
        }
        let lines = self.read(role, pin);
        self.known.borrow_mut().insert(key, lines);
        lines
    }
}

/// A tool call's arguments, the fields a card read names.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Input {
    /// A Read's file.
    pub file_path: Lenient<String>,
    /// A Read's first line.
    pub offset: Lenient<i64>,
    /// A Read's line count.
    pub limit: Lenient<i64>,
    /// A Bash call's command.
    pub command: Lenient<String>,
}

/// One read of a role's card, at a pin or at the unpinned export, whole or in part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardRead {
    /// The role whose card it read.
    pub role: String,
    /// The pin it read the card at; none for the unpinned export.
    pub pin: Option<String>,
    /// Whether it read every line.
    pub whole: bool,
}

impl CardRead {
    /// The card read a Read or Bash call makes, if any; a path in a grep or a diff
    /// reads no card. A read of a line range
    /// is whole when the range starts at the first line and reaches the card's last, which `cards` counts.
    pub fn of_tool(name: &str, input: &Input, cards: &dyn CardLines) -> Option<CardRead> {
        // A bound past i64 reads as the largest.
        let number = |digits: &str| digits.parse().unwrap_or(i64::MAX);
        let (found, first, last) = match name {
            "Read" => {
                let found = CARD.captures(input.file_path.get()?)?;
                let first = input.offset.get().copied().filter(|offset| *offset != 0).unwrap_or(1);
                (found, first, input.limit.get().copied())
            }
            "Bash" => {
                let command = input.command.get().map_or("", String::as_str);
                let step = STEP.split(command).find(|step| CARD.is_match(step))?;
                let found = CARD.captures(step)?;
                if WHOLE.is_match(step) {
                    (found, 1, None)
                } else if !PART.is_match(step) {
                    return None;
                } else if let Some(range) = SED.captures(step) {
                    (found, number(&range[1]), Some(number(&range[2])))
                } else if let Some(count) = HEAD.captures(step) {
                    (found, 1, Some(number(&count[1])))
                } else {
                    return Some(CardRead::new(&found, false));
                }
            }
            _ => return None,
        };
        let pin = found.get(1).map(|pin| pin.as_str());
        let whole = first <= 1
            && last.is_none_or(|last| {
                cards
                    .lines(&found[2], pin)
                    .is_some_and(|lines| i64::try_from(lines).is_ok_and(|lines| last >= lines))
            });
        Some(CardRead::new(&found, whole))
    }

    fn new(found: &Captures<'_>, whole: bool) -> CardRead {
        CardRead {
            role: found[2].to_owned(),
            pin: found.get(1).map(|pin| pin.as_str().to_owned()),
            whole,
        }
    }
}

/// Each role key with the sentence a brief names it by ("you are the security auditor"), none for a role on a company
/// brief: "you are an assistant" is plain English, so such a role is named only by its agent type or brief file.
#[derive(Clone, Debug, Default)]
pub struct Roles(IndexMap<String, Option<Regex>>);

impl Roles {
    /// The catalog's roles, in its order.
    pub fn of(catalog: &Catalog) -> Roles {
        Roles::titled(
            catalog
                .roles
                .iter()
                .map(|(key, role)| (key.as_str(), role.brief.is_empty().then_some(role.title.as_str()))),
        )
    }

    /// Each role key with its title, none for a role on a company brief, in the order given.
    pub fn titled<'a>(titles: impl IntoIterator<Item = (&'a str, Option<&'a str>)>) -> Roles {
        Roles(
            titles
                .into_iter()
                .map(|(key, title)| {
                    let called = title.map(|title| {
                        let called = format!(
                            r"\byou are (?:the |a |an )?(?:{}|{})\b(?:[^']|$)",
                            regex::escape(key),
                            regex::escape(&title.to_lowercase())
                        );
                        Regex::new(&called).expect("escaped words make a valid pattern")
                    });
                    (key.to_owned(), called)
                })
                .collect(),
        )
    }

    /// Whether `key` is a role.
    fn holds(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// The first role `brief` (lowercase) names by its sentence.
    fn called(&self, brief: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(_, called)| called.as_ref().is_some_and(|called| called.is_match(brief)))
            .map(|(key, _)| key.clone())
    }
}

/// How an agent in a role got its card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Load {
    /// Its agent type is the role, so the card is its system prompt.
    System,
    /// It read its card whole at the pin of its assignment.
    Pinned,
    /// It read its card whole, at another pin or with no task to compare.
    Whole,
    /// It read only part of its card.
    Part,
    /// It read none of its card.
    #[serde(rename = "none")]
    Unread,
}

/// The texts a line fidelity reads past the brief holds: a tool call, its result, or the agent's words.
const SPOKEN: [&[u8]; 3] = [br#""tool_use""#, br#""tool_result""#, br#""assistant""#];

/// One line of a transcript, its fields borrowed from it and each read on its own: Claude Code owns the format, so a
/// field of another shape reads as missing.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    #[serde(default, rename = "type", borrow)]
    kind: Option<&'a RawValue>,
    #[serde(default, borrow)]
    session_id: Option<&'a RawValue>,
    #[serde(default, borrow)]
    timestamp: Option<&'a RawValue>,
    #[serde(default, borrow)]
    message: Option<&'a RawValue>,
}

impl<'a> Line<'a> {
    /// Whether its type is `kind`.
    fn is(&self, kind: &str) -> bool {
        self.kind.text().is_some_and(|text| text == kind)
    }

    /// When it was written; none when it is not dated.
    fn at(&self) -> Option<Timestamp> {
        self.timestamp.text()?.parse().ok()
    }

    /// Its message's content.
    fn content(&self) -> Option<Content<'a>> {
        let message: Message<'a> = serde_json::from_str(self.message?.get()).ok()?;
        Content::of(message.content?)
    }
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(default, borrow)]
    content: Option<&'a RawValue>,
}

/// A message's or a tool result's content: plain text, or blocks, each an object.
enum Content<'a> {
    Text(Cow<'a, str>),
    Blocks(Vec<Block<'a>>),
}

impl<'a> Content<'a> {
    /// `raw` as content; none when it is neither a text nor a list.
    fn of(raw: &'a RawValue) -> Option<Content<'a>> {
        if let Some(text) = Some(raw).text() {
            return Some(Content::Text(text));
        }
        let blocks: Vec<&'a RawValue> = serde_json::from_str(raw.get()).ok()?;
        let blocks = blocks
            .into_iter()
            .filter_map(|block| serde_json::from_str(block.get()).ok());
        Some(Content::Blocks(blocks.collect()))
    }

    /// Its text: plain text as it is, else each block's text, one a line, a block with none as an empty line.
    fn text(&self) -> Cow<'a, str> {
        match self {
            Content::Text(text) => text.clone(),
            Content::Blocks(blocks) => blocks
                .iter()
                .map(|block| block.text.text().unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\n")
                .into(),
        }
    }

    fn blocks(&self) -> &[Block<'a>] {
        match self {
            Content::Text(_) => &[],
            Content::Blocks(blocks) => blocks,
        }
    }
}

#[derive(Deserialize)]
struct Block<'a> {
    #[serde(default, rename = "type", borrow)]
    kind: Option<&'a RawValue>,
    #[serde(default, borrow)]
    text: Option<&'a RawValue>,
    #[serde(default, borrow)]
    id: Option<&'a RawValue>,
    #[serde(default, borrow)]
    name: Option<&'a RawValue>,
    #[serde(default, borrow)]
    input: Option<&'a RawValue>,
    #[serde(default, borrow)]
    tool_use_id: Option<&'a RawValue>,
    #[serde(default, borrow)]
    content: Option<&'a RawValue>,
}

/// A field of a transcript line as it is written; none where the line leaves it out.
trait Field<'a> {
    /// The field as a JSON text, borrowed from its line unless it holds an escape; none for a value of another kind.
    fn text(self) -> Option<Cow<'a, str>>;
}

impl<'a> Field<'a> for Option<&'a RawValue> {
    fn text(self) -> Option<Cow<'a, str>> {
        #[derive(Deserialize)]
        struct Text<'a>(#[serde(borrow)] Cow<'a, str>);
        serde_json::from_str(self?.get()).ok().map(|Text(text)| text)
    }
}

/// What a read of a window's context gathers beside the agent: the calls filing an issue since its start, whose results
/// name the issue, and the cards to count lines of.
struct Window<'c> {
    since: Timestamp,
    filing: BTreeSet<String>,
    cards: &'c dyn CardLines,
}

/// A subagent's `.meta.json`.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Meta {
    agent_type: Lenient<String>,
    description: Lenient<String>,
}

/// A main session, or a subagent with what its `.meta.json` names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A session a member or a person runs.
    Main,
    /// A subagent a session started.
    Subagent {
        /// Its agent type; none where its meta file does not name one.
        agent_type: Option<String>,
        /// Its description; none where its meta file does not name one.
        description: Option<String>,
    },
}

/// A main session or subagent, as its transcript records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    /// Its transcript.
    pub path: PathBuf,
    /// Its Claude session; none until a line names it.
    pub session: Option<String>,
    /// A main session or a subagent.
    pub kind: Kind,
    /// Its first user message with text.
    pub brief: Option<String>,
    /// When its transcript starts, as its first dated line writes it: a case's id hashes this text. None until a line
    /// is dated.
    pub started: Option<String>,
    /// Each card read, in order.
    pub reads: Vec<CardRead>,
    /// The issues it filed, each once.
    pub issues: IndexSet<String>,
    /// The pins it synced to, each once.
    pub synced: IndexSet<String>,
    /// Its last assistant text: a subagent's final report.
    pub last: Option<String>,
}

impl Agent {
    /// Every main-session and subagent transcript under `root` written to since `since`, each read over the window
    /// from `since`; one that does not read is left out with a warning.
    pub fn all(root: &Path, since: Timestamp, cards: &dyn CardLines) -> Vec<Agent> {
        transcripts(root, SystemTime::from(since))
            .into_iter()
            .filter_map(|path| match Agent::read(&path, since, cards) {
                Ok(agent) => Some(agent),
                Err(error) => {
                    tracing::warn!(path = %path.display(), %error, "fidelity: a transcript did not read");
                    None
                }
            })
            .collect()
    }

    /// Reads one transcript over the window from `since`: its first user message is the brief; card reads and synced
    /// pins come from the tool calls of the context it had at `since` and after, filed issues from those made since
    /// `since`, an issue only once GitHub answered with its URL.
    pub fn read(path: &Path, since: Timestamp, cards: &dyn CardLines) -> io::Result<Agent> {
        let kind = if path.components().any(|part| part.as_os_str() == "subagents") {
            let meta: Meta = fs::read(path.with_extension("meta.json"))
                .ok()
                .and_then(|data| serde_json::from_slice(&data).ok())
                .unwrap_or_default();
            Kind::Subagent {
                agent_type: meta.agent_type.into_option(),
                description: meta.description.into_option(),
            }
        } else {
            Kind::Main
        };
        let mut agent = Agent {
            path: path.to_path_buf(),
            session: None,
            kind,
            brief: None,
            started: None,
            reads: Vec::new(),
            issues: IndexSet::new(),
            synced: IndexSet::new(),
            last: None,
        };
        let context = Transcript::at(path.to_path_buf()).context(since)?;
        let mut window = Window {
            since,
            filing: BTreeSet::new(),
            cards,
        };
        let mut lines = BufReader::new(File::open(path)?);
        let mut buffer = Vec::new();
        let mut start = 0;
        loop {
            if start < context && agent.brief.is_some() {
                start = lines.seek(SeekFrom::Start(context))?;
            }
            buffer.clear();
            let read = lines.read_until(b'\n', &mut buffer)?;
            if read == 0 {
                break;
            }
            let head = start < context;
            start += read as u64;
            let quiet = SPOKEN.iter().all(|word| memmem::find(&buffer, word).is_none());
            if quiet && agent.brief.is_some() {
                continue;
            }
            let text = String::from_utf8_lossy(&buffer);
            let Ok(line) = serde_json::from_str::<Line<'_>>(&text) else {
                continue;
            };
            agent.take(&line, (!head).then_some(&mut window));
        }
        Ok(agent)
    }

    /// Takes one transcript line into what it knows: its session, start and brief from any line, the rest only from a
    /// line of the window's context.
    fn take(&mut self, line: &Line<'_>, window: Option<&mut Window<'_>>) {
        if self.session.is_none() {
            self.session = line.session_id.text().filter(|id| !id.is_empty()).map(Cow::into_owned);
        }
        if self.started.is_none() {
            self.started = line.timestamp.text().filter(|at| !at.is_empty()).map(Cow::into_owned);
        }
        let Some(content) = line.content() else {
            return;
        };
        if self.brief.is_none() && line.is("user") {
            self.brief = Some(content.text().into_owned()).filter(|brief| !brief.is_empty());
        }
        let Some(window) = window else {
            return;
        };
        if line.is("assistant") {
            let said = content.text();
            let said = said.trim_python();
            if !said.is_empty() {
                self.last = Some(said.to_owned());
            }
        }
        for block in content.blocks() {
            match block.kind.text().as_deref() {
                Some("tool_use") => self.call(line, block, window),
                Some("tool_result")
                    if block
                        .tool_use_id
                        .text()
                        .is_some_and(|id| window.filing.contains(id.as_ref())) =>
                {
                    let said = block.content.and_then(Content::of).map(|content| content.text());
                    for issue in ISSUE.find_iter(said.as_deref().unwrap_or_default()) {
                        self.issues.insert(issue.as_str().to_owned());
                    }
                }
                _ => {}
            }
        }
    }

    /// Takes one tool call of the window's context: the card it reads, the pins it syncs to, and the issue it files
    /// when `line` is dated since the window's start.
    fn call(&mut self, line: &Line<'_>, block: &Block<'_>, window: &mut Window<'_>) {
        let name = block.name.text().unwrap_or_default();
        if !matches!(name.as_ref(), "Read" | "Bash") {
            return;
        }
        let Some(input) = block
            .input
            .and_then(|input| serde_json::from_str::<Input>(input.get()).ok())
        else {
            return;
        };
        if let Some(read) = CardRead::of_tool(&name, &input, window.cards) {
            self.reads.push(read);
        }
        let command = match (name.as_ref(), input.command.get()) {
            ("Bash", Some(command)) => command.as_str(),
            _ => "",
        };
        if command.contains("gh issue create") && line.at().is_some_and(|at| at >= window.since) {
            window
                .filing
                .insert(block.id.text().map(Cow::into_owned).unwrap_or_default());
        }
        for pin in SYNC.captures_iter(command) {
            self.synced.insert(pin[1].to_owned());
        }
    }

    /// The tasks its brief or description names, in order.
    pub fn tasks(&self) -> Vec<String> {
        self.named(&TASK)
    }

    /// The PRs its brief or description links, in order.
    pub fn prs(&self) -> Vec<String> {
        self.named(&PULL)
    }

    fn named(&self, pattern: &Regex) -> Vec<String> {
        let description = match &self.kind {
            Kind::Subagent { description, .. } => description.as_deref(),
            Kind::Main => None,
        };
        let text = [description, self.brief.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
        let found: IndexSet<&str> = pattern.find_iter(&text).map(|name| name.as_str()).collect();
        found.into_iter().map(str::to_owned).collect()
    }

    /// Its role: the member's role for a main session, else its agent type when that is a role, else the card or role
    /// brief file its brief names, else the role its brief calls it ("you are the security auditor", not "the
    /// manager's subagent").
    pub fn role(&self, roles: &Roles, member: Option<&str>) -> Option<String> {
        if let Some(member) = member {
            return Some(member.to_owned());
        }
        if let Some(agent_type) = self.agent_type().filter(|agent_type| roles.holds(agent_type)) {
            return Some(agent_type.to_owned());
        }
        let brief = self.brief.as_deref()?;
        for (pattern, group) in [(&*CARD, 2), (&*BRIEF, 1)] {
            if let Some(named) = pattern.captures(brief).and_then(|found| found.get(group))
                && roles.holds(named.as_str())
            {
                return Some(named.as_str().to_owned());
            }
        }
        roles.called(&brief.to_lowercase())
    }

    /// Whether it is a subagent.
    pub fn subagent(&self) -> bool {
        matches!(self.kind, Kind::Subagent { .. })
    }

    /// A subagent's agent type.
    fn agent_type(&self) -> Option<&str> {
        match &self.kind {
            Kind::Subagent { agent_type, .. } => agent_type.as_deref(),
            Kind::Main => None,
        }
    }

    /// How it got the card of `role`, judged against the pins it synced to (`co roles sync --pin`), else `pins`, those
    /// of the tasks it names.
    pub fn load(&self, role: &str, pins: &BTreeSet<String>) -> Load {
        if self.agent_type() == Some(role) {
            return Load::System;
        }
        let synced: BTreeSet<String> = self.synced.iter().cloned().collect();
        let pins = if synced.is_empty() { pins } else { &synced };
        let mine: Vec<&CardRead> = self.reads.iter().filter(|read| read.role == role).collect();
        if mine
            .iter()
            .any(|read| read.whole && read.pin.as_ref().is_some_and(|pin| pins.contains(pin)))
        {
            Load::Pinned
        } else if mine.iter().any(|read| read.whole) {
            Load::Whole
        } else if mine.is_empty() {
            Load::Unread
        } else {
            Load::Part
        }
    }
}

/// Every main-session transcript (`<project>/<session>.jsonl`), then every subagent transcript
/// (`<project>/<session>/subagents/<agent>.jsonl`), under `root`, written to since `since`, each group in path order.
fn transcripts(root: &Path, since: SystemTime) -> Vec<PathBuf> {
    let sessions: Vec<PathBuf> = entries(root).iter().flat_map(|project| entries(project)).collect();
    let subagents = sessions.iter().flat_map(|session| entries(&session.join("subagents")));
    sessions
        .iter()
        .cloned()
        .chain(subagents)
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .filter(|path| {
            fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.modified().is_ok_and(|at| at >= since))
        })
        .collect()
}

/// A folder's entries whose names do not start with a dot, in path order; none for a folder that does not read.
fn entries(folder: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = read
        .filter_map(|entry| entry.ok())
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

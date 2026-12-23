//! `hook triggers`: plain trigger rules. `build/triggers.toml` lists each rule: what
//! fires it in a Claude Code conversation (a tool call that touches Rust, a pattern in a call, in a tool's output, in a
//! company message or in a person's prompt), for which roles and tools, and the facts it delivers there, word for word
//! as the memory store holds them.
//! `co hook triggers --transcript <file>` reads a conversation's transcript and prints, one JSON line each, where each
//! rule first fires and where its facts reach the conversation.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::iter;
use std::mem;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::LazyLock;
use std::time::Duration;

use clap::Args;
use co_command::shim::{Limit, LimitError};
use co_core::{Build, ConfigError, Refusal, pattern};
use jiff::Timestamp;
use regex::Regex;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use toml::de::Error as TomlError;

use crate::Context;
use crate::cmd::hook::heard::commands;
use crate::cmd::hook::rules::{ToolCall, ToolInput, ToolResponse};
use crate::cmd::hook::shell::{Ran, Then};

/// The trigger table's name in the build folder.
const TABLE: &str = "triggers.toml";
/// How a tool result opens in a transcript when its output went to a file.
const PERSISTED: &str = "<persisted-output>";
/// How the text of a failed command opens: its exit code, on a line before all it printed.
pub(crate) const EXITED: &str = "Exit code ";
/// What a program does that fills the disk: its name and the subcommands that build.
const BUILDS: [(&str, &[&str]); 2] = [
    (
        "cargo",
        &[
            "build", "b", "test", "t", "clippy", "check", "c", "run", "r", "bench", "nextest",
        ],
    ),
    ("forge", &["build", "test", "coverage"]),
];
/// What keeps the exit code of a pipe's first command: the shell's option, and the variable that holds each one.
const KEPT: [&str; 2] = ["pipefail", "pipestatus"];
/// The programs that fail when they find nothing, so at a pipe's end they are the check.
const FINDERS: [&str; 3] = ["grep", "egrep", "rg"];
/// An unbraced variable before a colon that zsh reads as a modifier: the modifier's letter, then the text it stood in.
static MODIFIED: LazyLock<Regex> = pattern!(r"\$[A-Za-z_]\w*:([aAcehlpPqQrstuwWx])([\w/.&-]{3,})");
/// A line that says a command failed.
static FAILED: LazyLock<Regex> = pattern!(r"fatal: |error: |bad substitution|unrecognized modifier|(?i:no such file)");
/// Code in a reply: a fenced block or a span.
static CODE: LazyLock<Regex> = pattern!(r"(?s)```.*?```|`[^`\n]*`");
/// A pull request's or issue's number in a link.
static LINKED: LazyLock<Regex> = pattern!(r"/(?:pull|issues)/(\d+)");
/// A link, with its text when it is Markdown's.
static LINK: LazyLock<Regex> = pattern!(r"\[[^\]]*\]\([^)]*\)|https?://\S+");
/// A pull request or issue named by its number alone: `#123`, or `PR 45`.
static NUMBER: LazyLock<Regex> =
    pattern!(r"(?:^|[^\w/&\[#-])(#(\d{3,5}))\b|\b((?:PRs?|[Pp]ull requests?|[Ii]ssues?) #?(\d{2,5}))\b");

/// Where a company message starts in a text that carries some: its header line.
static HEADER: LazyLock<Regex> = pattern!(r"(?m)^M-\d+ from [\w-]+ to ");

/// `co hook triggers`.
#[derive(Debug, Args)]
pub struct TriggersHook {
    /// The conversation's transcript: a Claude Code session's `.jsonl` file.
    #[arg(long)]
    transcript: PathBuf,
    /// The first line read, counted from 0.
    #[arg(long, default_value_t = 0)]
    from: usize,
    /// The first line no longer read, counted from 0; the file's end when absent.
    #[arg(long)]
    to: Option<usize>,
    /// The role of the member whose conversation it is, such as `developer`: rules for other roles fire nothing. Every
    /// rule can fire when absent.
    #[arg(long)]
    role: Option<String>,
}

impl TriggersHook {
    /// Prints each rule's first fire in the transcript's lines, in the order the facts reach the conversation.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let table = Table::of(ctx.company.build())?;
        let table = match &self.role {
            Some(role) => table.for_role(Some(role)),
            None => table,
        };
        let named = |e: io::Error| Refusal::new(format!("{}: {e}", self.transcript.display()));
        let file = File::open(&self.transcript).map_err(named)?;
        let lines = self.from..self.to.unwrap_or(usize::MAX);
        for fire in table.fires(BufReader::new(file), lines).map_err(named)? {
            let line = serde_json::to_string(&fire).map_err(|e| Refusal::new(format!("the output: {e}")))?;
            writeln!(ctx.out, "{line}").map_err(|e| Refusal::new(format!("the output did not print: {e}")))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// A trigger table that cannot be read or does not parse, a pattern that is no regular expression included.
#[derive(Debug, Error)]
pub enum TableError {
    /// The build folder holds no readable `triggers.toml`.
    #[error(transparent)]
    Read(#[from] ConfigError),
    /// The table is no list of rules.
    #[error("{TABLE}: {0}")]
    Toml(#[from] TomlError),
    /// A rule says a file, and one of its triggers speaks at no call and no company message.
    #[error("{TABLE}: the rule {0} says a file, which only a call or a company message can bring")]
    Unheard(String),
}

impl From<TableError> for Refusal {
    fn from(error: TableError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// `build/triggers.toml`: the plain trigger rules.
#[derive(Debug, Deserialize)]
pub struct Table {
    /// The commands whose failures count for nothing: a member runs them until they work, or their exit code is an
    /// answer.
    #[serde(default)]
    tried: Vec<Checked>,
    /// Each rule, in the table's order.
    rule: Vec<Rule>,
}

impl Table {
    /// The table of the build folder.
    pub fn of(build: &Build) -> Result<Table, TableError> {
        build.text(TABLE)?.parse()
    }

    /// Each rule's first fire in `lines` of the transcript, in the order their facts reach the conversation. A line
    /// that is no transcript entry, such as the last one while Claude Code writes it, fires nothing. Of the rules that
    /// say a line, the first in the table speaks at an entry; the next waits for its next event.
    pub fn fires(&self, transcript: impl BufRead, lines: Range<usize>) -> io::Result<Vec<Fire>> {
        let mut fired: Vec<Fire> = Vec::new();
        let mut transcript = Transcript::new(transcript, lines);
        while fired.len() < self.rule.len()
            && let Some(events) = transcript.next_entry()?
        {
            let mut spoken = false;
            let firing: Vec<Fire> = self
                .rule
                .iter()
                .filter(|rule| !fired.iter().any(|fire| fire.rule == rule.name.0))
                .filter_map(|rule| Some((rule, events.iter().find(|event| rule.fires_on(event))?)))
                .filter(|(rule, _)| rule.say.is_none() || !mem::replace(&mut spoken, true))
                .map(|(rule, event)| rule.fire(event))
                .collect();
            fired.extend(firing);
        }
        Ok(fired)
    }
}

impl Table {
    /// Its rules, in the table's order.
    pub fn rules(&self) -> &[Rule] {
        &self.rule
    }

    /// The table with `rules` after its own.
    pub fn with(mut self, rules: impl IntoIterator<Item = Rule>) -> Table {
        self.rule.extend(rules);
        self
    }

    /// The rules a member of `role` reads: those for every role and those that name it. An unknown role reads the
    /// first alone.
    pub fn for_role(mut self, role: Option<&str>) -> Table {
        self.rule.retain(|rule| {
            rule.roles.is_empty() || role.is_some_and(|role| rule.roles.iter().any(|named| named == role))
        });
        self
    }

    /// What each live rule that `call` or a company message in its output fires says; free disk space is that of `disk`.
    pub fn said_on<'t>(&'t self, call: &ToolCall, disk: &Path) -> impl Iterator<Item = Said<'t>> {
        let call = Call {
            tool: call.clone(),
            query: None,
            disk: Some(disk.to_owned()),
        };
        self.said_at(call.events(0, 0))
    }

    /// What each live rule that a company message in `text` fires says.
    pub fn said_of<'t>(&'t self, text: &str) -> impl Iterator<Item = Said<'t>> {
        self.said_at(Event::messages(text, 0))
    }

    /// What each live rule that one of `events` fires says.
    fn said_at(&self, events: Vec<Event>) -> impl Iterator<Item = Said<'_>> {
        self.live()
            .filter(move |(rule, _)| events.iter().any(|event| rule.fires_on(event)))
            .map(|(rule, line)| rule.said(line))
    }

    /// What each live rule that says a file says.
    pub fn said_files(&self) -> impl Iterator<Item = Said<'_>> {
        self.live()
            .map(|(rule, line)| rule.said(line))
            .filter(|said| said.file.is_some())
    }

    /// The program and subcommand whose exit code `call` ended with; none when a pipe or the background hides it, no
    /// exit code was given, or the table names it in `tried`.
    pub fn command_of(&self, call: &ToolCall) -> Option<String> {
        let input = &call.tool_input;
        if input.run_in_background || call.error.as_ref().is_some_and(|error| !error.starts_with(EXITED)) {
            return None;
        }
        let ran = Ran::all(input.command.as_deref()?);
        let (last, before) = ran.split_last()?;
        if before.last().is_some_and(|ran| ran.then == Then::Pipe) || self.tried.iter().any(|one| one.is(last)) {
            return None;
        }
        let plain = |word: &str| {
            word.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        let named = |verb: &str| verb.starts_with(|c: char| c.is_ascii_lowercase()) && plain(verb);
        let verb = last.verb().filter(|verb| named(verb) && plain(&last.program))?;
        Some(format!("{} {verb}", last.program))
    }

    /// The step a battery with `percent` left is at, the lowest one of a live rule not under it, with that rule's line.
    /// A battery that gives no percent is at the highest step.
    pub fn at_battery(&self, percent: Option<u8>) -> Option<(u8, &str)> {
        let steps = self
            .live()
            .flat_map(|(rule, line)| rule.steps().map(move |step| (step, line)));
        match percent {
            Some(percent) => steps.filter(|(step, _)| *step >= percent).min_by_key(|(step, _)| *step),
            None => steps.max_by_key(|(step, _)| *step),
        }
    }

    /// The line of the first live rule for power that is back.
    pub fn power_back(&self) -> Option<&str> {
        self.live()
            .find(|(rule, _)| rule.when.iter().any(|when| matches!(when, Trigger::PowerBack)))
            .map(|(_, line)| line)
    }

    /// The line of the first live rule that `reply` fires, with what fired it.
    pub fn owed_on(&self, reply: &str) -> Option<String> {
        let bare = BareNumber::of(reply)?;
        let event = Event::Reply {
            line: 0,
            delivered: 0,
            text: reply.to_owned(),
        };
        self.live()
            .find(|(rule, _)| rule.fires_on(&event))
            .map(|(_, line)| format!("{line} It named: {}.", bare.0))
    }

    /// The rules that say a line now, each with its line.
    fn live(&self) -> impl Iterator<Item = (&Rule, &str)> {
        self.rule.iter().filter_map(|rule| {
            let say = rule.say.as_ref().filter(|say| say.live)?;
            Some((rule, say.line.as_str()))
        })
    }
}

impl FromStr for Table {
    type Err = TableError;

    fn from_str(text: &str) -> Result<Table, TableError> {
        let table: Table = toml::from_str(text)?;
        let unheard = |rule: &&Rule| rule.file().is_some() && !rule.when.iter().all(Trigger::brings_a_file);
        match table.rule.iter().find(unheard) {
            Some(rule) => Err(TableError::Unheard(rule.name.0.clone())),
            None => Ok(table),
        }
    }
}

/// One rule: what fires it, for whom, and the facts it delivers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// The rule's name, which its fire prints.
    pub name: RuleName,
    /// The roles it is for, as the staff names them; empty for every role.
    #[serde(default)]
    pub roles: Vec<String>,
    /// The tools whose calls fire it, by name; empty for every tool, and for an event that is no call.
    #[serde(default)]
    pub tool: Vec<String>,
    /// What fires it: any one of these.
    pub when: Vec<Trigger>,
    /// The facts it delivers in a replay.
    #[serde(default)]
    pub deliver: Vec<Fact>,
    /// The line it says in a running conversation; a rule without one speaks in a replay alone.
    #[serde(default)]
    pub say: Option<Say>,
}

/// A rule's name, which names its mark's file: small letters, digits and `-`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct RuleName(String);

impl RuleName {
    /// The name as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RuleName {
    type Error = String;

    fn try_from(name: String) -> Result<RuleName, String> {
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
        match !name.is_empty() && name.bytes().all(plain) {
            true => Ok(RuleName(name)),
            false => Err(format!("{name:?} is no rule name: small letters, digits and `-`")),
        }
    }
}

/// The line a rule says in a running conversation.
#[derive(Debug, Deserialize)]
pub struct Say {
    /// Whether it says it now.
    pub live: bool,
    /// The line.
    pub line: String,
    /// The file whose text follows the line.
    #[serde(default)]
    pub file: Option<UnderHome>,
}

/// A path under the home folder, written `~/a/b`: the names after `~/`, none of them `..`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct UnderHome(PathBuf);

impl TryFrom<String> for UnderHome {
    type Error = String;

    fn try_from(path: String) -> Result<UnderHome, String> {
        let plain = |part: Component<'_>| matches!(part, Component::Normal(_));
        path.strip_prefix("~/")
            .map(Path::new)
            .filter(|names| names.file_name().is_some() && names.components().all(plain))
            .map(|names| UnderHome(names.to_owned()))
            .ok_or_else(|| format!("{path:?} is no path under the home folder: write `~/`, then names without `..`"))
    }
}

/// What a live rule says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said<'t> {
    /// The rule's name.
    pub rule: &'t str,
    /// Its line.
    pub line: &'t str,
    /// The file whose text follows the line, under the home folder.
    pub file: Option<&'t Path>,
}

impl Rule {
    /// Whether `event` is of the rule's tools and any of its triggers fires on it.
    fn fires_on(&self, event: &Event) -> bool {
        let its_tool = match event {
            Event::Call { call, .. } => self.tool.is_empty() || self.tool.contains(&call.tool.tool_name),
            _ => self.tool.is_empty(),
        };
        its_tool && self.when.iter().any(|trigger| trigger.fires_on(event))
    }

    /// The file it says, under the home folder.
    fn file(&self) -> Option<&Path> {
        Some(&self.say.as_ref()?.file.as_ref()?.0)
    }

    /// What it says, with its line `line`.
    fn said<'t>(&'t self, line: &'t str) -> Said<'t> {
        Said {
            rule: self.name.as_str(),
            line,
            file: self.file(),
        }
    }

    /// The percents of the battery it speaks at.
    fn steps(&self) -> impl Iterator<Item = u8> {
        self.when
            .iter()
            .filter_map(|when| match when {
                Trigger::Battery(steps) => Some(steps),
                _ => None,
            })
            .flatten()
            .copied()
    }

    /// The rule's fire at `event`.
    fn fire(&self, event: &Event) -> Fire {
        let (line, delivered) = match event {
            Event::Call { line, delivered, .. } | Event::Reply { line, delivered, .. } => (*line, *delivered),
            Event::Message { line, .. } | Event::Prompt { line, .. } => (*line, *line),
        };
        Fire {
            rule: self.name.0.clone(),
            line,
            delivered,
            deliver: self.deliver.clone(),
        }
    }
}

/// What fires a rule.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// A tool call that touches Rust, by `co hook post`'s own test.
    Rust,
    /// A pattern found in a tool call's name, or in a path, pattern, skill, search or command line the call names.
    Call(Pattern),
    /// A pattern found in a command a Bash line runs: the program without its folder, then its arguments, with one
    /// blank between them and without their quotes. A heredoc's text is no command.
    Command(Pattern),
    /// A pattern found in the path of a file the call wrote, with a tool or in a Bash line, by the same test as a note's
    /// event.
    Wrote(Pattern),
    /// A pattern found in the text of a program the call writes, or hands to an interpreter in a heredoc or an argument.
    /// A program that stands in a file already is not read.
    Program(Pattern),
    /// A pattern found in a tool's output, a failed call's too.
    Output(Pattern),
    /// A pattern found in a company message: its header line, then its text.
    Message(Pattern),
    /// A pattern found in a person's prompt.
    Prompt(Pattern),
    /// A command that sleeps this long or longer while the turn waits for it.
    Sleep(Length),
    /// An error that shows a word zsh cut, as it read `$VAR:` as a modifier.
    CutVariable,
    /// A build, or a look at the disk, while the disk has fewer GiB free than this. A replay does not know the space,
    /// so it never fires there.
    DiskUnder(u64),
    /// An output too long for the conversation, which went to a file.
    LongOutput,
    /// A line that goes on with `&&` after a pipe took the exit code of one of these commands.
    HiddenExit(Vec<Checked>),
    /// A reply to a person that names a pull request without its link.
    BareNumber,
    /// The Mac's battery, without power, down to one of these percents. A replay does not know it, so it never fires
    /// there.
    Battery(Vec<u8>),
    /// Power that is back, for a conversation told of the battery. It never fires in a replay.
    PowerBack,
}

impl Trigger {
    /// Whether it fires at a call or a company message, the events that bring a rule's file.
    fn brings_a_file(&self) -> bool {
        !matches!(
            self,
            Trigger::Prompt(_) | Trigger::BareNumber | Trigger::Battery(_) | Trigger::PowerBack
        )
    }

    /// Whether the trigger fires on `event`.
    fn fires_on(&self, event: &Event) -> bool {
        match (self, event) {
            (Trigger::Rust, Event::Call { call, .. }) => call.tool.touches_rust(),
            (Trigger::Call(pattern), Event::Call { call, .. }) => call.names().any(|name| pattern.is_in(&name)),
            (Trigger::Command(pattern), Event::Call { call, .. }) => {
                call.ran().iter().any(|ran| pattern.is_in(&ran.to_string()))
            }
            (Trigger::Wrote(pattern), Event::Call { call, .. }) => call.wrote().iter().any(|path| pattern.is_in(path)),
            (Trigger::Program(pattern), Event::Call { call, .. }) => {
                call.tool.programs().iter().any(|text| pattern.is_in(text))
            }
            (Trigger::Output(pattern), Event::Call { call, .. }) => pattern.is_in(call.output()),
            (Trigger::Message(pattern), Event::Message { text, .. })
            | (Trigger::Prompt(pattern), Event::Prompt { text, .. }) => pattern.is_in(text),
            (Trigger::Sleep(least), Event::Call { call, .. }) => call.slept().is_some_and(|slept| slept >= least.0),
            (Trigger::CutVariable, Event::Call { call, .. }) => call.shows_a_cut_variable(),
            (Trigger::DiskUnder(gib), Event::Call { call, .. }) => {
                call.minds_the_disk() && call.free().is_some_and(|free| free < gib << 30)
            }
            (Trigger::LongOutput, Event::Call { call, .. }) => call.went_to_a_file(),
            (Trigger::HiddenExit(checked), Event::Call { call, .. }) => call.hides_the_exit_of(checked),
            (Trigger::BareNumber, Event::Reply { text, .. }) => BareNumber::of(text).is_some(),
            _ => false,
        }
    }
}

/// What a trigger looks for in one text: a regular expression, others the text must hold too, and those it must not.
#[derive(Debug, Deserialize)]
#[serde(try_from = "Written")]
pub struct Pattern {
    /// The one found.
    find: Regex,
    /// Those the same text holds too.
    also: Vec<Regex>,
    /// Those the same text holds none of.
    unless: Vec<Regex>,
}

impl Pattern {
    /// The pattern of these regular expressions.
    pub fn new(find: &str, also: &[String], unless: &[String]) -> Result<Pattern, regex::Error> {
        let all = |texts: &[String]| texts.iter().map(|text| Regex::new(text)).collect::<Result<_, _>>();
        Ok(Pattern {
            find: Regex::new(find)?,
            also: all(also)?,
            unless: all(unless)?,
        })
    }

    /// Whether `text` holds it.
    fn is_in(&self, text: &str) -> bool {
        iter::once(&self.find).chain(&self.also).all(|held| held.is_match(text))
            && !self.unless.iter().any(|barred| barred.is_match(text))
    }
}

/// A pattern as the table writes it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    /// One regular expression.
    Plain(String),
    /// One with what must stand beside it and what must not.
    Narrowed(Narrowed),
}

/// A pattern with what must stand beside it and what must not.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Narrowed {
    /// The regular expression found.
    find: String,
    /// Those the same text holds too.
    #[serde(default)]
    also: Vec<String>,
    /// Those the same text holds none of.
    #[serde(default)]
    unless: Vec<String>,
}

impl TryFrom<Written> for Pattern {
    type Error = regex::Error;

    fn try_from(written: Written) -> Result<Pattern, regex::Error> {
        match written {
            Written::Plain(find) => Pattern::new(&find, &[], &[]),
            Written::Narrowed(Narrowed { find, also, unless }) => Pattern::new(&find, &also, &unless),
        }
    }
}

/// A length of time as `sleep` takes one: seconds, or a number with its unit.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
pub struct Length(Duration);

impl TryFrom<String> for Length {
    type Error = LimitError;

    fn try_from(text: String) -> Result<Length, LimitError> {
        Ok(Length(text.parse::<Limit>()?.duration().unwrap_or_default()))
    }
}

/// A command whose exit code says whether the next step may run: a program, or a program and what it is asked to do.
#[derive(Debug, Deserialize)]
#[serde(from = "String")]
pub struct Checked {
    /// The program's name.
    program: String,
    /// What it is asked to do; none for all of it.
    verb: Option<String>,
}

impl From<String> for Checked {
    fn from(text: String) -> Checked {
        match text.split_once(' ') {
            Some((program, verb)) => Checked {
                program: program.to_owned(),
                verb: Some(verb.to_owned()),
            },
            None => Checked {
                program: text,
                verb: None,
            },
        }
    }
}

impl Checked {
    /// Whether `ran` is this command.
    fn is(&self, ran: &Ran) -> bool {
        ran.program == self.program && self.verb.as_deref().is_none_or(|verb| ran.verb() == Some(verb))
    }
}

/// The first pull request or issue a reply names by its number alone, as the reply writes it. A number the reply links
/// somewhere, and one in code, is not bare.
struct BareNumber(String);

impl BareNumber {
    /// The one in `reply`; none when every number has its link.
    fn of(reply: &str) -> Option<BareNumber> {
        let words = CODE.replace_all(reply, " ");
        let linked: Vec<&str> = LINKED
            .captures_iter(&words)
            .filter_map(|found| found.get(1))
            .map(|number| number.as_str())
            .collect();
        let plain = LINK.replace_all(&words, " ");
        NUMBER.captures_iter(&plain).find_map(|found| {
            let (named, number) = found.get(1).zip(found.get(2)).or(found.get(3).zip(found.get(4)))?;
            (!linked.contains(&number.as_str())).then(|| BareNumber(named.as_str().to_owned()))
        })
    }
}

/// A fact a rule delivers, word for word as the memory store holds it, and the decision it comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// The fact's text.
    pub fact: String,
    /// The decision the fact comes from, by its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Where a rule fired: the transcript line of the call or prompt that fired it, and the line its facts reach the
/// conversation at, the call's result or the prompt itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fire {
    /// The rule's name.
    pub rule: String,
    /// The line of the call or prompt that fired it, counted from 0.
    pub line: usize,
    /// The line its facts reach the conversation at, counted from 0.
    pub delivered: usize,
    /// The facts it delivers.
    pub deliver: Vec<Fact>,
}

/// What a trigger can fire on.
enum Event {
    /// A tool call, at the line of its result.
    Call {
        /// The line of the call.
        line: usize,
        /// The line of its result.
        delivered: usize,
        /// The call and its output.
        call: Box<Call>,
    },
    /// A company message, at the line that carries it.
    Message {
        /// Its line.
        line: usize,
        /// Its header line, then its text.
        text: String,
    },
    /// A person's prompt.
    Prompt {
        /// Its line.
        line: usize,
        /// Its words.
        text: String,
    },
    /// The last words before a person's prompt.
    Reply {
        /// Their line.
        line: usize,
        /// The line of the prompt.
        delivered: usize,
        /// The words.
        text: String,
    },
}

impl Event {
    /// The company messages in `text`, which stands at `line`, each without the marks that quote its lines.
    fn messages(text: &str, line: usize) -> Vec<Event> {
        let starts: Vec<usize> = HEADER.find_iter(text).map(|header| header.start()).collect();
        let ends = starts.iter().skip(1).copied().chain([text.len()]);
        let said = |message: &str| {
            let lines = message.lines().map(|line| line.strip_prefix("> ").unwrap_or(line));
            lines.collect::<Vec<_>>().join("\n")
        };
        starts
            .iter()
            .zip(ends)
            .filter_map(|(start, end)| text.get(*start..end))
            .map(|message| Event::Message {
                line,
                text: said(message),
            })
            .collect()
    }
}

/// A tool call with its output, as `co hook post` reads one, and the search a ToolSearch call names.
struct Call {
    /// The call, its output as its response.
    tool: ToolCall,
    /// The search a ToolSearch call names.
    query: Option<String>,
    /// The folder whose disk it ran on; none in a replay.
    disk: Option<PathBuf>,
}

impl Call {
    /// What it fires triggers with, its result at `delivered`: itself, and each company message its output carries.
    fn events(self, line: usize, delivered: usize) -> Vec<Event> {
        let messages = Event::messages(self.output(), delivered);
        let call = Event::Call {
            line,
            delivered,
            call: Box::new(self),
        };
        iter::once(call).chain(messages).collect()
    }

    /// The commands a Bash call ran.
    fn ran(&self) -> Vec<Ran> {
        self.tool
            .tool_input
            .command
            .as_deref()
            .map(Ran::all)
            .unwrap_or_default()
    }

    /// The path of each file it wrote.
    fn wrote(&self) -> Vec<String> {
        let ran = self
            .tool
            .tool_input
            .command
            .as_deref()
            .map(commands)
            .unwrap_or_default();
        self.tool.files_written(&ran)
    }

    /// The longest sleep the turn waited for.
    fn slept(&self) -> Option<Duration> {
        if self.tool.tool_input.run_in_background {
            return None;
        }
        let slept = |ran: Ran| {
            let times = ran
                .args
                .iter()
                .filter_map(|time| time.parse::<Limit>().ok()?.duration());
            (ran.program == "sleep").then(|| times.sum())
        };
        self.ran().into_iter().filter_map(slept).max()
    }

    /// Whether an error shows what zsh made of an unbraced `$VAR:`: the text after the modifier's letter without that
    /// letter, or the shell's own words for a modifier it could not read.
    fn shows_a_cut_variable(&self) -> bool {
        let Some(command) = self.tool.tool_input.command.as_deref() else {
            return false;
        };
        let mut cuts = MODIFIED.captures_iter(command).peekable();
        if cuts.peek().is_none() {
            return false;
        }
        let printed = self.printed();
        let errors: Vec<&str> = printed.lines().filter(|line| FAILED.is_match(line)).collect();
        cuts.any(|cut| {
            let (letter, rest) = (&cut[1], &cut[2]);
            errors.iter().any(|error| {
                let cut_short = error.match_indices(rest).any(|(at, _)| !error[..at].ends_with(letter));
                let refused = error.contains("bad substitution") || error.contains("unrecognized modifier");
                cut_short || error.starts_with("(eval):") && refused
            })
        })
    }

    /// Whether it builds, or looks at the disk's space.
    fn minds_the_disk(&self) -> bool {
        self.ran().iter().any(|ran| {
            let builds = BUILDS.iter().find(|(program, _)| ran.program == *program);
            ran.program == "df" || builds.is_some_and(|(_, verbs)| ran.verb().is_some_and(|verb| verbs.contains(&verb)))
        })
    }

    /// Whether a pipe took the exit code of one of `checked` and `&&` went on after the pipe's last command, which
    /// passes whatever came before it. A finder at the end is itself the check, and a line that sets `pipefail` or
    /// reads `pipestatus` keeps the exit code.
    fn hides_the_exit_of(&self, checked: &[Checked]) -> bool {
        let ran = self.ran();
        let keeps = |arg: &String| KEPT.iter().any(|word| arg.to_ascii_lowercase().contains(word));
        if ran.iter().flat_map(|ran| &ran.args).any(keeps) {
            return false;
        }
        ran.split_inclusive(|ran| ran.then != Then::Pipe).any(|pipeline| {
            pipeline.split_last().is_some_and(|(last, before)| {
                let asks = FINDERS.contains(&last.program.as_str());
                last.then == Then::And && !asks && before.iter().any(|ran| checked.iter().any(|one| one.is(ran)))
            })
        })
    }

    /// The free bytes of the disk it ran on; none when they do not read.
    fn free(&self) -> Option<u64> {
        let disk = rustix::fs::statvfs(self.disk.as_deref()?).ok()?;
        Some(disk.f_bavail.saturating_mul(disk.f_frsize))
    }

    /// Whether its output went to a file.
    fn went_to_a_file(&self) -> bool {
        let response = self.tool.tool_response.as_ref();
        response.is_some_and(|response| response.persisted_output_path.is_some())
            || self.output().starts_with(PERSISTED)
    }

    /// All it printed: a failed call's error, else its output and its standard error.
    fn printed(&self) -> String {
        let response = self.tool.tool_response.as_ref();
        let parts = [
            self.tool.error.as_deref(),
            response.and_then(|response| response.stdout.as_deref()),
            response.and_then(|response| response.stderr.as_deref()),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join("\n")
    }

    /// The tool's name and each path, pattern, skill, search and command line the call names, a command line without
    /// the text of its here-documents, which the shell never runs.
    fn names(&self) -> impl Iterator<Item = Cow<'_, str>> {
        let given = &self.tool.tool_input;
        let named = [
            &given.file_path,
            &given.path,
            &given.glob,
            &given.pattern,
            &given.skill,
            &self.query,
        ];
        let command = given.command.as_deref().map(Ran::without_heredocs);
        [self.tool.tool_name.as_str()]
            .into_iter()
            .chain(named.into_iter().flatten().map(String::as_str))
            .map(Cow::from)
            .chain(command.map(Cow::from))
    }

    /// The tool's output; a failed call's is its error, without the line that names a command's exit code.
    fn output(&self) -> &str {
        if let Some(error) = self.tool.error.as_deref() {
            return match error.strip_prefix(EXITED) {
                Some(exited) => exited.split_once('\n').map_or("", |(_, output)| output),
                None => error,
            };
        }
        let response = self.tool.tool_response.as_ref();
        response
            .and_then(|response| response.stdout.as_deref())
            .unwrap_or_default()
    }
}

/// A transcript's lines from the first one wanted, read one entry at a time, each call held until its result.
struct Transcript<R> {
    /// The transcript.
    reader: R,
    /// The lines wanted.
    lines: Range<usize>,
    /// The next line's number.
    line: usize,
    /// The calls read whose results are not, by call id, with their line.
    pending: HashMap<String, (usize, Used)>,
    /// The model's last words since the last prompt, with their line.
    said: Option<(usize, String)>,
    /// The line being read.
    buffer: Vec<u8>,
}

impl<R: BufRead> Transcript<R> {
    /// The transcript `reader`, from its line `lines.start` until `lines.end`.
    fn new(reader: R, lines: Range<usize>) -> Transcript<R> {
        Transcript {
            reader,
            lines,
            line: 0,
            pending: HashMap::new(),
            said: None,
            buffer: Vec::new(),
        }
    }

    /// The events of the next wanted line, none for a line that is no entry; `None` past the last line wanted.
    fn next_entry(&mut self) -> io::Result<Option<Vec<Event>>> {
        loop {
            if self.line >= self.lines.end {
                return Ok(None);
            }
            self.buffer.clear();
            if self.reader.read_until(b'\n', &mut self.buffer)? == 0 {
                return Ok(None);
            }
            let line = self.line;
            self.line += 1;
            if line < self.lines.start {
                continue;
            }
            let events = serde_json::from_slice::<Entry>(&self.buffer)
                .map(|entry| entry.events(line, &mut self.pending, &mut self.said))
                .unwrap_or_default();
            return Ok(Some(events));
        }
    }
}

/// One thing a session did or was told.
pub enum Told {
    /// A tool call, with its answer.
    Call(Box<ToolCall>),
    /// A company message, or a person's prompt.
    Message(String),
}

/// A transcript's calls and messages, each with the entry that brought it.
pub struct Tellings<R> {
    /// The transcript.
    reader: R,
    /// The lines read.
    line: usize,
    /// The calls read whose results are not, by call id, with their line.
    pending: HashMap<String, (usize, Used)>,
    /// What the entry read last told, the next one last.
    ready: Vec<Telling>,
    /// The line being read.
    buffer: Vec<u8>,
}

/// A call or a message, and where it stands.
pub struct Telling {
    /// The uuid of the entry that holds the answer or the message; empty when it has none.
    pub entry: String,
    /// That entry's line, from 1, counted from where the reading began.
    pub line: usize,
    /// When that entry was written; none when it does not say.
    pub at: Option<Timestamp>,
    /// What it is.
    pub told: Told,
}

impl<R: BufRead> Tellings<R> {
    /// What the transcript `reader` tells; a line that is no transcript entry tells nothing.
    pub fn of(reader: R) -> Tellings<R> {
        Tellings {
            reader,
            line: 0,
            pending: HashMap::new(),
            ready: Vec::new(),
            buffer: Vec::new(),
        }
    }

    /// What `entry` tells, in order.
    fn tellings(&mut self, mut entry: Entry) -> Vec<Telling> {
        let uuid = entry.uuid.take().unwrap_or_default();
        let at = entry.timestamp;
        let events = entry.events(self.line, &mut self.pending, &mut None).into_iter();
        let told = events.filter_map(|event| match event {
            Event::Call { call, .. } => Some(Told::Call(Box::new(call.tool))),
            Event::Message { text, .. } | Event::Prompt { text, .. } => Some(Told::Message(text)),
            Event::Reply { .. } => None,
        });
        told.map(|told| Telling {
            entry: uuid.clone(),
            line: self.line,
            at,
            told,
        })
        .collect()
    }
}

impl<R: BufRead> Iterator for Tellings<R> {
    type Item = io::Result<Telling>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(telling) = self.ready.pop() {
                return Some(Ok(telling));
            }
            self.buffer.clear();
            match self.reader.read_until(b'\n', &mut self.buffer) {
                Ok(0) => return None,
                Ok(_) => self.line += 1,
                Err(error) => return Some(Err(error)),
            }
            if let Ok(entry) = serde_json::from_slice::<Entry>(&self.buffer) {
                self.ready = self.tellings(entry);
                self.ready.reverse();
            }
        }
    }
}

/// A transcript line, the fields the triggers read.
#[derive(Deserialize)]
struct Entry {
    /// Who wrote the line.
    #[serde(rename = "type")]
    kind: Kind,
    /// What the line says, absent on Claude Code's own records.
    #[serde(default)]
    message: Option<Message>,
    /// Who started the turn: a person's prompt reads `human`.
    #[serde(default)]
    origin: Option<Origin>,
    /// Text Claude Code adds to a turn, such as a hook's output.
    #[serde(default, rename = "isMeta")]
    meta: bool,
    /// The summary that opens a compacted conversation.
    #[serde(default, rename = "isCompactSummary")]
    summary: bool,
    /// Its id.
    #[serde(default)]
    uuid: Option<String>,
    /// When it was written.
    #[serde(default)]
    timestamp: Option<Timestamp>,
    /// What Claude Code put beside a turn, absent on every other line.
    #[serde(default)]
    attachment: Option<Attachment>,
}

/// What Claude Code puts beside a turn.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Attachment {
    /// What a hook added.
    HookAdditionalContext {
        /// Its texts.
        content: Vec<String>,
    },
    /// Anything else, such as a file.
    #[serde(other)]
    Other,
}

impl Entry {
    /// The entry's events: each result of a pending call, each company message a result or a hook brings, and a
    /// person's prompt with the reply before it; an assistant
    /// entry's calls wait in `pending`, its words in `said`. Only user and assistant entries count: Claude Code's own
    /// records repeat messages already read.
    fn events(
        self,
        line: usize,
        pending: &mut HashMap<String, (usize, Used)>,
        said: &mut Option<(usize, String)>,
    ) -> Vec<Event> {
        let human = self.origin.is_some_and(|origin| origin.kind == "human") && !self.meta && !self.summary;
        let blocks = match self.message.map(|message| message.content) {
            Some(Content::Blocks(blocks)) => blocks,
            Some(Content::Text(text)) => vec![Block::Text { text }],
            None => Vec::new(),
        };
        let mut events = Vec::new();
        if let Some(Attachment::HookAdditionalContext { content }) = self.attachment {
            events.extend(content.iter().flat_map(|added| Event::messages(added, line)));
        }
        for block in blocks {
            match (&self.kind, block) {
                (Kind::Assistant, Block::ToolUse { id, name, input }) => {
                    pending.insert(id, (line, Used { name, input }));
                }
                (
                    Kind::User,
                    Block::ToolResult {
                        tool_use_id,
                        content,
                        is_error,
                    },
                ) => {
                    if let Some((used_at, used)) = pending.remove(&tool_use_id) {
                        let output = content.map(Answer::text).unwrap_or_default();
                        events.extend(used.call(output, is_error).events(used_at, line));
                    }
                }
                (Kind::Assistant, Block::Text { text }) => *said = Some((line, text)),
                (Kind::User, Block::Text { text }) if human && !text.starts_with("<system-reminder>") => {
                    events.extend(said.take().map(|(at, reply)| Event::Reply {
                        line: at,
                        delivered: line,
                        text: reply,
                    }));
                    events.push(Event::Prompt { line, text });
                }
                _ => {}
            }
        }
        events
    }
}

/// Who wrote a transcript line.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    /// A person, a tool's result, or Claude Code speaking for the conversation.
    User,
    /// The model.
    Assistant,
    /// A record of Claude Code's own, such as `api-request-blob`, the messages of a request sent again to the model.
    #[serde(other)]
    Other,
}

/// Who started a turn.
#[derive(Deserialize)]
struct Origin {
    /// `human` for a person's prompt.
    kind: String,
}

/// A transcript entry's message.
#[derive(Deserialize)]
struct Message {
    /// Its words or its blocks.
    content: Content,
}

/// A message's content: plain words, or blocks.
#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    /// Plain words.
    Text(String),
    /// Blocks of text, calls and results.
    Blocks(Vec<Block>),
}

/// A block of a message.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    /// Words.
    Text {
        /// The words.
        text: String,
    },
    /// A tool call.
    ToolUse {
        /// The id its result names.
        id: String,
        /// The tool.
        name: String,
        /// What the call gives the tool.
        input: Box<Input>,
    },
    /// A tool's result.
    ToolResult {
        /// The call it answers.
        tool_use_id: String,
        /// What the tool answered.
        #[serde(default)]
        content: Option<Answer>,
        /// Whether the call failed.
        #[serde(default)]
        is_error: bool,
    },
    /// Any other block, such as thinking or an image.
    #[serde(other)]
    Other,
}

/// What a call gives its tool: `co hook post`'s fields and a ToolSearch call's search.
#[derive(Deserialize)]
struct Input {
    /// `co hook post`'s fields.
    #[serde(flatten)]
    given: ToolInput,
    /// A ToolSearch call's search.
    #[serde(default)]
    query: Option<String>,
}

/// A call read, waiting for its result.
struct Used {
    /// The tool.
    name: String,
    /// What the call gives it.
    input: Box<Input>,
}

impl Used {
    /// The call with `output`, its result's text, which is the error of a call that `failed`.
    fn call(self, output: String, failed: bool) -> Call {
        let (output, error) = if failed {
            (None, Some(output))
        } else {
            (Some(output), None)
        };
        Call {
            tool: ToolCall {
                tool_name: self.name,
                tool_input: self.input.given,
                tool_response: output.map(|output| ToolResponse {
                    stdout: Some(output),
                    ..ToolResponse::default()
                }),
                error,
            },
            query: self.input.query,
            disk: None,
        }
    }
}

/// A tool's answer: plain text, or blocks of text and images.
#[derive(Deserialize)]
#[serde(untagged)]
enum Answer {
    /// Plain text.
    Text(String),
    /// Blocks, an image's without text.
    Blocks(Vec<AnswerBlock>),
}

impl Answer {
    /// The answer's text, its blocks' joined by lines.
    fn text(self) -> String {
        match self {
            Answer::Text(text) => text,
            Answer::Blocks(blocks) => blocks
                .into_iter()
                .filter_map(|block| block.text)
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
}

/// One block of a tool's answer.
#[derive(Deserialize)]
struct AnswerBlock {
    /// Its text, absent on an image.
    #[serde(default)]
    text: Option<String>,
}

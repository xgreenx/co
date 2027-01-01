//! `hook triggers`: plain trigger rules. `build/triggers.toml` lists each rule: what
//! fires it in a Claude Code conversation (a tool call that touches Rust, a row of a repository, a pattern in a call, in a
//! tool's output, in a company message or in a person's prompt), for which roles and tools, and the facts it delivers
//! there, word for word as the memory store holds them.
//! `co hook triggers --transcript <file>` reads a conversation's transcript and prints, one JSON line each, where each
//! rule first fires and where its facts reach the conversation.

use std::{
    fs::File,
    io::{
        self,
        BufRead,
        BufReader,
    },
    mem,
    ops::Range,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    sync::LazyLock,
    time::Duration,
};

use clap::Args;
use co_core::{
    Build,
    ConfigError,
    Positions,
    Refusal,
    Refuses,
    Repo,
    Switches,
    pattern,
};
use co_store::Row;
use jiff::SignedDuration;
use regex::Regex;
use serde::{
    Deserialize,
    Deserializer,
    de::Error as _,
};
use thiserror::Error;

use crate::{
    Context,
    cmd::hook::{
        call::ToolCall,
        triggers::{
            called::Call,
            event::Event,
            number::BareNumber,
            transcript::Transcript,
        },
    },
};

pub use exit::Checked;
pub(crate) use exit::{
    EXITED,
    FailedText,
};
pub use pattern::Pattern;
pub use rule::{
    Fact,
    Fire,
    Rule,
    RuleName,
    RuleNameError,
    Said,
    Say,
    UnderHome,
    UnderHomeError,
};
pub use sleep::Length;
pub use told::{
    Telling,
    Tellings,
    Told,
};
pub use trigger::Trigger;

mod called;
mod cut;
mod disk;
mod entry;
mod event;
mod exit;
mod number;
mod pattern;
mod rule;
mod sleep;
mod sought;
mod told;
mod transcript;
mod trigger;

/// The trigger table's name in the build folder.
const TABLE: &str = "triggers.toml";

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
        let named =
            |e: io::Error| Refusal::new(format!("{}: {e}", self.transcript.display()));
        let file = File::open(&self.transcript).map_err(named)?;
        let lines = self.from..self.to.unwrap_or(usize::MAX);
        for fire in table.fires(BufReader::new(file), lines).map_err(named)? {
            let line = serde_json::to_string(&fire)
                .map_err(|e| Refusal::new(format!("the output: {e}")))?;
            writeln!(ctx.out, "{line}")
                .map_err(|e| Refusal::new(format!("the output did not print: {e}")))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// A line that runs one command, after a step into a folder or none: its program without a folder, and its subcommand.
static ALONE: LazyLock<Regex> = pattern!(
    r"^\s*(?:cd\s+[^\s;&|]+\s*&&\s*)?(?:[^\s;&|]*/)?([a-z0-9-]+)\s+(?:-[Cc]\s+\S+\s+)*([a-z][a-z0-9-]*)(?:\s+(?:[^;&|\n]|>&\d)*)?\s*$"
);

/// A trigger table that cannot be read or does not parse, a pattern that is no regular expression included.
#[derive(Debug, Error)]
pub enum TableError {
    /// The build folder holds no `triggers.toml` that is a list of rules.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A rule says a file, and one of its triggers speaks at no call, no row and no company message.
    #[error(
        "{TABLE}: the rule {0} says a file, which only a call, a row or a company message can bring"
    )]
    Unheard(String),
    /// A rule holds an expression that cannot be built, such as one that is too large.
    #[error("{TABLE}: the rule {rule} never fires by one of its expressions: {why}")]
    Unbuilt {
        /// The rule's name.
        rule: String,
        /// Why it is not built.
        why: regex::Error,
    },
}

impl Refuses for TableError {}

/// `build/triggers.toml`: the plain trigger rules.
#[derive(Debug, Deserialize)]
pub struct Table {
    /// The commands whose failures count for nothing: a member runs them until they work, or their exit code is an
    /// answer.
    #[serde(default)]
    tried: Vec<Checked>,
    /// Each rule, in the table's order.
    rule: Vec<Rule>,
    /// The question after a long run; none is asked where it is missing.
    #[serde(default)]
    long_run: Option<LongRun>,
    /// What belongs to the code that a plain command showed; nothing is told of it where this is missing.
    #[serde(default)]
    plain_code: Option<PlainCode>,
}

/// The look for what belongs to the code that a plain command showed.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlainCode {
    /// How long it may take, [`PlainCode::MOST`] at most: the command's answer waits for it.
    #[serde(deserialize_with = "PlainCode::within")]
    pub(crate) within: Duration,
    /// Whether the places that use a name which a search looked for are told too.
    #[serde(default)]
    pub(crate) callers: bool,
}

impl PlainCode {
    /// Claude Code ends the hook after 10 s, and what it was to tell by then reaches nobody.
    const MOST: Duration = Duration::from_secs(5);
    /// What a look and all before it in its hook take together at most: a second stays for what comes behind.
    const HOOK: Duration = Duration::from_secs(9);

    /// How long a look may take that has `within`, in a hook that ran for `spent`.
    pub fn left(within: Duration, spent: Duration) -> Duration {
        within.min(PlainCode::HOOK.saturating_sub(spent))
    }

    fn within<'de, D: Deserializer<'de>>(written: D) -> Result<Duration, D::Error> {
        let written = SignedDuration::deserialize(written)?;
        let within = Duration::try_from(written).ok();
        within
            .filter(|within| !within.is_zero() && *within <= PlainCode::MOST)
            .ok_or_else(|| D::Error::custom("a time above 0 s, and 5 s at most"))
    }
}

/// The question to a member whose own command ran long in the background.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LongRun {
    /// The shortest run that is asked about.
    pub(crate) after: SignedDuration,
    /// What the question asks, behind the command, its start and its length.
    pub(crate) say: String,
}

impl Switches for Table {
    fn switches(&self) -> Positions {
        let Table {
            long_run,
            plain_code,
            tried: _,
            rule: _,
        } = self;
        vec![
            ("long_run".to_owned(), long_run.is_some().into()),
            ("plain_code".to_owned(), plain_code.is_some().into()),
            (
                "plain_code.callers".to_owned(),
                plain_code.as_ref().is_some_and(|look| look.callers).into(),
            ),
        ]
    }
}

impl Table {
    /// The table of the build folder.
    pub fn of(build: &Build) -> Result<Table, TableError> {
        let table: Table = build.read(TABLE)?;
        let unheard = |rule: &&Rule| {
            rule.files().next().is_some() && !rule.when.iter().all(Trigger::brings_a_file)
        };
        match table.rule.iter().find(unheard) {
            Some(rule) => Err(TableError::Unheard(rule.name.as_str().to_owned())),
            None => Ok(table),
        }
    }

    /// Builds each expression of each rule. A hook builds one only for a text that can hold it, so a table's check asks
    /// this beside [`Table::of`].
    pub fn builds(&self) -> Result<(), TableError> {
        for rule in &self.rule {
            for pattern in rule.when.iter().filter_map(Trigger::pattern) {
                pattern.builds().map_err(|why| TableError::Unbuilt {
                    rule: rule.name.as_str().to_owned(),
                    why,
                })?;
            }
        }
        Ok(())
    }

    /// Each rule's first fire in `lines` of the transcript, in the order their facts reach the conversation. A line
    /// that is no transcript entry, such as the last one while Claude Code writes it, fires nothing. Of the rules that
    /// say a line, the first in the table speaks at an entry; the next waits for its next event.
    pub fn fires(
        &self,
        transcript: impl BufRead,
        lines: Range<usize>,
    ) -> io::Result<Vec<Fire>> {
        let mut fired: Vec<Fire> = Vec::new();
        let mut transcript = Transcript::new(transcript, lines);
        while fired.len() < self.rule.len()
            && let Some(events) = transcript.next_entry()?
        {
            let mut spoken = false;
            let firing: Vec<Fire> = self
                .rule
                .iter()
                .filter(|rule| !fired.iter().any(|fire| fire.rule == rule.name.as_str()))
                .filter_map(|rule| {
                    Some((rule, events.iter().find(|event| rule.fires_on(event))?))
                })
                .filter(|(rule, _)| {
                    rule.say.is_none() || !mem::replace(&mut spoken, true)
                })
                .map(|(rule, event)| rule.fire(event))
                .collect();
            fired.extend(firing);
        }
        Ok(fired)
    }
}

impl Table {
    /// The rule `name`.
    pub(crate) fn named(&self, name: &str) -> Option<&Rule> {
        self.rule.iter().find(|rule| rule.name.as_str() == name)
    }

    /// Its rules, in the table's order.
    pub fn rules(&self) -> &[Rule] {
        &self.rule
    }

    /// Its question after a long run.
    pub(crate) fn long_run(self) -> Option<LongRun> {
        self.long_run
    }

    /// The look for what belongs to the code of a plain command; none where it is off.
    pub(crate) fn plain_code(self) -> Option<PlainCode> {
        self.plain_code
    }

    /// The rules a member of `role` reads: those for every role and those that name it. An unknown role reads the
    /// first alone.
    pub fn for_role(mut self, role: Option<&str>) -> Table {
        self.rule.retain(|rule| rule.is_for(role));
        self
    }

    /// What each live rule that `call` or a company message in its output fires says; free disk space is that of `disk`.
    pub fn said_on<'t>(
        &'t self,
        call: &ToolCall,
        disk: &Path,
    ) -> impl Iterator<Item = Said<'t>> {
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

    /// What each live rule that `row`, of a task in `repos`, fires says as its chat comes to it.
    pub fn said_at_row(
        &self,
        row: &Row,
        repos: &[Repo],
    ) -> impl Iterator<Item = Said<'_>> {
        self.live()
            .filter(|(rule, _)| rule.fires_at(row, repos))
            .map(|(rule, line)| rule.said(line))
    }

    /// What each live rule that one of `events` fires says.
    fn said_at(&self, events: Vec<Event>) -> impl Iterator<Item = Said<'_>> {
        self.live()
            .filter(move |(rule, _)| events.iter().any(|event| rule.fires_on(event)))
            .map(|(rule, line)| rule.said(line))
    }

    /// What each live rule that says files says.
    pub fn said_files(&self) -> impl Iterator<Item = Said<'_>> {
        self.live()
            .map(|(rule, line)| rule.said(line))
            .filter(|said| !said.files.is_empty())
    }

    /// The program and subcommand whose exit code `call` ended with, where its line runs nothing else but a step into a
    /// folder before it; none in the background, without an exit code, or for one the table names in `tried`.
    pub fn command_of(&self, call: &ToolCall) -> Option<String> {
        let input = &call.tool_input;
        if input.run_in_background
            || call
                .error
                .as_ref()
                .is_some_and(|error| !error.starts_with(EXITED))
        {
            return None;
        }
        let found = ALONE.captures(input.command.as_deref()?)?;
        let (program, verb) = (&found[1], &found[2]);
        let tried = self.tried.iter().any(|one| one.is(program, verb));
        (!tried).then(|| format!("{program} {verb}"))
    }

    /// The step a battery with `percent` left is at, the lowest one of a live rule not under it, with that rule's line.
    /// A battery that gives no percent is at the highest step.
    pub fn at_battery(&self, percent: Option<u8>) -> Option<(u8, &str)> {
        let steps = self
            .live()
            .flat_map(|(rule, line)| rule.steps().map(move |step| (step, line)));
        match percent {
            Some(percent) => steps
                .filter(|(step, _)| *step >= percent)
                .min_by_key(|(step, _)| *step),
            None => steps.max_by_key(|(step, _)| *step),
        }
    }

    /// The line of the first live rule for power that is back.
    pub fn power_back(&self) -> Option<&str> {
        self.live()
            .find(|(rule, _)| {
                rule.when
                    .iter()
                    .any(|when| matches!(when, Trigger::PowerBack))
            })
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

//! A turn: a prompt and every request until the next.

use std::collections::BTreeSet;
use std::ops::Not;
use std::sync::Arc;

use co_core::TaskId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::json::Raw;
use crate::refs::{MESSAGE, Sorted, VERDICT, Words, reads_inbox, refs};
use crate::shell::Ran;
use crate::tokens::Tokens;

/// The tools that launch a subagent.
const AGENT_TOOLS: [&str; 2] = ["Agent", "Task"];
/// Tools that only look: a turn a notice woke that called nothing else was spent waiting.
const LOOKING: [&str; 13] = [
    "Read",
    "Grep",
    "Glob",
    "ToolSearch",
    "TaskOutput",
    "TaskGet",
    "TaskList",
    "ListAgents",
    "ScheduleWakeup",
    "mcp__ccd_session_mgmt__list_sessions",
    "mcp__ccd_session_mgmt__get_session",
    "mcp__ccd_session_mgmt__list_events",
    "mcp__ccd_pr__get_status",
];

/// A prompt and every request until the next: when it ran, what it names, what started it, whether it did more than
/// look, the agents it launched, the requests it read (`asked`, none when it read none), its tokens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// When its prompt came; none when the prompt's record has no time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
    /// Its last record's time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Timestamp>,
    /// What its prompt names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<Arc<str>>,
    /// What its tool calls' arguments name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used: Vec<Arc<str>>,
    /// A notice started it, not a person's or a session's word.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub notice: bool,
    /// It called a tool that does more than look.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub acted: bool,
    /// The tool calls that launched its subagents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    /// What the requests it read name: the messages its inbox reads printed and those carried to it, its verdicts'
    /// tasks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<Vec<Arc<str>>>,
    /// The tasks it gave a verdict on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verdicts: Vec<Arc<str>>,
    /// Its requests' tokens once it closed.
    #[serde(default, skip_serializing_if = "Tokens::is_zero")]
    pub tokens: Tokens,
    /// What a turn still open keeps: its requests by id, and its inbox reads whose output has not come.
    #[serde(default, skip_serializing_if = "Open::is_empty")]
    open: Open,
}

/// The part of the last turn of a log that later records may change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Open {
    /// Each request's tokens by its id, in the order first read: one request is written as one record per content
    /// block, each carrying the request's usage, and the last counts. A request no other record repeats has no id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    requests: Vec<(Option<String>, Tokens)>,
    /// Inbox reads whose output has not been read yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reads: Vec<String>,
}

impl Open {
    fn is_empty(&self) -> bool {
        self.requests.is_empty() && self.reads.is_empty()
    }
}

impl Turn {
    /// A turn begun at `at` by a prompt naming `named`.
    pub fn new(at: Option<Timestamp>, named: Vec<String>, notice: bool) -> Turn {
        Turn {
            at,
            end: at,
            named: named.into_iter().map(Arc::from).collect(),
            notice,
            ..Turn::default()
        }
    }

    /// A turn whose requests are already summed: a launcher's record of one.
    pub fn summed(at: Option<Timestamp>, asked: Vec<String>, tokens: Tokens) -> Turn {
        Turn {
            asked: Some(asked.into_iter().map(Arc::from).collect()),
            tokens,
            ..Turn::new(at, Vec::new(), false)
        }
    }

    /// Moves its end to `at` when `at` is later.
    pub fn reach(&mut self, at: Option<Timestamp>) {
        if at > self.end {
            self.end = at;
        }
    }

    /// One request's tokens under its id: a later record of the same request replaces the earlier.
    pub fn request(&mut self, id: String, tokens: Tokens) {
        match self
            .open
            .requests
            .iter_mut()
            .rev()
            .find(|(known, _)| known.as_ref() == Some(&id))
        {
            Some((_, kept)) => *kept = tokens,
            None => self.open.requests.push((Some(id), tokens)),
        }
    }

    /// One billed request no other record repeats.
    pub fn bill(&mut self, tokens: Tokens) {
        self.open.requests.push((None, tokens));
    }

    /// A tool call, by its id when the log gave one: what it names, an agent it launched, an inbox read whose output
    /// comes later, a verdict.
    pub fn call(&mut self, name: &str, call: Option<&str>, arguments: Option<&RawValue>) {
        if !LOOKING.contains(&name) {
            self.acted = true;
        }
        self.used.merge(refs(arguments.map_or("null", RawValue::get)));
        if let Some(call) = call
            && AGENT_TOOLS.contains(&name)
        {
            self.agents.push(call.to_owned());
        }
        if name == "Bash" {
            let command = arguments.and_then(Raw::command).unwrap_or_default();
            if let Some(call) = call
                && reads_inbox(&command)
            {
                self.open.reads.push(call.to_owned());
            }
            let verdicts: Vec<String> = VERDICT.captures_iter(&command).map(|c| c[1].to_owned()).collect();
            if !verdicts.is_empty() {
                self.verdicts.merge(command.verdicts());
                self.ask(verdicts);
            }
        }
    }

    /// Reads what a tool call printed: a message an inbox read printed names the tasks and PRs it asks for.
    pub fn printed(&mut self, call: &str, output: &str) {
        if self.open.reads.iter().any(|read| read == call) && MESSAGE.is_match(output) {
            self.ask(refs(output));
        }
    }

    /// Whether the output of tool call `call` is one [`Turn::printed`] reads.
    pub fn awaits(&self, call: &str) -> bool {
        self.open.reads.iter().any(|read| read == call)
    }

    /// Reads the text of a message carried to it, which names the tasks and PRs it asks for. One that names none asks
    /// for none, and leaves a turn already under way on its task.
    pub fn carried(&mut self, text: &str) {
        let named = refs(text);
        if !named.is_empty() || self.open.requests.is_empty() {
            self.ask(named);
        }
    }

    fn ask(&mut self, found: Vec<String>) {
        self.asked.get_or_insert_with(Vec::new).merge(found);
    }

    /// Its requests summed: those it closed with, then those still open in the order first read.
    pub fn total(&self) -> Tokens {
        let mut total = self.tokens.clone();
        for (_, request) in &self.open.requests {
            total.add(request, 1.0);
        }
        total
    }

    /// Gives back the room its lists hold past their ends.
    pub(crate) fn trim(&mut self) {
        self.used.shrink_to_fit();
        self.open.requests.shrink_to_fit();
    }
}

/// A turn that no later record changes, in the room its count needs: a tally holds those of every log at once. It is
/// stored as the [`Turn`] it was, its requests summed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Turn", into = "Turn")]
pub struct ClosedTurn {
    /// When its prompt came.
    pub at: Option<Timestamp>,
    /// Its last record's time.
    pub end: Option<Timestamp>,
    /// What its tool calls' arguments name.
    pub used: Box<[Arc<str>]>,
    /// What the requests it read name; none when it read none.
    pub asked: Option<Box<[Arc<str>]>>,
    /// A notice started it.
    pub notice: bool,
    /// It did more than look.
    pub acted: bool,
    input: u64,
    cache_write: u64,
    cache_read: u64,
    output: u64,
    usd: f64,
    rare: Option<Box<Rare>>,
}

/// What few turns have.
#[derive(Clone, Debug, Default, PartialEq)]
struct Rare {
    named: Vec<Arc<str>>,
    agents: Vec<String>,
    verdicts: Vec<Arc<str>>,
    unpriced: BTreeSet<String>,
}

impl ClosedTurn {
    /// What its prompt names.
    pub fn named(&self) -> &[Arc<str>] {
        self.rare.as_deref().map_or(&[], |rare| &rare.named)
    }

    /// The tool calls that launched its subagents.
    pub fn agents(&self) -> &[String] {
        self.rare.as_deref().map_or(&[], |rare| &rare.agents)
    }

    /// The tasks it gave a verdict on.
    pub fn verdicts(&self) -> &[Arc<str>] {
        self.rare.as_deref().map_or(&[], |rare| &rare.verdicts)
    }

    /// Its requests' tokens.
    pub fn tokens(&self) -> Tokens {
        Tokens {
            input: self.input,
            cache_write: self.cache_write,
            cache_read: self.cache_read,
            output: self.output,
            usd: self.usd,
            unpriced: self
                .rare
                .as_deref()
                .map_or_else(BTreeSet::new, |rare| rare.unpriced.clone()),
        }
    }

    /// Holds the refs it names in `words`, so that turns naming one ref hold its text once.
    pub(crate) fn share(&mut self, words: &mut Words) {
        words.share(&mut self.used);
        words.share(self.asked.as_deref_mut().unwrap_or_default());
        if let Some(rare) = &mut self.rare {
            words.share(&mut rare.named);
            words.share(&mut rare.verdicts);
        }
    }
}

impl From<&Turn> for ClosedTurn {
    fn from(turn: &Turn) -> ClosedTurn {
        let Tokens {
            input,
            cache_write,
            cache_read,
            output,
            usd,
            unpriced,
        } = turn.total();
        let rare = Rare {
            named: turn.named.clone(),
            agents: turn.agents.clone(),
            verdicts: turn.verdicts.clone(),
            unpriced,
        };
        ClosedTurn {
            at: turn.at,
            end: turn.end,
            used: turn.used.as_slice().into(),
            asked: turn.asked.as_deref().map(Box::from),
            notice: turn.notice,
            acted: turn.acted,
            input,
            cache_write,
            cache_read,
            output,
            usd,
            rare: (rare != Rare::default()).then(|| Box::new(rare)),
        }
    }
}

impl From<Turn> for ClosedTurn {
    fn from(turn: Turn) -> ClosedTurn {
        ClosedTurn::from(&turn)
    }
}

impl From<ClosedTurn> for Turn {
    fn from(closed: ClosedTurn) -> Turn {
        let tokens = closed.tokens();
        let rare = closed.rare.map(|rare| *rare).unwrap_or_default();
        Turn {
            at: closed.at,
            end: closed.end,
            named: rare.named,
            used: closed.used.into_vec(),
            notice: closed.notice,
            acted: closed.acted,
            agents: rare.agents,
            asked: closed.asked.map(Vec::from),
            verdicts: rare.verdicts,
            tokens,
            open: Open::default(),
        }
    }
}

/// What a Bash command does in the company.
trait Judges {
    /// The tasks it runs `co verdict` on: a verdict in a message's text or another argument is none.
    fn verdicts(&self) -> Vec<String>;
}

impl Judges for str {
    fn verdicts(&self) -> Vec<String> {
        // `$HOME` stands before a program's folder at most, which `Ran` drops.
        let line = Ran::with_variables(self, "");
        let judging = Ran::all(&line)
            .into_iter()
            .filter(|ran| ran.program == "co" && ran.verb() == Some("verdict"));
        judging
            .filter_map(|ran| ran.args.into_iter().find(|arg| arg.parse::<TaskId>().is_ok()))
            .collect()
    }
}

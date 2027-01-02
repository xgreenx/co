//! One session of claude without a window: its command line, its environment, and the result it prints.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    path::Path,
};

use co_core::{
    Env,
    company::claude_env,
};
use serde::Deserialize;

use crate::tokens::Tokens;

/// The switches that keep the user's own context out of a session's first request, beside `--setting-sources ""`, and the
/// five-minute cache, whose writes cost 1.25 times the input and not twice: a session's turns follow one another at once.
const SWITCHES: [&str; 5] = [
    "CLAUDE_CODE_DISABLE_ATTACHMENTS",
    "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
    "CLAUDE_CODE_DISABLE_CLAUDE_MDS",
    "CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS",
    SHORT_CACHE,
];
/// The switch of the five-minute cache.
const SHORT_CACHE: &str = "FORCE_PROMPT_CACHING_5M";
/// The switch that writes and reads no prompt cache.
const NO_CACHE: &str = "DISABLE_PROMPT_CACHING";

/// A session's whole system prompt.
#[derive(Clone, Copy, Debug)]
pub enum Prompt<'s> {
    /// These words, which stand on the command line, where every process of the machine can read them.
    Words(&'s str),
    /// What the file at this path holds: for a long one, and for one that not everybody may read.
    File(&'s Path),
}

impl<'s> From<&'s str> for Prompt<'s> {
    fn from(words: &'s str) -> Prompt<'s> {
        Prompt::Words(words)
    }
}

/// A session that reads its input from stdin and ends with its answer. It loads no settings, hooks, CLAUDE.md,
/// auto-memory, skills or tool servers but those its flags name, and no conversation of it is kept.
#[derive(Clone, Copy, Debug)]
pub struct Headless<'s> {
    /// The program to run, `Home::claude`.
    pub program: &'s Path,
    /// The model, by its id in a model call.
    pub model: &'s str,
    /// Its whole system prompt.
    pub prompt: Prompt<'s>,
    /// claude's own tools it gets, joined by commas; empty for none.
    pub tools: &'s str,
}

impl Headless<'_> {
    /// Its command line, `flags` last: how it prints, and what this session has besides.
    pub fn argv(&self, flags: &[&str]) -> Vec<String> {
        let program = self.program.display().to_string();
        let (flag, prompt) = match self.prompt {
            Prompt::Words(words) => ("--system-prompt", words.to_owned()),
            Prompt::File(path) => ("--system-prompt-file", path.display().to_string()),
        };
        let own = [
            program.as_str(),
            "-p",
            "--model",
            self.model,
            flag,
            &prompt,
            "--tools",
            self.tools,
            "--setting-sources",
            "",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--no-session-persistence",
        ];
        own.iter()
            .chain(flags)
            .map(|word| (*word).to_owned())
            .collect()
    }

    /// Its environment: the variables of `caller` that `kept` names, and no other, with [`SWITCHES`].
    pub fn env(caller: &Env, kept: &[&str]) -> Env {
        let kept = kept.iter().filter_map(|name| {
            let (name, value) = caller.0.get_key_value(OsStr::new(name))?;
            Some((name.clone(), value.clone()))
        });
        let switches = SWITCHES.map(|name| (name.into(), "1".into()));
        Env(kept.chain(switches).collect())
    }
}

/// The environment of a claude that signs in as the user.
pub trait SignedIn {
    /// With the variables of `[claude.env]` in the company's settings, such as a proxy's. A `~/` at a value's start is
    /// this environment's HOME. A claude that an API key pays for goes without them.
    fn signed_in(self) -> Self;
}

impl SignedIn for Env {
    fn signed_in(mut self) -> Env {
        let home = self.0.get(OsStr::new("HOME")).cloned();
        for (name, value) in claude_env() {
            let value = match value.strip_prefix("~/").zip(home.as_ref()) {
                Some((rest, home)) => Path::new(home).join(rest).into(),
                None => value.into(),
            };
            self.0.insert(name.into(), value);
        }
        self
    }
}

/// The environment of a claude whose prompt no second call reads, so that writing it to the cache would cost for nothing.
pub trait Uncached {
    /// Without the prompt cache.
    fn uncached(self) -> Self;
}

impl Uncached for Env {
    fn uncached(mut self) -> Env {
        self.0.remove(OsStr::new(SHORT_CACHE));
        self.0.insert(NO_CACHE.into(), "1".into());
        self
    }
}

/// What kept claude from an answer, as far as its result tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Nobody is signed in, or the sign-in is refused.
    SignIn,
    /// The model is not there, or not for this account.
    Model,
    /// The session spent all that it may.
    Money,
    /// The account's limit is reached.
    Limit,
    /// The vendor's service failed.
    Service,
    /// Something else.
    Other,
}

/// How claude names the end of a session that spent all that `--max-budget-usd` gives it.
const SPENT: &str = "error_max_budget_usd";
/// How claude names that nobody is signed in: it asked nothing, so no status stands beside it.
const SIGNED_OUT: &str = "no_credential";

/// The result claude prints, whole with `--output-format json` and as the last line of `stream-json`. `A` is the answer
/// in the session's `--json-schema`.
#[derive(Debug, Deserialize)]
pub struct HeadlessEnd<A> {
    /// Whether the session failed; `result` says why.
    #[serde(default)]
    pub is_error: bool,
    /// The kind of its end.
    #[serde(default)]
    subtype: Option<String>,
    /// The HTTP status of the vendor's refusal; none where it refused nothing.
    #[serde(default)]
    api_error_status: Option<u16>,
    /// Claude's own name of the fault.
    #[serde(default)]
    api_error: Option<String>,
    /// The answer's text.
    #[serde(default)]
    pub result: Option<String>,
    /// Why claude ended the session, where that is no answer of the model's: the limit of its money, say.
    #[serde(default)]
    pub errors: Vec<String>,
    /// The answer in its schema.
    #[serde(default = "Option::default")]
    pub structured_output: Option<A>,
    #[serde(default)]
    total_cost_usd: f64,
    /// Every model's requests, a web search's included, where `usage` counts the main loop alone.
    #[serde(rename = "modelUsage", default)]
    models: BTreeMap<String, ModelUsage>,
}

/// One model's requests over a session.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelUsage {
    input_tokens: u64,
    output_tokens: u64,
    cache_read_input_tokens: u64,
    cache_creation_input_tokens: u64,
    #[serde(default)]
    web_search_requests: u64,
}

impl<A> HeadlessEnd<A> {
    /// What kept a session that failed from its answer.
    pub fn fault(&self) -> Fault {
        if self.subtype.as_deref() == Some(SPENT) {
            return Fault::Money;
        }
        match self.api_error_status {
            Some(401 | 403) => Fault::SignIn,
            Some(404) => Fault::Model,
            Some(429) => Fault::Limit,
            Some(500..) => Fault::Service,
            None if self.api_error.as_deref() == Some(SIGNED_OUT) => Fault::SignIn,
            _ => Fault::Other,
        }
    }

    /// Every model's tokens, at the list price claude counted, its web searches' fee included.
    pub fn spent(&self) -> Tokens {
        let used = || self.models.values();
        Tokens {
            usd: self.total_cost_usd,
            ..Tokens::counted(
                used().map(|u| u.input_tokens).sum(),
                used().map(|u| u.cache_creation_input_tokens).sum(),
                used().map(|u| u.cache_read_input_tokens).sum(),
                used().map(|u| u.output_tokens).sum(),
            )
        }
    }

    /// Its web searches.
    pub fn searches(&self) -> u64 {
        self.models
            .values()
            .map(|used| used.web_search_requests)
            .sum()
    }
}

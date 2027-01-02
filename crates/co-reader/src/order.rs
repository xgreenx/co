//! Where a row of a plan would come out otherwise than the owner's words say: one plain call to a model, without a tool and
//! without the prompt cache, which no second call would read.

use std::{
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    company::OWNER,
};
use co_ledger::decisions::Claim;
use co_usage::{
    Headless,
    HeadlessEnd,
    SignedIn as _,
    Tokens,
    Uncached as _,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::session::{
    Bare as _,
    Bounds,
    Given as _,
    ReadError,
    input,
};

/// The call's whole system prompt, the owner's name written `{owner}`.
const PROMPT: &str = include_str!("order.md");
/// The schema of an [`Answer`].
const SCHEMA: &str = include_str!("order.json");
/// How long a call may take.
const DEADLINE: Duration = Duration::from_secs(60);

/// What the model is shown of an order and of the row that builds it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Ordered {
    /// What the owner typed.
    pub words: String,
    /// The whole message, where it holds more: what was pasted or quoted there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What the owner was asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    /// What was recorded that the words settle.
    pub settles: String,
    /// What the row does.
    pub what: String,
    /// What it gives.
    pub gives: String,
}

/// The model's answer.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    findings: Vec<Claim>,
}

/// Calls the model.
pub struct OrderReader<'r> {
    /// What runs `claude`.
    pub runner: &'r dyn CommandRunner,
    /// The program to run, `Home::claude`.
    pub program: PathBuf,
    /// The model, by its id in a model call.
    pub model: &'r str,
    /// The most a call may cost, in dollars at list price.
    pub dollars: f64,
    /// The caller's environment, of which the call keeps its PATH, its home and its user.
    pub env: Env,
    /// The folder it runs in, which it has no tool to read.
    pub folder: PathBuf,
}

impl OrderReader<'_> {
    /// Where the row of `ordered` would come out otherwise than its words, as the model says, and what the call cost.
    pub fn read(&self, ordered: &Ordered) -> Result<(Vec<Claim>, Tokens), ReadError> {
        let dollars = self.dollars.to_string();
        let prompt = PROMPT.replace("{owner}", &OWNER);
        let bounds = Bounds {
            schema: SCHEMA,
            dollars: Some(&dollars),
            looks: None,
            blocks: false,
        };
        let material = input(ordered).map_err(|source| ReadError::Json {
            what: "order",
            source,
        })?;
        let session = Headless {
            program: &self.program,
            model: self.model,
            prompt: prompt.as_str().into(),
            tools: "",
        };
        let argv = session.argv(&[&["--effort", "low"], &bounds.flags()[..]].concat());
        let command = Command::new(argv, DEADLINE)
            .env(self.env.bare().signed_in().uncached())
            .cwd(&self.folder)
            .input(material);
        let done = self.runner.run(&command)?;
        let Ok(ending) = serde_json::from_slice::<HeadlessEnd<Answer>>(&done.stdout)
        else {
            done.checked()?;
            return Err(ReadError::Silent);
        };
        let (Answer { findings }, spent) = ending.given()?;
        Ok((findings, spent))
    }
}

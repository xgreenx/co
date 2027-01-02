//! One plain call to a model, without a tool and without the prompt cache, which no second call would read.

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
use co_usage::{
    Headless,
    HeadlessEnd,
    SignedIn as _,
    Tokens,
    Uncached as _,
};
use serde::{
    Serialize,
    de::DeserializeOwned,
};

use crate::session::{
    Bare as _,
    Bounds,
    Given as _,
    ReadError,
    input,
};

/// How long a call may take.
const DEADLINE: Duration = Duration::from_secs(150);

/// Calls the model once for each thing it is asked.
pub struct PlainCall<'r> {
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

/// What a call asks of everything it is shown.
pub(crate) struct Asks<'a> {
    /// Its whole system prompt, the owner's name written `{owner}`.
    pub(crate) prompt: &'a str,
    /// The schema of its answer.
    pub(crate) schema: &'a str,
    /// What it is shown, in a word.
    pub(crate) what: &'static str,
}

impl PlainCall<'_> {
    /// What the model answers `asks` of `shown`, and what the call cost.
    pub(crate) fn ask<A: DeserializeOwned>(
        &self,
        asks: &Asks<'_>,
        shown: &impl Serialize,
    ) -> Result<(A, Tokens), ReadError> {
        let dollars = self.dollars.to_string();
        let prompt = asks.prompt.replace("{owner}", &OWNER);
        let bounds = Bounds {
            schema: asks.schema,
            dollars: Some(&dollars),
            looks: None,
            blocks: false,
        };
        let material = input(shown).map_err(|source| ReadError::Json {
            what: asks.what,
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
        let Ok(ending) = serde_json::from_slice::<HeadlessEnd<A>>(&done.stdout) else {
            done.checked()?;
            return Err(ReadError::Silent);
        };
        ending.given()
    }
}

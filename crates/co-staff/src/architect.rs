//! An architect that knows nothing of the company but its card: one headless claude that answers one question about a
//! design. It reads one folder, and no history, thread, network or setting of ours.

use std::time::Duration;

use co_core::{
    Command,
    CommandRunner,
    Env,
    Home,
};
use co_usage::{
    Headless,
    SignedIn as _,
};

use crate::{
    agent::{
        AgentError,
        Answer,
        Folders,
        Model,
        READ,
    },
    wake::KEPT,
};

/// One question for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Architect {
    /// The card of its role, its whole system prompt.
    pub card: String,
    /// All that it is told and asked.
    pub text: String,
    /// The folder it reads.
    pub folder: Folders,
    /// How hard it thinks, in claude's word.
    pub effort: String,
    /// The most it may cost, in dollars at list price.
    pub dollars: f64,
    /// How long it has.
    pub within: Duration,
}

impl Architect {
    /// Its answer, run by `runner` for the caller whose home is `home` and whose environment is `parent`.
    pub fn answer(
        &self,
        runner: &dyn CommandRunner,
        home: &Home,
        parent: &Env,
    ) -> Result<Answer, AgentError> {
        let claude = home.claude();
        let session = Headless {
            program: &claude,
            model: Model::Judge.id(),
            prompt: self.card.as_str().into(),
            tools: &READ.join(","),
        };
        let dollars = self.dollars.to_string();
        let argv = session.argv(&[
            "--output-format",
            "json",
            "--effort",
            &self.effort,
            "--max-budget-usd",
            &dollars,
        ]);
        let command = Command::new(argv, self.within)
            .env(Headless::env(parent, &KEPT).signed_in())
            .input(self.text.clone());
        let command = match self.folder.first() {
            Some(folder) => command.cwd(folder),
            None => command,
        };
        Model::Judge.answer(runner, &command)
    }
}

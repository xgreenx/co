//! The judge of a manager's reply to the owner: one headless claude without a tool, which reads the reply and the
//! owner's open items and names each sentence that needs the owner and that no item covers.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use co_core::{Command, CommandRunner, Env, Home, OneLine};
use co_usage::{Headless, SignedIn as _};

use crate::agent::{AgentError, Answer, Model, Spent};
use crate::wake::KEPT;

/// What opens each line that names a sentence.
const ASK: &str = "ASK: ";

/// A reply, and what stands on the owner's list as its turn ends.
#[derive(Clone, Copy, Debug)]
pub struct Judged<'r> {
    /// The reply's own words.
    pub reply: &'r str,
    /// Each open item, its number or id in front.
    pub open: &'r [String],
}

/// What the judge found.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    /// The sentences that need the owner, each word for word from the reply; none where the reply asks nothing new.
    pub asked: Vec<String>,
    /// What the judge spent.
    pub spent: Spent,
}

impl Judged<'_> {
    /// How long the judge may take before the turn ends without it.
    pub const WITHIN: Duration = Duration::from_secs(10);
    /// The judge's whole system prompt.
    pub const SYSTEM: &str = include_str!("judge.md");

    /// The judge's verdict, run by `runner` in the folder `room` for the caller whose home is `home` and whose
    /// environment is `parent`.
    pub fn verdict(
        &self,
        runner: &dyn CommandRunner,
        home: &Home,
        parent: &Env,
        room: &Path,
    ) -> Result<Verdict, AgentError> {
        let claude = home.claude();
        let session = Headless {
            program: &claude,
            model: Model::Opus.id(),
            prompt: Judged::SYSTEM,
            tools: "",
        };
        let command = Command::new(session.argv(&["--output-format", "json"]), Judged::WITHIN)
            .env(Headless::env(parent, &KEPT).signed_in())
            .cwd(room)
            .input(self.input());
        let Answer { text, spent } = Model::Opus.answer(runner, &command)?;
        Ok(Verdict {
            asked: self.asked(&text),
            spent,
        })
    }

    /// What the judge reads.
    fn input(&self) -> String {
        let items = self.open.iter().fold(String::new(), |mut items, item| {
            writeln!(items, "{item}").ok();
            items
        });
        format!("<list>\n{items}</list>\n<reply>\n{}\n</reply>\n", self.reply)
    }

    /// The sentences that `answer` names and that stand in the reply word for word, line breaks aside: words of the
    /// judge's own hold no turn.
    fn asked(&self, answer: &str) -> Vec<String> {
        let reply = self.reply.one_line();
        let named = answer.lines().filter_map(|line| line.strip_prefix(ASK));
        named
            .map(|sentence| sentence.one_line())
            .filter(|sentence| !sentence.is_empty() && reply.contains(sentence.as_str()))
            .collect()
    }
}

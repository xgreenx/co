//! The judge of a manager's reply to the owner: one headless claude without a tool, which reads the reply and the
//! owner's open items and names each sentence that needs the owner and that no item covers.

use std::{
    fmt::Write as _,
    path::Path,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    Home,
    OneLine,
};
use co_usage::{
    Headless,
    SignedIn as _,
};

use crate::{
    agent::{
        AgentError,
        Answer,
        Model,
        Spent,
    },
    wake::KEPT,
};

/// What opens each line that names a sentence.
const ASK: &str = "ASK: ";
/// What opens each line that names a sentence an open item covers; the item's number follows, then `: `.
const ON: &str = "ON ";

/// A reply, and what stands on the owner's list as its turn ends.
#[derive(Clone, Copy, Debug)]
pub struct Judged<'r> {
    /// The reply's own words.
    pub reply: &'r str,
    /// Each open item on a line of its own, its number or id in front.
    pub open: &'r [String],
}

/// What the judge found.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    /// The sentences that need the owner, each word for word from the reply; none where the reply asks nothing new.
    pub asked: Vec<String>,
    /// Those that an open item covers, each behind its number or id.
    pub listed: Vec<(String, String)>,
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
            model: Model::Judge.id(),
            prompt: Judged::SYSTEM.into(),
            tools: "",
        };
        let command =
            Command::new(session.argv(&["--output-format", "json"]), Judged::WITHIN)
                .env(Headless::env(parent, &KEPT).signed_in())
                .cwd(room)
                .input(self.input());
        let Answer { text, spent } = Model::Judge.answer(runner, &command)?;
        Ok(Verdict {
            asked: self.asked(&text),
            listed: self.listed(&text),
            spent,
        })
    }

    /// What the judge reads.
    fn input(&self) -> String {
        let items = self.open.iter().fold(String::new(), |mut items, item| {
            writeln!(items, "{item}").ok();
            items
        });
        format!(
            "<list>\n{items}</list>\n<reply>\n{}\n</reply>\n",
            self.reply
        )
    }

    /// The sentences that `answer` names and that stand in the reply word for word, line breaks aside: words of the
    /// judge's own hold no turn.
    fn asked(&self, answer: &str) -> Vec<String> {
        let named = answer.lines().filter_map(|line| line.strip_prefix(ASK));
        named.filter_map(|sentence| self.said(sentence)).collect()
    }

    /// The sentences that `answer` gives to an open item, each behind what that item has in front.
    fn listed(&self, answer: &str) -> Vec<(String, String)> {
        let named = answer
            .lines()
            .filter_map(|line| line.strip_prefix(ON)?.split_once(": "));
        let open = |item: &str| {
            self.open
                .iter()
                .any(|one| one.split(": ").next() == Some(item))
        };
        named
            .filter(|(item, _)| open(item))
            .filter_map(|(item, sentence)| Some((item.to_owned(), self.said(sentence)?)))
            .collect()
    }

    /// `sentence` on one line; none where the reply does not hold it.
    fn said(&self, sentence: &str) -> Option<String> {
        let sentence = sentence.one_line();
        (!sentence.is_empty() && self.reply.one_line().contains(sentence.as_str()))
            .then_some(sentence)
    }
}

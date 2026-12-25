//! What a forward step is about, and which unread messages it goes on over.

use co_core::daemon::ask;
use co_core::{PullRequestRef, Refusal, TaskId};
use co_messages::envelope::{Message, MessageId, Sender};
use co_messages::messages::tells_hold;
use co_messages::queue::MergeLinesRoute;
use co_store::roster::Directory;
use co_store::task::Tasks as _;

use crate::Company;
use crate::cmd::msg::ANSWER;

/// The pull requests and the plan rows one forward step is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    requests: Vec<PullRequestRef>,
    /// The rows' short names.
    rows: Vec<String>,
    /// The merge lines whose requests it is about too.
    lines: Vec<MessageId>,
    /// The roles whose holders stop it whatever their message names.
    heeds: Vec<&'static str>,
    /// Who holds those roles.
    heeded: Vec<String>,
}

impl About {
    /// A step on `requests`.
    pub fn requests<'a>(requests: impl IntoIterator<Item = &'a PullRequestRef>) -> About {
        About {
            requests: requests.into_iter().cloned().collect(),
            ..About::default()
        }
    }

    /// The same step, on the rows that `named` names too, each by its first word.
    pub fn rows<'a>(mut self, named: impl IntoIterator<Item = &'a String>) -> About {
        let first = named.into_iter().filter_map(|words| words.split_whitespace().next());
        self.rows
            .extend(first.map(|word| word.trim_end_matches('.').to_owned()));
        self
    }

    /// The same step, stopped by each unread message of a holder of `roles`, whatever it names.
    pub fn heeding(mut self, roles: impl IntoIterator<Item = &'static str>) -> About {
        self.heeds.extend(roles);
        self
    }

    /// The same step, on the requests that the merge lines `lines` ask for too.
    pub fn lines(mut self, lines: &[MessageId]) -> About {
        self.lines.extend(lines);
        self
    }

    /// The same step with the requests of its merge lines, the rows that `company`'s tasks hold for its requests, and
    /// who holds the roles it heeds.
    pub(crate) fn whole(mut self, company: &Company<'_>) -> Result<About, Refusal> {
        if !self.lines.is_empty() {
            let lines = ask::<MergeLinesRoute>(company.daemon()?, &self.lines, ANSWER)?;
            self.requests.extend(lines.into_iter().map(|line| line.pr));
        }
        if !self.requests.is_empty() {
            for task in company.reader()?.tasks()?.tasks {
                let rows = self.requests.iter().flat_map(|pr| task.rows_of(pr));
                self.rows.extend(rows.cloned());
            }
        }
        if !self.heeds.is_empty() {
            let staff = Directory::load(company.reader()?)?;
            let holders = self.heeds.iter().flat_map(|role| staff.holders(role));
            self.heeded.extend(holders.map(str::to_owned));
        }
        Ok(self)
    }

    /// Whether the unread `message` stops the step: it names a request or a row of the step's; it names none at all, so
    /// it may be about any; it is the owner's, or of a member the step heeds; or it tells the owner's hold.
    pub fn stopped_by(&self, message: &Message) -> bool {
        let text = &message.text;
        let heeded = match &message.envelope.sender {
            Sender::Owner(_) | Sender::Panel => true,
            Sender::Member(session) => self.heeded.contains(&session.to_string()),
            Sender::Watcher | Sender::Chat(_) => false,
        };
        if heeded || tells_hold(text) {
            return true;
        }
        let words = || text.split(|c: char| !(c.is_alphanumeric() || c == '-'));
        let numbers: Vec<String> = self.requests.iter().map(|pr| pr.number.to_string()).collect();
        let own = words().any(|word| self.rows.iter().chain(&numbers).any(|named| named == word));
        let subjects = text.split(|c: char| !(c.is_alphanumeric() || "-/".contains(c)));
        let mut rows = subjects.filter_map(|word| word.split_once('/'));
        let row = rows.any(|(task, row)| !row.is_empty() && task.parse::<TaskId>().is_ok());
        own || !(row || PullRequestRef::linked(text).next().is_some())
    }
}

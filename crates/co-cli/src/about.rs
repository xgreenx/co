//! What a forward step is about, and which unread messages it goes on over.

use co_core::{
    PullRequestRef,
    Refusal,
    TaskId,
    daemon::ask,
};
use co_messages::{
    envelope::{
        Message,
        MessageId,
        Sender,
    },
    messages::tells_hold,
    queue::MergeLinesRoute,
};
use co_store::{
    roster::{
        Directory,
        Standing,
    },
    task::{
        Of,
        Task,
        Tasks as _,
    },
};

use crate::{
    Company,
    cmd::msg::ANSWER,
};

/// The pull requests and the plan rows one forward step is about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    requests: Vec<PullRequestRef>,
    /// The rows' short names.
    rows: Vec<String>,
    /// The task whose rows the step names.
    task: Option<TaskId>,
    /// Whether the owner's stop that stands lets each row go on that the step is about.
    goes_on: bool,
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
        let first = named
            .into_iter()
            .filter_map(|words| words.split_whitespace().next());
        self.rows
            .extend(first.map(|word| word.trim_end_matches('.').to_owned()));
        self
    }

    /// The same step, its rows those of `task`.
    pub fn within(mut self, task: &TaskId) -> About {
        self.task = Some(task.clone());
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
        self.goes_on = self.lets_go(company)?;
        if !self.requests.is_empty() {
            for task in company.reader()?.tasks()?.tasks {
                let rows = self
                    .requests
                    .iter()
                    .flat_map(|pr| task.rows_of(pr, Of::Any));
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

    /// Whether the owner's stop that stands, as the staff's log has it, lets each row go on that the step names or that
    /// its requests are for. False where no stop stands, and where a row of it is not known.
    fn lets_go(&self, company: &Company<'_>) -> Result<bool, Refusal> {
        let store = company.reader()?;
        let Standing::Held(hold) = Standing::of(&**store) else {
            return Ok(false);
        };
        let tasks = store.tasks()?.tasks;
        let named = match &self.task {
            Some(id) if hold.holds_request(id.as_str(), &self.rows) => {
                let plan = store.plan(id.as_str())?;
                let goes = |task: &Task, name: &String| {
                    let rows = plan.named(&[name]);
                    !rows.is_empty() && rows.iter().all(|row| !hold.stops(task, row))
                };
                let task = tasks.iter().find(|task| task.id == id.as_str());
                task.is_some_and(|task| {
                    !self.rows.is_empty() && self.rows.iter().all(|name| goes(task, name))
                })
            }
            Some(_) => true,
            None => false,
        };
        if !self.rows.is_empty() && !named {
            return Ok(false);
        }
        let goes = |pr: &PullRequestRef| {
            let mut linked = tasks
                .iter()
                .filter(|task| task.prs.contains_key(pr))
                .peekable();
            // One that is linked only now is for the rows that the step names.
            let stops = |task: &Task| {
                hold.stops_reviews(
                    &task.id,
                    task.rows_of(pr, Of::Any),
                    task.outside.contains_key(pr),
                )
            };
            (linked.peek().is_some() || named) && linked.all(|task| !stops(task))
        };
        Ok((named || !self.requests.is_empty()) && self.requests.iter().all(goes))
    }

    /// Whether the unread `message` stops the step: it names a request or a row of the step's; it names none at all, so
    /// it may be about any; it is the owner's, or of a member the step heeds; or it tells the owner's hold, but for
    /// `co`'s own word of a stop that lets the step's rows go on.
    pub fn stopped_by(&self, message: &Message) -> bool {
        let text = &message.text;
        let heeded = match &message.envelope.sender {
            Sender::Owner(_) | Sender::Panel => true,
            Sender::Member(session) => self.heeded.contains(&session.to_string()),
            Sender::Watcher | Sender::Chat(_) => false,
        };
        if heeded {
            return true;
        }
        if tells_hold(text) {
            return !(self.goes_on && message.envelope.sender == Sender::Watcher);
        }
        let words = || text.split(|c: char| !(c.is_alphanumeric() || c == '-'));
        let numbers: Vec<String> = self
            .requests
            .iter()
            .map(|pr| pr.number.to_string())
            .collect();
        let own = words()
            .any(|word| self.rows.iter().chain(&numbers).any(|named| named == word));
        let subjects = text.split(|c: char| !(c.is_alphanumeric() || "-/".contains(c)));
        let mut rows = subjects.filter_map(|word| word.split_once('/'));
        let row =
            rows.any(|(task, row)| !row.is_empty() && task.parse::<TaskId>().is_ok());
        own || !(row || PullRequestRef::linked(text).next().is_some())
    }
}

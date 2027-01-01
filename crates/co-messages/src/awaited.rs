//! The owner's list on the wire: what waits on the owner now. A manager adds an item, writes it anew and takes it off; a
//! pull request's merge, close or approval by the owner takes off the item that names it, and so does a workflow run's
//! approval or end. Beside the items stand the open blockers to the owner, which `co resolve` ends. Every member reads
//! the list, and a manager follows it.

use std::{
    fmt,
    iter,
    ops::Not,
};

use co_core::{
    At,
    PullRequestRef,
    QuestionId,
    Refusal,
    Refuses,
    RunRef,
    Sha,
    TaskId,
    daemon::Route,
    details::{
        Details,
        Draft,
        Say,
    },
};
use co_ledger::decisions::RowName;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    button::{
        Act,
        Mark,
    },
    messages::record::Awaited,
    question::Whom,
};

/// The version of the list's JSON line.
const VERSION: u8 = 1;

/// One item of the owner's list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// Its number, never used twice.
    pub n: u32,
    /// What the owner is asked to do.
    pub what: String,
    /// What the manager recommends.
    pub recommend: Say,
    /// What ends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// When it was added.
    pub since: At,
    /// What the owner needs to decide on it; none on an old item until a manager fills them in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
    /// What its button does; none without a button.
    #[serde(
        default,
        deserialize_with = "Act::known",
        skip_serializing_if = "Option::is_none"
    )]
    pub button: Option<Act>,
    /// When it comes back, where the owner put it off: before that it doesn't wait on the owner. Whoever shows the list
    /// compares it with the time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<At>,
    /// The question of a task it asks, which the owner's answer ends; none for an item alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionId>,
}

impl Item {
    /// What the owner was asked with it: the question, the situation, the choices and the advice.
    pub(crate) fn put(&self) -> String {
        let mut text = self.what.clone();
        if let Some(details) = &self.details {
            text += &format!("\nSituation: {}", details.why);
            for choice in &details.choices {
                text += &format!("\n- {choice}");
            }
        }
        text + &format!("\nAdvised: {}", self.recommend)
    }
}

/// Which blocker: its number counts within its task alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockerRef {
    /// The task it blocks.
    pub task: TaskId,
    /// Its id there, `B1`.
    pub id: String,
}

impl fmt::Display for BlockerRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.task, self.id)
    }
}

/// An open blocker to the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnersBlocker {
    /// Which it is.
    pub blocker: BlockerRef,
    /// What blocks; none for a reader the task's texts do not reach, who gets no recommendation and no details either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<String>,
    /// The answer its asker recommends.
    pub recommend: String,
    /// When it was raised.
    pub since: At,
    /// What the owner needs to decide on it; none on one raised before it had to give them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
}

/// `wait.blockers`: the open blockers to the owner, task by task.
pub struct BlockersRoute;

impl Route for BlockersRoute {
    const NAME: &'static str = "wait.blockers";
    type Ask = ();
    type Answer = Vec<OwnersBlocker>;
    const WRITES: bool = false;
}

/// A number that names no item on the owner's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("no item {0} is on the owner's list; `co wait list` prints it")]
pub struct NotListed(pub u32);

impl Refuses for NotListed {}

/// What the owner reads of an item, after its number, that is off the list.
pub(crate) const GONE: &str =
    "is not on your list any more: it was answered or taken off";
/// What the owner reads of what they answer, once it is not what they opened.
pub(crate) const CHANGED: &str =
    "has changed since you opened it. Close it and open it again";

/// What ends an item by itself. On the wire it is its link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Link {
    /// A pull request: its merge, close or approval by the owner.
    PullRequest(PullRequestRef),
    /// A workflow run: its approval when it waits for one, else its end.
    Run(RunRef),
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Link::PullRequest(pr) => pr.fmt(f),
            Link::Run(run) => run.fmt(f),
        }
    }
}

impl Link {
    fn stands_in(&self, text: &str) -> bool {
        match self {
            Link::PullRequest(pr) => {
                PullRequestRef::linked(text).any(|linked| linked == *pr)
            }
            Link::Run(run) => text.contains(&run.to_string()),
        }
    }
}

impl Item {
    /// The commit of `act`, a step of its button's, where that isn't the button's own.
    pub(crate) fn moved_to(&self, act: &Act) -> Option<Sha> {
        let named = self.button.as_ref().map(Act::head);
        Some(act.head())
            .filter(|head| named != Some(*head))
            .cloned()
    }

    /// Its mark: another one as soon as any part of it is written anew. One that comes back unchanged has the mark it had.
    pub fn mark(&self) -> Result<Mark, serde_json::Error> {
        Mark::of(&Item {
            until: None,
            ..self.clone()
        })
    }

    /// Whether `text` gives an answer that it offers: a choice or what is recommended. Whatever else the owner types
    /// may be a question back, so it leaves the item open.
    pub fn offers(&self, text: &str) -> bool {
        self.chosen(text).is_some()
    }

    /// The answer it offers that `text` gives.
    pub(crate) fn chosen(&self, text: &str) -> Option<&Say> {
        let choices = self.details.iter().flat_map(|details| &details.choices);
        iter::once(&self.recommend)
            .chain(choices.map(|choice| &choice.say))
            .find(|say| say.is_given_by(text))
    }

    /// What it asks, with its link where the text holds none: a decision is found by the pull request it links.
    pub fn named(&self) -> String {
        match self
            .link
            .as_ref()
            .filter(|link| !link.stands_in(&self.what))
        {
            Some(link) => format!("{} {link}", self.what),
            None => self.what.clone(),
        }
    }

    /// Whether it waits on the owner at `now`: one that was put off does once its time has come.
    pub fn waits(&self, now: Timestamp) -> bool {
        self.until.is_none_or(|until| Timestamp::from(until) <= now)
    }
}

/// A button about something else than what ends its item.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the button is about {button}, and the item ends with {}", .item.as_ref().map_or("nothing".to_owned(), Link::to_string))]
pub struct OtherLink {
    /// What the button is about.
    pub button: Link,
    /// What ends the item.
    pub item: Option<Link>,
}

impl Refuses for OtherLink {}

impl Link {
    /// What ends an item once `button`'s act is done: the pull request it merges or approves, or the run it lets go on.
    /// An act that starts or publishes something ends no item by itself.
    pub(crate) fn of(button: &Act) -> Option<Link> {
        match button {
            Act::Merge { pr, .. } | Act::Approve { pr, .. } => {
                Some(Link::PullRequest(pr.clone()))
            }
            Act::ApproveRun { run, .. } => Some(Link::Run(run.clone())),
            Act::Comment { .. }
            | Act::StartWorkflow { .. }
            | Act::Rerun { .. }
            | Act::Cancel { .. }
            | Act::PublishRelease { .. } => None,
        }
    }

    /// Refused when `button` is about something else than `item`, which ends its item.
    pub(crate) fn fits(item: Option<&Link>, button: &Act) -> Result<(), OtherLink> {
        match Link::of(button) {
            Some(button) if Some(&button) != item => Err(OtherLink {
                button,
                item: item.cloned(),
            }),
            _ => Ok(()),
        }
    }
}

impl Awaited {
    /// What ends it, as a link.
    pub fn ends(&self) -> Option<Link> {
        match (&self.link, &self.run) {
            (Some(pr), _) => Some(Link::PullRequest(pr.clone())),
            (None, Some(run)) => Some(Link::Run(run.link.clone())),
            (None, None) => None,
        }
    }

    /// The pull requests that it merges or asks about, each once: what its button is about and what ends it, then those
    /// that its words or the owner's part in it link. One that only its reasons link is none of them.
    pub fn requests(&self) -> Vec<PullRequestRef> {
        let own = self.button.as_ref().and_then(Act::pr).into_iter();
        let own = own.chain(&self.link).cloned();
        let acts = self.details.iter().flat_map(|details| &details.act);
        let words = [&self.what].into_iter().chain(acts);
        let linked = words.flat_map(|text| PullRequestRef::linked(text));
        let mut requests = Vec::new();
        for pr in own.chain(linked) {
            if !requests.contains(&pr) {
                requests.push(pr);
            }
        }
        requests
    }
}

/// The owner's list as one JSON line: its version, then its items in the order added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// The line's version.
    pub v: u8,
    /// The items.
    pub items: Vec<Item>,
    /// The open blockers to the owner.
    #[serde(default)]
    pub blockers: Vec<OwnersBlocker>,
}

impl Line {
    /// The line of `items` and `blockers`.
    pub fn of(items: Vec<Item>, blockers: Vec<OwnersBlocker>) -> Line {
        Line {
            v: VERSION,
            items,
            blockers,
        }
    }

    /// The line, its newline included.
    pub fn to_json(&self) -> Result<String, Refusal> {
        let line = serde_json::to_string(self)
            .map_err(|e| Refusal::new(format!("the list does not write as JSON: {e}")))?;
        Ok(line + "\n")
    }
}

/// `wait.add`: a manager puts an item on the owner's list; the daemon refuses anyone else.
pub struct AddRoute;

impl Route for AddRoute {
    const NAME: &'static str = "wait.add";
    type Ask = Add;
    type Answer = Item;
}

/// An item to add.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Add {
    /// What the owner is asked to do, in one line.
    pub what: String,
    /// What the manager recommends.
    pub recommend: Say,
    /// What ends it.
    pub link: Option<Link>,
    /// What the owner needs to decide on it. A `co` older than the details sends none, and the daemon names them all as
    /// missing.
    #[serde(default)]
    pub details: Draft,
    /// The row of its task that it belongs to; none for an item of no task, and of a task without open rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<RowName>,
    /// What its button does; none for an item without one. A daemon older than buttons refuses an item with one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<Act>,
    /// The open items that the manager read and that ask something else.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlike: Vec<u32>,
}

/// `wait.join`: a member who would ask what an item on the owner's list asks already hears that item's answer too.
pub struct JoinRoute;

impl Route for JoinRoute {
    const NAME: &'static str = "wait.join";
    type Ask = Join;
    type Answer = Item;
}

/// Whom an item's answer goes to beside those it names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Join {
    /// The item's number.
    pub n: u32,
    /// Who hears it beside the caller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub others: Option<Others>,
}

/// Members whom a member of a task names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Others {
    /// The task whose roles and rows they are named by.
    pub task: TaskId,
    /// The members.
    pub whom: Vec<Whom>,
}

/// `wait.edit`: a manager writes an item on the owner's list anew, whichever manager added it.
pub struct EditRoute;

impl Route for EditRoute {
    const NAME: &'static str = "wait.edit";
    type Ask = Edit;
    type Answer = Item;
}

/// What changes on an item; what is none stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    /// The item's number.
    pub n: u32,
    /// What the owner is asked to do, in one line.
    pub what: Option<String>,
    /// What the manager recommends.
    pub recommend: Option<Say>,
    /// What the owner needs to decide on it.
    pub details: Draft,
    /// The row of the task it goes to; none where the task stays, for none, and for a task without open rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<RowName>,
    /// What its button does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<Act>,
    /// Whether it loses its button. A daemon older than this field refuses an edit that asks for it.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub no_button: bool,
}

/// `wait.done`: a manager takes the item with this number off the owner's list, whichever manager added it.
pub struct DoneRoute;

impl Route for DoneRoute {
    const NAME: &'static str = "wait.done";
    type Ask = u32;
    type Answer = Item;
}

/// An item as it was put to the owner, on the list still or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Put {
    /// Its number.
    pub n: u32,
    /// The task that it belongs to; none for one of the whole company.
    pub task: Option<TaskId>,
    /// Its question, the situation, the choices and what was advised.
    pub text: String,
}

/// `wait.put`: an item as it was put to the owner, for a manager who records the answer.
pub struct PutRoute;

impl Route for PutRoute {
    const NAME: &'static str = "wait.put";
    type Ask = u32;
    type Answer = Put;
    const WRITES: bool = false;
}

/// `wait.list`: the owner's list, for any member.
pub struct ListRoute;

impl Route for ListRoute {
    const NAME: &'static str = "wait.list";
    type Ask = ();
    type Answer = Vec<Item>;
    const WRITES: bool = false;
}

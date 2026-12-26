//! Which open items of the owner's list may ask what a new one asks: before it is added, its asker says of each that it
//! asks the same, and hears that item's answer, or that it is another question.

use std::fmt;

use co_core::{
    At,
    PullRequestRef,
    Refuses,
    TaskId,
    company::OWNER,
};
use co_ledger::Terms;

use crate::{
    awaited::Link,
    messages::{
        mailroom::Mailroom,
        record::Awaited,
    },
};

/// What an item asks about.
struct Subject {
    /// What ends it, and each pull request its line links.
    links: Vec<Link>,
    words: Terms,
}

impl Subject {
    fn of(item: &Awaited) -> Subject {
        let linked = PullRequestRef::linked(&item.what).map(Link::PullRequest);
        Subject {
            links: linked.chain(item.ends()).collect(),
            words: Terms::of(&item.what),
        }
    }

    /// Whether both may ask the same: about one pull request or run where both name any, else in mostly the same words.
    /// One task says nothing of it: an epic has many questions open at a time.
    fn is_like(&self, other: &Subject) -> bool {
        if !self.links.is_empty() && !other.links.is_empty() {
            return self.links.iter().any(|link| other.links.contains(link));
        }
        self.words.mostly(&other.words)
    }
}

/// An open item that may ask the same.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Standing {
    n: u32,
    what: String,
    task: Option<TaskId>,
    since: At,
}

/// Items on the owner's list that may ask what a new one asks, of which its asker said nothing.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) struct StandsAlready(Vec<Standing>);

impl Refuses for StandsAlready {}

impl fmt::Display for StandsAlready {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "nothing is added yet: {OWNER}'s list holds what may ask the same."
        )?;
        for Standing {
            n,
            what,
            task,
            since,
        } in &self.0
        {
            write!(f, "\n{n}. {what} (")?;
            if let Some(task) = task {
                write!(f, "{task}, ")?;
            }
            write!(f, "since {since})")?;
        }
        write!(
            f,
            "\nSend it again with `--same-as <n>` where one asks the same: nothing is added, and its answer goes to you \
             too. Where yours is another question, add `--unlike <n>` for each."
        )
    }
}

impl Mailroom {
    /// Refused while an item on the owner's list may ask what `new` asks and is none of `unlike`, which its asker read.
    pub(crate) fn asked_once(
        &self,
        new: &Awaited,
        unlike: &[u32],
    ) -> Result<(), StandsAlready> {
        let subject = Subject::of(new);
        let alike: Vec<Standing> = self
            .awaited_items()
            .filter(|item| {
                !unlike.contains(&item.n) && subject.is_like(&Subject::of(item))
            })
            .map(|item| Standing {
                n: item.n,
                what: item.what.clone(),
                task: item
                    .details
                    .as_ref()
                    .and_then(|details| details.task.clone()),
                since: item.at,
            })
            .collect();
        match alike.is_empty() {
            true => Ok(()),
            false => Err(StandsAlready(alike)),
        }
    }
}

//! What the daemon writes down of an act on GitHub that a manager orders by a command: before its start, and what
//! became of it.

use co_core::{
    Refusal,
    Refuses,
    RunRef,
    daemon::Route,
};
use co_github::{
    Act,
    Before,
    Seen,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    messages::{
        mailroom::{
            Mailroom,
            MailroomError,
        },
        record::{
            MessageId,
            OrderEnded,
            OrderStarted,
            Record,
        },
    },
    send::Sending,
};

/// What a manager orders of a workflow run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnRun {
    /// Run it once more after it ended.
    Again,
    /// End it while it runs.
    Stop,
}

/// A manager's order on a run: the run by its link, or the one the message it answers names, never two that differ.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunOrder {
    /// What to do.
    pub does: OnRun,
    /// The run, where the order names it.
    pub run: Option<RunRef>,
    /// The message that asked for it, where the order answers one.
    pub re: Option<MessageId>,
}

/// `order.run`: a manager has a run started again or stopped, and reads what GitHub showed of it.
pub struct RunOrderRoute;

impl Route for RunOrderRoute {
    const NAME: &'static str = "order.run";
    type Ask = RunOrder;
    type Answer = Seen;
}

/// Why an order was not written down.
#[derive(Debug, Error)]
pub enum NotOrdered {
    /// Another order on the same page has no end yet.
    #[error("order {n} on {page} has no end yet")]
    Busy {
        /// Its number.
        n: u32,
        /// The page both act on.
        page: String,
    },
    /// The start was not written down.
    #[error("the order did not log: {0}")]
    Unlogged(#[from] MailroomError),
}

impl Refuses for NotOrdered {}

impl Sending {
    /// Writes down `act`, which manager `by` orders from what stood `before` on GitHub, and gives its number. Refused,
    /// with nothing written, while another order on the same page has no end.
    pub fn starts_order(
        &self,
        by: &str,
        act: Act,
        before: Before,
        re: Option<MessageId>,
    ) -> Result<u32, NotOrdered> {
        let at = self.clock.now().into();
        let page = act.page();
        let staged = |mailroom: &Mailroom| {
            let same = |open: &&OrderStarted| {
                open.act.as_ref().is_some_and(|open| open.page() == page)
            };
            if let Some(open) = mailroom.open_orders().find(same) {
                return Err(NotOrdered::Busy {
                    n: open.n,
                    page: page.clone(),
                });
            }
            let n = mailroom.next_order();
            let start = OrderStarted {
                n,
                by: by.to_owned(),
                act: Some(act.clone()),
                before: before.clone(),
                at,
                re,
            };
            Ok((vec![Record::OrderStarted(start)], n))
        };
        self.room
            .append(staged, |_, n| n)
            .map_err(|e| e.or(NotOrdered::Unlogged))
    }

    /// Writes down what GitHub showed of order `n`, which ends it; nothing where another reader ended it first.
    pub fn order_ended(&self, n: u32, seen: Seen) -> Result<(), Refusal> {
        let ended = OrderEnded {
            n,
            at: self.clock.now().into(),
            seen: self.secrets.without_secrets(seen),
        };
        let staged = |mailroom: &Mailroom| {
            let open = mailroom.open_orders().any(|order| order.n == n);
            let records = if open {
                vec![Record::OrderEnded(ended.clone())]
            } else {
                Vec::new()
            };
            Ok::<_, Refusal>((records, ()))
        };
        self.room.append(staged, |_, ()| ()).map_err(|e| {
            e.or(|e| Refusal::new(format!("the end of order {n} did not log: {e}")))
        })
    }
}

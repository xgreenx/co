//! What a member that comes to rest left with nobody: a question that holds no reader, and a row it began that nothing
//! moves on.

use std::collections::BTreeSet;
use std::fmt;

use co_core::daemon::Route;
use co_core::{At, TaskId};
use co_messages::messages::record::MessageId;
use co_store::Label;
use co_store::roster::{Member, Roster};

use crate::company::{Company, CompanyError};
use crate::free::FreeRow;

/// `turn.rest`: what the caller, whose turn ends, left with nobody; none where there is nothing to say.
pub struct RestRoute;

impl Route for RestRoute {
    const NAME: &'static str = "turn.rest";
    type Ask = ();
    type Answer = Option<String>;
}

/// A message that asks its readers something and holds none of them to an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unheld {
    /// The message.
    pub id: MessageId,
    /// The name of the one it asks.
    pub to: String,
}

/// What a member that comes to rest left with nobody.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtRest {
    /// Its last message, where that asks somebody who is not held to it.
    pub unheld: Option<Unheld>,
    /// The rows it began that nothing moves on.
    pub rows: Vec<FreeRow>,
}

impl AtRest {
    /// Whether it left nothing.
    pub fn is_empty(&self) -> bool {
        self.unheld.is_none() && self.rows.is_empty()
    }
}

impl fmt::Display for AtRest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(Unheld { id, to }) = &self.unheld {
            writeln!(
                f,
                "{id} asks {to} something, and nothing holds them to it. If you wait for it, send it again as an ask: \
                 `co msg send {to} --body-file -`."
            )?;
        }
        for FreeRow { task, row } in &self.rows {
            let label = Label::from(row.label.as_str());
            writeln!(
                f,
                "{task} {}, which you took, has no open request, no run and nothing it waits for: {}. Go on with it, or \
                 say what holds it: send that as an ask, or let the row go with `co leave {task}/{} \"<question>\"`.",
                row.id(),
                label.name,
                row.id()
            )?;
        }
        f.write_str("If neither fits, or a command of yours still works on it, end your turn: it ends then.")
    }
}

impl Company<'_> {
    /// The rows `member` took that it can work on now and that nothing moves on: none with an open request or a wait,
    /// none of the tasks `moved`, which something else moves on, and none taken before it sent, at `asked`, the last
    /// ask that somebody owes it an answer to.
    pub fn standing_still(
        &self,
        member: &Member,
        roster: &Roster,
        moved: &BTreeSet<TaskId>,
        asked: Option<At>,
    ) -> Result<Vec<FreeRow>, CompanyError> {
        let board = self.board(roster)?;
        let mut rows = board.to_start(member);
        rows.retain(|begun| {
            let take = board.take(begun).filter(|take| take.name == member.name);
            take.is_some_and(|take| asked.is_none_or(|asked| asked < take.at))
                && !moved.iter().any(|task| task.as_str() == begun.task)
        });
        Ok(rows)
    }
}

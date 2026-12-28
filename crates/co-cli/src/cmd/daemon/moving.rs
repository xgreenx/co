//! What moves a member's rows on beside its own work, for the answers a turn's end asks for.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::Refusal;
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    messages::room::Room,
    question::About,
};
use co_review::at_rest::{
    Moves,
    MovesRoute,
};
use co_store::{
    roster::Member,
    store::Store,
};

use super::own_runs::OwnRuns;

/// The members' runs, messages and questions.
#[derive(Clone)]
pub struct Moving {
    /// The messages and the questions.
    pub room: Arc<Room>,
    /// The members' runs.
    pub runs: Arc<OwnRuns>,
}

impl Moving {
    /// What moves the rows of `member` on: its runs that wait or go on, the questions it asked and nobody ended, and its
    /// asks that somebody owes it an answer to.
    pub fn of(&self, member: &Member) -> Result<Moves, Refusal> {
        let mut moves = Moves {
            work: self.runs.queued(member)?,
            asks: BTreeSet::new(),
        };
        self.room.read(|mailroom| {
            let open = mailroom.questions().open().map(|open| &open.question);
            let asked = open.filter(|question| question.asker == member.session);
            moves.work.extend(asked.map(|question| {
                let About { task, row } = question.about.clone();
                (task, row.map(String::from))
            }));
            moves.asks = mailroom.awaits(&member.session);
        });
        Ok(moves)
    }
}

/// What moves the rows of the member that asks on; nothing for who is none.
pub struct OwnMoves {
    /// The roster.
    pub store: Arc<Store>,
    /// What moves the members' rows on.
    pub moving: Moving,
}

impl Answer<MovesRoute> for OwnMoves {
    fn answer(&self, asking: &Asking, (): ()) -> Result<Moves, Refusal> {
        let roster = self.store.reading().roster()?;
        let member = roster.by_session(asking.member.as_str());
        member.map_or_else(|| Ok(Moves::default()), |member| self.moving.of(member))
    }
}

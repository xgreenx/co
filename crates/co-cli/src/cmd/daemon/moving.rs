//! What moves a member's rows on beside its own work, for the answers a turn's end asks for and for who hands a row out.

use std::{
    slice,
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
use co_review::{
    at_rest::{
        EachMoves,
        EachMovesRoute,
        Moves,
        MovesRoute,
        OpenQuestion,
    },
    holds::TellsMoves,
};
use co_store::{
    roster::Member,
    store::{
        ReadStore,
        Store,
    },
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
        Ok(self.each(slice::from_ref(member))?.of(member))
    }

    /// The same of each of `members`.
    pub fn each(&self, members: &[Member]) -> Result<EachMoves, Refusal> {
        let mut runs = self.runs.queued()?;
        let each = self.room.read(|mailroom| {
            let moves = |member: &Member| {
                let open = mailroom.questions().open().map(|open| &open.question);
                let asked = open.filter(|question| question.asker == member.session);
                let runs = runs.remove(&member.name).unwrap_or_default();
                let questions = asked.map(|question| {
                    let About { task, row } = question.about.clone();
                    OpenQuestion {
                        task,
                        row: row.map(String::from),
                        at: question.at,
                    }
                });
                let questions = questions.collect();
                let asks = mailroom.awaits(&member.session);
                (
                    member.session.clone(),
                    Moves {
                        runs,
                        questions,
                        asks,
                    },
                )
            };
            members.iter().map(moves).collect()
        });
        Ok(EachMoves(each))
    }
}

/// What moves the rows of the standing members on, as the daemon reads it itself.
pub struct RoomMoves<'r> {
    /// Its roster names the members.
    pub store: &'r ReadStore,
    /// What moves the members' rows on.
    pub moving: &'r Moving,
}

impl TellsMoves for RoomMoves<'_> {
    fn moves(&self) -> EachMoves {
        let roster = self.store.roster().map_err(Refusal::from);
        roster
            .and_then(|roster| self.moving.each(roster.members()))
            .inspect_err(|error| tracing::warn!(%error, "co daemon: whose rows wait for an answer or a run did not read"))
            .unwrap_or_default()
    }
}

/// What moves rows on, for a member that asks: its own, nothing for who is none, or those of each member.
#[derive(Clone)]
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

impl Answer<EachMovesRoute> for OwnMoves {
    fn answer(&self, _: &Asking, (): ()) -> Result<EachMoves, Refusal> {
        self.moving.each(self.store.reading().roster()?.members())
    }
}

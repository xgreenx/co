//! What moves a member's rows on beside its own work, for the answers a turn's end asks for.

use std::sync::Arc;

use co_core::Refusal;
use co_messages::messages::room::Room;
use co_review::at_rest::Moves;
use co_store::roster::Member;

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
    /// last ask that somebody owes it an answer to.
    pub fn of(&self, member: &Member) -> Result<Moves, Refusal> {
        let runs = self.runs.queued(member)?;
        let mut moves = Moves {
            any: runs.contains(&None),
            tasks: runs.into_iter().flatten().collect(),
            asked: None,
        };
        self.room.read(|mailroom| {
            let open = mailroom.questions().open().map(|open| &open.question);
            let asked = open.filter(|question| question.asker == member.session);
            moves
                .tasks
                .extend(asked.map(|question| question.about.task.clone()));
            moves.asked = mailroom.awaits(&member.session);
        });
        Ok(moves)
    }
}

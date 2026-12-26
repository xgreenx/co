//! How a member stands now: at work or at rest, with its look, its hold and its last end. Whoever offers a row, gives a
//! look or tells of a next piece asks here.

use std::collections::BTreeMap;

use co_store::{
    order::Subtask,
    roster::{
        Member,
        Roster,
    },
    store::ReadStore,
};

use crate::{
    allowance::InWork,
    at_work::AtRest,
    beside::SmallRows,
    company::{
        Company,
        CompanyError,
    },
    fresh::EndedRow,
    last_row::{
        Board,
        Open,
        Turn,
    },
};

/// How one member stands, by the tasks, the plans and the staff log alone: whether its session runs is told elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stand {
    /// What it has in work, nothing that the owner's hold stops.
    pub in_work: InWork,
    /// Whether a row of its own can be worked on now.
    starts: bool,
    /// The last look that it has.
    pub look: Option<Subtask>,
    /// The row it ended last, where it begins an empty conversation before anything new.
    pub ended: Option<EndedRow>,
    /// Why it is free, as far as it is.
    pub rest: AtRest,
}

impl Stand {
    /// Whether it has a row to work on now, of whatever task, or a last look.
    pub fn at_work(&self) -> bool {
        self.starts || self.look.is_some()
    }

    /// Whether it can get something new: nothing in work, and no empty conversation to begin first.
    pub fn at_rest(&self) -> bool {
        !self.at_work() && self.ended.is_none()
    }
}

impl Board<'_> {
    /// How `member` stands on it, whose last end a caller that needs it adds.
    pub(crate) fn stand(&self, member: &Member) -> Stand {
        Stand {
            in_work: self.in_work(member),
            starts: self.starts(member),
            look: self.look_of(member),
            ended: None,
            rest: self.at_rest(member),
        }
    }
}

/// How the members stand, all by one read of the plans.
pub struct MembersNow<'c> {
    /// Each by its session.
    pub stands: BTreeMap<String, Stand>,
    /// Whose turn it is to hear of a free row first: the least of them.
    pub turns: BTreeMap<String, Turn>,
    /// What goes beside a free row for each.
    pub small: SmallRows<'c>,
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The open tasks as the store has them, and how those of `members` stand on them, each by its session.
    pub(crate) fn members_on_board<'r>(
        &self,
        roster: &'r Roster,
        members: &[Member],
    ) -> Result<(Board<'r>, BTreeMap<String, Stand>), CompanyError> {
        let open = Open::of(self.store.as_ref())?;
        let fresh = self.fresh_start(roster, None);
        let mut ended = fresh.ended_in(open.tasks());
        let mut board = self.board_with(roster, open)?;
        // Its memory is needed for a row that the owner's hold stops, too.
        board.without_hold(|past| {
            ended.retain(|session, _| !fresh.keeps_memory(past, session, false));
        });
        let stands = members.iter().map(|member| {
            let stand = Stand {
                ended: ended.remove(&member.session),
                ..board.stand(member)
            };
            (member.session.clone(), stand)
        });
        let stands = stands.collect();
        Ok((board, stands))
    }

    /// How each member of `roster` stands.
    pub fn members_now<'c>(
        &'c self,
        roster: &'c Roster,
    ) -> Result<MembersNow<'c>, CompanyError> {
        let (board, stands) = self.members_on_board(roster, roster.members())?;
        Ok(MembersNow {
            stands,
            turns: board.turns(roster),
            small: SmallRows {
                store: self.store.as_ref(),
                routing: &self.config.routing,
                limits: self.build.limits()?,
                board,
            },
        })
    }
}

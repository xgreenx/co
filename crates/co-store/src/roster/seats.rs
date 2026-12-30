//! Who was given which seat of a review or of a design, as the staff log tells it.

use std::{
    collections::BTreeMap,
    mem,
};

use co_core::{
    At,
    ChangeName,
    Group,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Change,
    Roster,
};
use crate::{
    action::{
        Act,
        Action,
    },
    order::Subtask,
};

/// A member has a seat. The daemon alone writes it: at a take, where it gives the seat without one, and once more where its
/// reader goes on with it in another conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assigned {
    /// When.
    pub at: At,
    /// What the member does there.
    pub action: Action,
    /// The member's session, or the manager's role.
    pub session: String,
    /// The roles that fill the seat.
    pub group: Group,
}

/// A member has a seat no more, and no log of a task tells it. The daemon alone writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Released {
    /// When.
    pub at: At,
    /// What the member did there.
    pub action: Action,
    /// The member's session, or the manager's role.
    pub session: String,
    /// The roles that fill the seat.
    pub group: Group,
    /// Why.
    pub why: Why,
}

/// Why a member has a seat no more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// The member gave it back.
    GivenBack,
    /// Its time passed without a verdict.
    Late,
    /// Nobody is called there now: the request is a draft or held, or the member is off or may not fill it any more.
    TakenBack,
    /// A reason that this version does not know.
    #[serde(other)]
    Other,
}

impl From<Assigned> for Change {
    fn from(assigned: Assigned) -> Change {
        Change::Assigned(assigned)
    }
}

impl From<Released> for Change {
    fn from(released: Released) -> Change {
        Change::Released(released)
    }
}

/// What a seat is of. A word on the decision about a change is given from the seat of its review.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SeatOf {
    /// A change.
    Change(ChangeName),
    /// The design of a row.
    Design(Subtask),
}

impl SeatOf {
    /// That of `act`; none for an act without a seat.
    pub fn act(act: &Act) -> Option<SeatOf> {
        match act {
            Act::Review { change, .. } | Act::Cover(change) => {
                Some(SeatOf::Change(change.clone()))
            }
            Act::Draft { row, .. } => Some(SeatOf::Design(row.clone())),
            Act::Work(_)
            | Act::Agree(_)
            | Act::Look(_)
            | Act::Research(_)
            | Act::Other { .. } => None,
        }
    }
}

/// A seat as its lines leave it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Given {
    pub(crate) action: Action,
    pub(crate) session: String,
    /// Each time that it was assigned to that member, without a release between them.
    pub(crate) at: Vec<At>,
}

/// The seats that the log gave, those that a task's log ended since among them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Seats {
    /// The last member of each.
    given: BTreeMap<(SeatOf, Group), Given>,
    /// The last release of each from each member. The seat may stand here under another name too: a change has its number before a
    /// request shows it.
    released: BTreeMap<(SeatOf, Group, String), At>,
}

impl Seats {
    pub(crate) fn assign(&mut self, assigned: Assigned) {
        let Assigned {
            at,
            action,
            session,
            group,
        } = assigned;
        let Some(of) = SeatOf::act(&action.act) else {
            return;
        };
        let given = self.given.entry((of, group)).or_insert_with(|| Given {
            action: action.clone(),
            session: session.clone(),
            at: Vec::new(),
        });
        if given.session != session {
            given.at.clear();
        }
        given.at.push(at);
        given.action = action;
        given.session = session;
    }

    pub(crate) fn release(&mut self, released: Released) {
        let Released {
            at,
            action,
            session,
            group,
            why: _,
        } = released;
        let Some(of) = SeatOf::act(&action.act) else {
            return;
        };
        let seat = (of, group);
        if self
            .given
            .get(&seat)
            .is_some_and(|given| given.session == session)
        {
            self.given.remove(&seat);
        }
        let (of, group) = seat;
        self.released.insert((of, group, session), at);
    }

    /// Each with its group, once under the name that `shown` gives what it is of.
    pub(crate) fn under<E>(
        &self,
        mut shown: impl FnMut(&Action) -> Result<Action, E>,
    ) -> Result<Vec<(Group, Given)>, E> {
        let mut seats: BTreeMap<(Option<SeatOf>, Group), Given> = BTreeMap::new();
        for ((_, group), given) in &self.given {
            let mut given = Given {
                action: shown(&given.action)?,
                ..given.clone()
            };
            let of = SeatOf::act(&given.action.act);
            let from = of
                .clone()
                .map(|of| (of, group.clone(), given.session.clone()));
            if let Some(at) = from.and_then(|from| self.released.get(&from)) {
                // Who takes it again at the moment of the release has it.
                given.at.retain(|given| given >= at);
            }
            let key = (of, group.clone());
            let Some(other) = seats.get_mut(&key) else {
                seats.insert(key, given);
                continue;
            };
            if other.session == given.session {
                other.at.append(&mut given.at);
                other.at.sort();
            } else if other.at.last() < given.at.last() {
                _ = mem::replace(other, given);
            }
        }
        let seats = seats.into_iter().filter(|(_, given)| !given.at.is_empty());
        Ok(seats.map(|((_, group), given)| (group, given)).collect())
    }
}

impl Roster {
    /// The seats that this log gave to somebody.
    pub(crate) fn seats(&self) -> &Seats {
        &self.seats
    }
}

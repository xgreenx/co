//! The members of a company's staff, now and before, against whom the members its settings name are checked.

use std::collections::BTreeSet;

use co_store::roster::Roster;
use co_store::store::Store;
use co_store::task::Tasks;

use crate::Company;

/// The names of a company's staff.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum StaffRoll {
    /// No company's staff is at hand, as beside a checkout alone.
    #[default]
    Unread,
    /// The names on the staff, and those of the members who left it.
    Known {
        /// On the staff now.
        now: BTreeSet<String>,
        /// Left it, and not hired again under that name.
        left: BTreeSet<String>,
    },
}

impl From<&Roster> for StaffRoll {
    fn from(roster: &Roster) -> StaffRoll {
        let now: BTreeSet<String> = roster.members().iter().map(|member| member.name.clone()).collect();
        let left = roster
            .former()
            .map(|(_, name)| name.to_owned())
            .filter(|name| !now.contains(name))
            .collect();
        StaffRoll::Known { now, left }
    }
}

impl StaffRoll {
    /// The staff of `store`; none, logged, where it does not read.
    pub fn of(store: &(impl Tasks + ?Sized)) -> StaffRoll {
        match Roster::of(store) {
            Ok(roster) => StaffRoll::from(&roster),
            Err(error) => {
                tracing::warn!(%error, "co settings: the staff did not read; its members are not asked");
                StaffRoll::Unread
            }
        }
    }

    /// The staff of the company `place` works for; none outside a company.
    pub(crate) fn of_place(place: &Company<'_>) -> StaffRoll {
        match place.reader() {
            Ok(store) => StaffRoll::of(&**store),
            Err(_) => StaffRoll::Unread,
        }
    }
}

/// What gives the staff as it stands at each check.
pub trait RollCall: Send + Sync {
    /// The staff now.
    fn roll(&self) -> StaffRoll;
}

impl RollCall for Store {
    fn roll(&self) -> StaffRoll {
        StaffRoll::of(self)
    }
}

impl RollCall for StaffRoll {
    fn roll(&self) -> StaffRoll {
        self.clone()
    }
}

//! The members of a company's staff, now and before, against whom the members its settings name are checked.

use std::collections::BTreeSet;

use co_core::Build;

use co_store::{
    roster::Roster,
    store::Store,
    task::Tasks,
};

use super::expected::{
    Expected,
    FILE,
};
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
        let now: BTreeSet<String> = roster
            .members()
            .iter()
            .map(|member| member.name.clone())
            .collect();
        let left = roster
            .former()
            .map(|(_, name)| name.to_owned())
            .filter(|name| !now.contains(name))
            .collect();
        StaffRoll::Known { now, left }
    }
}

impl StaffRoll {
    /// The staff of `store`; none, logged, where it does not read, and none where nobody was ever on it, as in a clone
    /// that tries a version.
    pub fn of(store: &(impl Tasks + ?Sized)) -> StaffRoll {
        match Roster::of(store) {
            Ok(roster)
                if roster.members().is_empty() && roster.former().next().is_none() =>
            {
                StaffRoll::Unread
            }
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

impl StaffRoll {
    /// Each line of `build/limits.toml`, and of the `[[limits]]` of `expected`, that names somebody who neither is on
    /// the staff nor left it, each logged; none where the staff is unread. It is told, and refuses nothing.
    pub(crate) fn strangers(
        &self,
        build: &Build,
        expected: Option<&Expected>,
    ) -> Option<Vec<String>> {
        let StaffRoll::Known { now, left } = self else {
            return None;
        };
        let known = |name: &str| now.contains(name) || left.contains(name);
        // A `limits.toml` that does not read is told where the tables are.
        let limits = build
            .limits()
            .map(|limits| limits.limits)
            .unwrap_or_default();
        let limited: Vec<String> = limits
            .iter()
            .map(|limit| limit.member.as_str())
            .filter(|name| !known(name))
            .map(|name| format!("build/limits.toml: {name} is no member of the staff"))
            .collect();
        let named = expected.map(Expected::members).unwrap_or_default();
        let cases = named.into_iter().filter(|name| !known(name)).map(|name| {
            format!("build/{FILE}: [[limits]] names {name}, no member of the staff")
        });
        let strangers: Vec<String> = limited.into_iter().chain(cases).collect();
        for stranger in &strangers {
            tracing::warn!(%stranger, "co settings: the settings name somebody the staff lacks");
        }
        Some(strangers)
    }
}

/// The staff of the company a place works for, read once asked.
pub struct OfPlace<'p, 'c>(pub &'p Company<'c>);

impl RollCall for OfPlace<'_, '_> {
    fn roll(&self) -> StaffRoll {
        StaffRoll::of_place(self.0)
    }
}

/// What gives the staff as it stands at each check.
pub trait RollCall {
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

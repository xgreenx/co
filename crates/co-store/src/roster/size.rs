//! `sizes.toml`: the sizes of the company, each with how many members of every role take work, and which members those are.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    At,
    Build,
    ConfigError,
    MANAGER,
    Refusal,
    StaffLimits,
};
use jiff::Timestamp;
use serde::Deserialize;
use thiserror::Error;

use super::{
    Change,
    InHand,
    Member,
    Rest,
    RestEnd,
    Roster,
};

/// The sizes of the company, by name.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "BTreeMap<String, Size>")]
pub struct Sizes(BTreeMap<String, Size>);

/// How many members of each role take work at one size of the company.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    /// The number of each role, by role.
    pub roles: BTreeMap<String, Places>,
    /// The number of each role that `roles` leaves out.
    pub others: Places,
}

/// How many members of a role take work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged, expecting = "a number of members, or \"all\"")]
pub enum Places {
    /// So many.
    Of(usize),
    /// Every one.
    Every(Every),
}

/// The word for every member.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    /// `all`.
    All,
}

/// A size at which nobody runs the company.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0} has no place for a {MANAGER}, and nobody would run the company")]
pub struct Unmanaged(String);

impl TryFrom<BTreeMap<String, Size>> for Sizes {
    type Error = Unmanaged;

    fn try_from(sizes: BTreeMap<String, Size>) -> Result<Sizes, Unmanaged> {
        let sizes = Sizes(sizes);
        let unmanaged = sizes.without(MANAGER).next().map(str::to_owned);
        match unmanaged {
            Some(name) => Err(Unmanaged(name)),
            None => Ok(sizes),
        }
    }
}

impl Sizes {
    /// The file's name in the build folder.
    pub const FILE: &'static str = "sizes.toml";

    /// The sizes in `build`; none without the file, and then the company has one size.
    pub fn of(build: &Build) -> Result<Option<Sizes>, ConfigError> {
        build.read_if_there(Sizes::FILE)
    }

    /// The size `name`; refused with the names there are.
    pub fn size(&self, name: &str) -> Result<&Size, Refusal> {
        self.0.get(name).ok_or_else(|| {
            let names: Vec<&str> = self.0.keys().map(String::as_str).collect();
            Refusal::new(format!("no size {name:?}: there are {}", names.join(", ")))
        })
    }

    /// The sizes that have no place for `role`.
    pub fn without(&self, role: &str) -> impl Iterator<Item = &str> {
        let without = self
            .0
            .iter()
            .filter(move |(_, size)| size.places(role) == Places::Of(0));
        without.map(|(name, _)| name.as_str())
    }

    /// Each role that a size names, with the size.
    pub fn named_roles(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().flat_map(|(name, size)| {
            size.roles
                .keys()
                .map(move |role| (name.as_str(), role.as_str()))
        })
    }
}

impl fmt::Display for Sizes {
    /// One line for each size.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|(name, size)| writeln!(f, "{name}: {size}"))
    }
}

impl Size {
    /// How many members of `role` take work.
    pub fn places(&self, role: &str) -> Places {
        self.roles.get(role).copied().unwrap_or(self.others)
    }
}

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (role, places) in &self.roles {
            write!(f, "{role} {places}, ")?;
        }
        write!(f, "each other role {}", self.others)
    }
}

impl Places {
    /// Whether `taken` leaves room for one more.
    fn has_room(self, taken: usize) -> bool {
        match self {
            Places::Of(number) => taken < number,
            Places::Every(Every::All) => true,
        }
    }
}

impl fmt::Display for Places {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Places::Of(number) => number.fmt(f),
            Places::Every(Every::All) => f.write_str("all"),
        }
    }
}

/// A company to be made another size.
pub struct Resizing<'a> {
    /// The size's name.
    pub name: &'a str,
    /// The size.
    pub size: &'a Size,
    /// The session of who sets it, who stays before others of its role.
    pub by: &'a str,
    /// The names of members who stay before all others of their role, one whom somebody put to rest too.
    pub keep: &'a BTreeSet<String>,
    /// Whom the company keeps off: they take no place.
    pub limits: &'a StaffLimits,
    /// What each member has in hand, by its session.
    pub hands: &'a BTreeMap<String, InHand>,
}

/// Who takes work at a size of the company and who rests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resized {
    /// The size's name.
    name: String,
    /// Those who take work, by role and name.
    stay: Vec<Placed>,
    /// Those who rest, by role and name.
    rest: Vec<Placed>,
    /// Those whom somebody put to rest, by role and name: no size brings them back.
    apart: Vec<Placed>,
}

/// A member with what it has in hand.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Placed {
    name: String,
    hand: InHand,
    /// The rest that it was put to before.
    rest: Option<Rest>,
}

impl Placed {
    /// Whether somebody put it to rest, and no size.
    fn is_apart(&self) -> bool {
        self.rest.as_ref().is_some_and(|rest| rest.size.is_none())
    }

    /// Whether it has something to end before it rests.
    fn ends(&self) -> bool {
        match &self.rest {
            Some(rest) => !self.hand.is_done(rest),
            None => self.hand.is_ended_first(),
        }
    }
}

impl Resizing<'_> {
    /// Who of `roster` stays and who rests. Of each role those stay whom `keep` names, then who sets the size, then who writes
    /// a row, then who has a request open or an answer to give, then who was hired first, up to its places. Whom somebody put to rest takes no place
    /// unless `keep` names them. Refused where no manager would be at work, or where `keep` names nobody on the staff, somebody whom the company keeps off, or more members of a role than it has places.
    pub fn of(&self, roster: &Roster) -> Result<Resized, Refusal> {
        let off = |member: &Member| self.limits.off(&member.name).is_some();
        for name in self.keep {
            if off(roster.on_staff(name)?) {
                return Err(Refusal::new(format!(
                    "--keep {name}: the limits keep it off, so it takes no work at any size"
                )));
            }
        }
        let mut staff: Vec<(&Member, Placed)> = roster
            .members()
            .iter()
            .filter(|member| !off(member))
            .map(|member| (member, self.placed(member, roster)))
            .collect();
        staff.sort_by_key(|(member, placed)| {
            (
                member.role.clone(),
                !self.keep.contains(&member.name),
                member.session != self.by,
                placed.hand.nearness(),
            )
        });
        let mut taken: BTreeMap<&str, usize> = BTreeMap::new();
        let mut resized = Resized {
            name: self.name.to_owned(),
            stay: Vec::new(),
            rest: Vec::new(),
            apart: Vec::new(),
        };
        let managed = staff.iter().any(|(member, _)| member.role == MANAGER);
        let mut at_work = false;
        for (member, placed) in staff {
            if placed.is_apart() && !self.keep.contains(&member.name) {
                resized.apart.push(placed);
                continue;
            }
            let places = self.size.places(&member.role);
            let taken = taken.entry(member.role.as_str()).or_default();
            if places.has_room(*taken) {
                *taken += 1;
                at_work |= member.role == MANAGER;
                resized.stay.push(placed);
            } else if self.keep.contains(&member.name) {
                return Err(Refusal::new(format!(
                    "--keep names more members of the role {} than {} has places: {places}",
                    member.role, self.name
                )));
            } else {
                resized.rest.push(placed);
            }
        }
        if managed && !at_work {
            return Err(Refusal::new(format!(
                "each {MANAGER} rests: name the one who works with --keep"
            )));
        }
        Ok(resized)
    }

    fn placed(&self, member: &Member, roster: &Roster) -> Placed {
        Placed {
            name: member.name.clone(),
            hand: self.hands.get(&member.session).cloned().unwrap_or_default(),
            rest: roster.rest_of(&member.name).cloned(),
        }
    }
}

impl Resized {
    /// The lines at `now` by which `by` ends the rest of those who stay and puts the others to rest.
    pub fn lines(&self, by: &str, now: Timestamp) -> Vec<Change> {
        let at = At::exact(now);
        let ends = self
            .stay
            .iter()
            .filter(|one| one.rest.is_some())
            .map(|one| {
                Change::RestEnd(RestEnd {
                    at,
                    name: one.name.clone(),
                    by: by.to_owned(),
                })
            });
        let rests = self
            .rest
            .iter()
            .filter(|one| one.rest.is_none())
            .map(|one| {
                Change::Rest(Rest {
                    at,
                    name: one.name.clone(),
                    by: by.to_owned(),
                    why: format!("the company's size is {}", self.name),
                    size: Some(self.name.clone()),
                })
            });
        ends.chain(rests).collect()
    }
}

impl fmt::Display for Resized {
    /// Who stays, who rests and once what is done, who is back, and which rows wait for one who rests.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |who: Vec<String>| match who.is_empty() {
            true => "nobody".to_owned(),
            false => who.join(", "),
        };
        let named = |one: &Placed| match one.hand.is_empty() {
            true => one.name.clone(),
            false => format!("{} ({})", one.name, one.hand),
        };
        let (ends, now): (Vec<&Placed>, Vec<&Placed>) =
            self.rest.iter().partition(|one| one.ends());
        let back = self.stay.iter().filter(|one| one.rest.is_some());
        writeln!(
            f,
            "{}: {} take work, {} rest",
            self.name,
            self.stay.len(),
            self.rest.len() + self.apart.len()
        )?;
        writeln!(
            f,
            "take work: {}",
            list(self.stay.iter().map(named).collect())
        )?;
        writeln!(
            f,
            "of them back from a rest: {}",
            list(back.map(|one| one.name.clone()).collect())
        )?;
        writeln!(
            f,
            "rest now: {}",
            list(now.into_iter().map(named).collect())
        )?;
        writeln!(
            f,
            "rest once they are done: {}",
            list(ends.into_iter().map(named).collect())
        )?;
        if !self.apart.is_empty() {
            writeln!(
                f,
                "stay at rest, since somebody put them there: {}",
                list(self.apart.iter().map(named).collect())
            )?;
        }
        for one in self.rest.iter().chain(&self.apart) {
            f.write_str(&one.hand.waiting_with(&one.name))?;
            for row in &one.hand.meant {
                writeln!(
                    f,
                    "{row} is meant for {}, who rests: give it to another",
                    one.name
                )?;
            }
        }
        Ok(())
    }
}

//! How one value may stand to another, and what a check takes for the limit.

use crate::{
    deeds::Deed,
    facts::{
        Call,
        Place,
        Test,
        Value,
    },
    program::Program,
    text::Does,
};
use co_facts::flow::CUT;
use std::{
    cmp::Ordering,
    collections::BTreeSet,
};

/// How a value may stand to another one: each bit is one way in which it may.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Sides(u8);

impl Sides {
    pub(crate) const LESS: Self = Self(1);
    pub(crate) const SAME: Self = Self(2);
    pub(crate) const MORE: Self = Self(4);
    /// The two can't be compared, as a float that is no number with any other.
    pub(crate) const NEITHER: Self = Self(8);
    pub(crate) const AT_MOST: Self = Self(1 | 2);
    pub(crate) const AT_LEAST: Self = Self(2 | 4);
    /// Nothing is known, not even that the two can be compared: a float may be no number.
    pub(crate) const ANY: Self = Self(1 | 2 | 4 | 8);

    /// What one value may be to another where nothing was asked yet; `total` where one of any two is the smaller one or both
    /// are the same.
    pub(crate) fn all(total: bool) -> Self {
        match total {
            true => Self(1 | 2 | 4),
            false => Self::ANY,
        }
    }

    /// What is left of it without these.
    pub(crate) fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub(crate) fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub(crate) fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) fn is_within(self, other: Self) -> bool {
        self.0 & !other.0 == 0
    }

    /// How the second stands to the first.
    pub(crate) fn turned(self) -> Self {
        Self(self.0 & (2 | 8) | (self.0 & 1) << 2 | (self.0 & 4) >> 2)
    }

    /// How something stands to the limit that stands so to a value which itself stands as `other` to the limit.
    pub(crate) fn through(self, other: Self) -> Self {
        match other {
            Self::SAME => self,
            Self::LESS if self.is_within(Self::AT_MOST) => Self::LESS,
            Self::MORE if self.is_within(Self::AT_LEAST) => Self::MORE,
            _ => Self::ANY,
        }
    }
}

/// What a comparison says where it holds.
impl From<Test> for Sides {
    fn from(test: Test) -> Self {
        match test {
            Test::Less => Self::LESS,
            Test::AtMost => Self::AT_MOST,
            Test::More => Self::MORE,
            Test::AtLeast => Self::AT_LEAST,
            Test::Same => Self::SAME,
            Test::Other => Self::ANY.without(Self::SAME),
        }
    }
}

impl From<Ordering> for Sides {
    fn from(order: Ordering) -> Self {
        match order {
            Ordering::Less => Self::LESS,
            Ordering::Equal => Self::SAME,
            Ordering::Greater => Self::MORE,
        }
    }
}

/// How a value of the code stands to the limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands {
    So(Sides),
    /// It may be the limit or anything else.
    Untold,
}

/// What a check names as the limit.
pub(crate) enum Limit<'f> {
    /// Any value that the code fixes.
    Fixed,
    /// One of these constants.
    Constants(BTreeSet<&'f str>),
    /// What one of these functions answers, or what lies in one of these fields.
    Steps(Vec<Deed<'f>>),
}

/// The number that a constant is, as the compiler prints it: `16_usize`.
fn number(text: &str) -> Option<i128> {
    let (number, _) = text.split_once('_')?;
    number.parse().ok()
}

impl<'f> Limit<'f> {
    /// Whether a call answers the limit.
    pub(crate) fn is_answer(&self, call: &Call<&str>) -> bool {
        matches!(self, Self::Steps(deeds) if deeds.iter().any(|deed| deed.is_called(call)))
    }

    /// Whether the limit lies in a place.
    pub(crate) fn lies_in(&self, place: &Place<&'f str>) -> bool {
        let Self::Steps(deeds) = self else {
            return false;
        };
        let last = Place {
            local: 0,
            steps: place.steps.last().cloned().into_iter().collect(),
        };
        let field = last.field();
        deeds.iter().any(|deed| {
            deed.does == Does::Read && field.is_some_and(|one| deed.of.contains(one))
        })
    }

    /// How a value that the code fixes stands to it.
    pub(crate) fn stands(&self, program: &Program<'f>, value: &Value<&'f str>) -> Stands {
        let (path, text) = match value {
            Value::Fixed(text) => (None, Some(*text)),
            Value::Named(path) => (Some(*path), program.worth(path)),
            Value::Place(_) | Value::Function(_) | Value::Untold(_) => {
                return Stands::Untold;
            }
        };
        let consts = match self {
            Self::Fixed => return Stands::So(Sides::SAME),
            Self::Constants(consts) => consts,
            Self::Steps(_) => return Stands::Untold,
        };
        if path.is_some_and(|path| consts.contains(path)) {
            return Stands::So(Sides::SAME);
        }
        let Some(text) = text else {
            return Stands::Untold;
        };
        let mut all = consts.iter().map(|path| program.worth(path));
        if all.clone().any(|worth| worth == Some(text)) {
            // Of a long one the beginning alone is known.
            if text.ends_with(CUT) {
                return Stands::Untold;
            }
            return Stands::So(Sides::SAME);
        }
        let order = |worth: Option<&str>| Some(number(text)?.cmp(&number(worth?)?));
        let first = all.next().and_then(order);
        match first {
            Some(first) if all.all(|worth| order(worth) == Some(first)) => {
                Stands::So(first.into())
            }
            _ => Stands::Untold,
        }
    }

    /// How a number by which the code branches stands to it.
    pub(crate) fn stands_number(&self, program: &Program<'f>, at: &str) -> Sides {
        let Self::Constants(consts) = self else {
            return Sides::ANY;
        };
        // A larger one may be how the bits of a negative one read.
        let Some(at) = at.parse::<i128>().ok().filter(|at| *at < 128) else {
            return Sides::ANY;
        };
        let worth = consts.iter().map(|path| number(program.worth(path)?));
        let sides = worth.map(|worth| worth.map_or(Sides::ANY, |it| at.cmp(&it).into()));
        sides.reduce(Sides::or).unwrap_or(Sides::ANY)
    }
}

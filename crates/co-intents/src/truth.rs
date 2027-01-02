//! Yes, no, or not known: of a place, and of each way that leads to it.

use crate::facts::{
    Place,
    Step,
};
use std::{
    collections::BTreeSet,
    mem,
    rc::Rc,
};

/// A way into a value.
pub(crate) trait Steps {
    /// Whether it leads to one of several things that lie there beside each other. What a variant of the language holds
    /// lies there alone.
    fn read_a_piece(&self) -> bool;
}

impl Steps for [Step<&str>] {
    fn read_a_piece(&self) -> bool {
        self.iter().enumerate().any(|(at, step)| match step {
            Step::Part(_) | Step::Element => true,
            Step::Field(_) => {
                let before = at.checked_sub(1).map(|before| &self[before]);
                !matches!(before, Some(Step::Variant(_)))
            }
            Step::Behind | Step::Variant(_) => false,
        })
    }
}

/// Whether something holds at a place.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Truth {
    /// It does.
    Holds,
    /// It does not; why, where there is more to say than that.
    DoesNotHold(String),
    /// The facts do not tell, and why.
    NotKnown(String),
}

impl Truth {
    pub(crate) const NO: Self = Self::DoesNotHold(String::new());

    pub(crate) fn of(holds: bool) -> Self {
        if holds { Self::Holds } else { Self::NO }
    }

    /// Whether both hold: one that does not settles it.
    pub(crate) fn and(self, other: Self) -> Self {
        match (self, other) {
            (no @ Self::DoesNotHold(_), _) | (_, no @ Self::DoesNotHold(_)) => no,
            (open @ Self::NotKnown(_), _) | (_, open @ Self::NotKnown(_)) => open,
            _ => Self::Holds,
        }
    }

    /// Whether one of them holds: one that does settles it.
    pub(crate) fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Holds, _) | (_, Self::Holds) => Self::Holds,
            (open @ Self::NotKnown(_), _) | (_, open @ Self::NotKnown(_)) => open,
            (Self::DoesNotHold(one), Self::DoesNotHold(two)) => {
                Self::DoesNotHold(if one.is_empty() { two } else { one })
            }
        }
    }

    pub(crate) fn not(self) -> Self {
        match self {
            Self::Holds => Self::NO,
            Self::DoesNotHold(_) => Self::Holds,
            open => open,
        }
    }

    /// The same, but not known for this reason where it would be a no.
    pub(crate) fn or_unknown(self, why: impl FnOnce() -> String) -> Self {
        match self {
            Self::DoesNotHold(_) => Self::NotKnown(why()),
            told => told,
        }
    }
}

/// On which ways something has to be so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Every,
    Some,
    No,
}

/// Why a way says what it says, written only where an answer shows it; none where there is no more to say.
#[derive(Clone)]
struct Why<'w>(Option<Rc<dyn Fn() -> String + 'w>>);

impl<'w> Why<'w> {
    fn new(why: impl Fn() -> String + 'w) -> Option<Self> {
        Some(Self(Some(Rc::new(why))))
    }

    fn written(&self) -> String {
        self.0.as_ref().map_or_else(String::new, |why| why())
    }
}

/// What the ways to one place say together: for each of yes, no and not known, what the first way said that says it.
/// Ways are only ever added.
#[derive(Clone, Default)]
pub(crate) struct Ways<'w, 'f> {
    yes: Option<Why<'w>>,
    no: Option<Why<'w>>,
    open: Option<Why<'w>>,
    /// What the ways hang on that take it from what their function is given.
    given: BTreeSet<Place<&'f str>>,
    /// Whether a no is of something that is there, and not of a list or a text in which nothing lies yet.
    solid: bool,
    /// Whether something lies beside what says yes, such as another element of a list.
    partly: bool,
    /// Whether only one piece is read of what the function is given.
    picked: bool,
}

impl<'w, 'f> Ways<'w, 'f> {
    pub(crate) fn yes(why: impl Fn() -> String + 'w) -> Self {
        Self {
            yes: Why::new(why),
            ..Self::default()
        }
    }

    pub(crate) fn no(why: impl Fn() -> String + 'w) -> Self {
        Self {
            no: Why::new(why),
            solid: true,
            ..Self::default()
        }
    }

    /// A no with no more to say.
    pub(crate) fn nothing() -> Self {
        Self {
            solid: true,
            ..Self::empty()
        }
    }

    /// The no of a list, a map or a text in which nothing lies yet.
    pub(crate) fn empty() -> Self {
        Self {
            no: Some(Why(None)),
            ..Self::default()
        }
    }

    /// The same, where something lies beside that nobody looked at.
    pub(crate) fn in_part(mut self) -> Self {
        self.partly = true;
        self
    }

    /// The ways of one piece of it: where something else lies beside what says yes, that piece may be it.
    pub(crate) fn one_piece(mut self, why: impl Fn() -> String + 'w) -> Self {
        if self.partly {
            return self.unsure(why);
        }
        self.picked |= self.hangs();
        self
    }

    /// Whether one piece alone is read of what the function is given.
    pub(crate) fn is_picked(&self) -> bool {
        self.picked
    }

    /// Whether what the function gives back is one piece of what it is given.
    pub(crate) fn takes_a_piece(&self) -> bool {
        self.picked || self.given.iter().any(|place| place.steps.read_a_piece())
    }

    pub(crate) fn open(why: impl Fn() -> String + 'w) -> Self {
        Self {
            open: Why::new(why),
            ..Self::default()
        }
    }

    /// A way that takes it from what the function is given as this place.
    pub(crate) fn given(place: Place<&'f str>) -> Self {
        Self {
            given: BTreeSet::from([place]),
            ..Self::default()
        }
    }

    /// Takes out what the ways hang on that their function is given.
    pub(crate) fn take_given(&mut self) -> BTreeSet<Place<&'f str>> {
        mem::take(&mut self.given)
    }

    /// The same, where whatever its function is given comes from nowhere that is asked about.
    pub(crate) fn unasked(mut self) -> Self {
        if !self.take_given().is_empty() {
            self.add(Self::nothing());
        }
        self
    }

    /// Adds the ways of another, and tells whether one says what none said yet.
    pub(crate) fn add(&mut self, other: Self) -> bool {
        let pairs = [
            (&mut self.yes, other.yes),
            (&mut self.no, other.no),
            (&mut self.open, other.open),
        ];
        let mut new = false;
        for (mine, theirs) in pairs {
            if mine.is_none() && theirs.is_some() {
                *mine = theirs;
                new = true;
            }
        }
        for (mine, theirs) in [
            (&mut self.solid, other.solid),
            (&mut self.partly, other.partly),
            (&mut self.picked, other.picked),
        ] {
            new |= theirs && !*mine;
            *mine |= theirs;
        }
        let given = self.given.len();
        self.given.extend(other.given);
        new || self.given.len() > given
    }

    /// Whether the ways say all that ways can say.
    pub(crate) fn full(&self) -> bool {
        self.yes.is_some() && self.no.is_some() && self.open.is_some()
    }

    /// Whether every way so far says yes: what is made of this and more is from there, whatever the rest is.
    pub(crate) fn settled(&self) -> bool {
        self.yes.is_some()
            && self.no.is_none()
            && self.open.is_none()
            && self.given.is_empty()
    }

    /// The ways of what is made of both: one part that is from there is enough, and it is not where neither is.
    pub(crate) fn beside(self, other: Self) -> Self {
        let rest =
            |one: &Self| one.no.is_some() || one.open.is_some() || !one.given.is_empty();
        let (my_rest, their_rest) = (rest(&self), rest(&other));
        let there = |one: &Self| one.solid || one.open.is_some() || !one.given.is_empty();
        let may = |one: &Self| one.yes.is_some() || !one.given.is_empty();
        let partly = self.partly
            || other.partly
            || (may(&self) && there(&other))
            || (may(&other) && there(&self));
        let solid = self.solid || other.solid;
        let picked = self.picked || other.picked;
        let (mine, theirs) = (
            my_rest || self.yes.is_some(),
            their_rest || other.yes.is_some(),
        );
        let no = self.no.zip(other.no);
        let mut given = BTreeSet::new();
        if their_rest {
            given.extend(self.given);
        }
        if my_rest {
            given.extend(other.given);
        }
        Self {
            yes: self.yes.filter(|_| theirs).or(other.yes.filter(|_| mine)),
            no: no.map(|(one, other)| if one.0.is_some() { one } else { other }),
            open: self
                .open
                .filter(|_| their_rest)
                .or(other.open.filter(|_| my_rest)),
            given,
            solid,
            partly,
            picked,
        }
    }

    /// The ways of what is either of both or made of both: known only where the two agree.
    pub(crate) fn either(self, other: Self, why: impl Fn() -> String + 'w) -> Self {
        let apart = (self.yes.is_some() && other.no.is_some())
            || (self.no.is_some() && other.yes.is_some());
        let open = self.open.or(other.open);
        Self {
            yes: self.yes.zip(other.yes).map(|(one, _)| one),
            no: self.no.zip(other.no).map(|(one, _)| one),
            open: open.or_else(|| apart.then(|| Why::new(why)).flatten()),
            given: self.given.into_iter().chain(other.given).collect(),
            solid: self.solid || other.solid,
            partly: self.partly || other.partly,
            picked: self.picked || other.picked,
        }
    }

    /// The same ways, each no not known for this reason.
    pub(crate) fn doubted(mut self, why: impl Fn() -> String + 'w) -> Self {
        if self.no.take().is_some() && self.open.is_none() {
            self.open = Why::new(why);
        }
        self
    }

    /// Whether some way hangs on what the function is given.
    pub(crate) fn hangs(&self) -> bool {
        !self.given.is_empty()
    }

    /// Whether some way says yes, or may once it is known what the function is given.
    pub(crate) fn may_hold(&self) -> bool {
        self.yes.is_some() || self.hangs()
    }

    /// Whether some way says yes by itself.
    pub(crate) fn says_yes(&self) -> bool {
        self.yes.is_some()
    }

    /// Whether some way is not known.
    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether some way says no or not known.
    pub(crate) fn lacks(&self) -> bool {
        self.no.is_some() || self.open.is_some()
    }

    /// The same ways, each yes not known for this reason, and each that hangs on what the function is given.
    pub(crate) fn unsure(mut self, why: impl Fn() -> String + 'w) -> Self {
        let given = !self.take_given().is_empty();
        if (self.yes.take().is_some() || given) && self.open.is_none() {
            self.open = Why::new(why);
        }
        self
    }

    /// None of these ways known, for this reason.
    pub(crate) fn unsure_all(self, why: impl Fn() -> String + Clone + 'w) -> Self {
        self.unsure(why.clone()).doubted(why)
    }

    /// The same ways, each behind what happens before it.
    pub(crate) fn behind(self, here: impl Fn() -> String + 'w) -> Self {
        let here: Rc<dyn Fn() -> String + 'w> = Rc::new(here);
        let tell = |why: Why<'w>| {
            let here = Rc::clone(&here);
            Why(Some(Rc::new(move || match &why.0 {
                Some(next) => format!("{}, {}", here(), next()),
                None => here(),
            })))
        };
        Self {
            yes: self.yes.map(tell),
            no: self.no.map(tell),
            open: self.open.map(tell),
            given: self.given,
            solid: self.solid,
            partly: self.partly,
            picked: self.picked,
        }
    }

    pub(crate) fn read(self, asked: Asked) -> Truth {
        let Self { yes, no, open, .. } = self;
        let not = |why: Why<'_>| Truth::DoesNotHold(why.written());
        let open = open.map(|why| Truth::NotKnown(why.written()));
        match asked {
            Asked::Every => no.map(not).or(open).or(yes.map(|_| Truth::Holds)),
            Asked::Some => yes.map(|_| Truth::Holds).or(open).or(no.map(not)),
            Asked::No => yes.map(not).or(open).or(no.map(|_| Truth::Holds)),
        }
        .unwrap_or_else(|| Truth::NotKnown("no way to it is seen".to_owned()))
    }
}

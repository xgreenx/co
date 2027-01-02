//! Yes, no, or not known: of a place, and of each way that leads to it.

use std::rc::Rc;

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

/// What the ways to one place say together: for each of yes, no and not known, what the first way said that says it.
/// Ways are only ever added.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ways {
    yes: Option<Rc<str>>,
    no: Option<Rc<str>>,
    open: Option<Rc<str>>,
}

impl Ways {
    pub(crate) fn yes(why: impl Into<Rc<str>>) -> Self {
        Self {
            yes: Some(why.into()),
            ..Self::default()
        }
    }

    pub(crate) fn no(why: impl Into<Rc<str>>) -> Self {
        Self {
            no: Some(why.into()),
            ..Self::default()
        }
    }

    pub(crate) fn open(why: impl Into<Rc<str>>) -> Self {
        Self {
            open: Some(why.into()),
            ..Self::default()
        }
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
        new
    }

    /// Whether the ways say all that ways can say.
    pub(crate) fn full(&self) -> bool {
        self.yes.is_some() && self.no.is_some() && self.open.is_some()
    }

    /// The ways of what is made of both: one part that is from there is enough, and it is not where neither is.
    pub(crate) fn beside(&self, other: &Self) -> Self {
        let any =
            |one: &Self| one.yes.is_some() || one.no.is_some() || one.open.is_some();
        let yes = self.yes.as_ref().filter(|_| any(other));
        let yes = yes.or_else(|| other.yes.as_ref().filter(|_| any(self)));
        let no = self.no.as_ref().zip(other.no.as_ref());
        let not_yes = |one: &Self| one.no.is_some() || one.open.is_some();
        let open = self.open.as_ref().filter(|_| not_yes(other));
        let open = open.or_else(|| other.open.as_ref().filter(|_| not_yes(self)));
        Self {
            yes: yes.cloned(),
            no: no.map(|(one, other)| if one.is_empty() { other } else { one }.clone()),
            open: open.cloned(),
        }
    }

    /// The same ways, each no not known for this reason.
    pub(crate) fn doubted(mut self, why: impl FnOnce() -> String) -> Self {
        if self.no.take().is_some() && self.open.is_none() {
            self.open = Some(why().into());
        }
        self
    }

    /// The same ways, each told further.
    pub(crate) fn told(self, tell: impl Fn(&str) -> String) -> Self {
        let tell = |why: Rc<str>| Rc::from(tell(&why));
        Self {
            yes: self.yes.map(tell),
            no: self.no.map(tell),
            open: self.open.map(tell),
        }
    }

    pub(crate) fn read(self, asked: Asked) -> Truth {
        let Self { yes, no, open } = self;
        let none = || Truth::NotKnown("no way to it is seen".to_owned());
        let not = |why: Rc<str>| Truth::DoesNotHold(why.to_string());
        let open = open.map(|why| Truth::NotKnown(why.to_string()));
        match asked {
            Asked::Every => no.map(not).or(open).or(yes.map(|_| Truth::Holds)),
            Asked::Some => yes.map(|_| Truth::Holds).or(open).or(no.map(not)),
            Asked::No => yes.map(not).or(open).or(no.map(|_| Truth::Holds)),
        }
        .unwrap_or_else(none)
    }
}

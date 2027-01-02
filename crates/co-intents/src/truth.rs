//! Yes, no, or not known.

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

    pub(crate) fn unknown(why: impl Into<String>) -> Self {
        Self::NotKnown(why.into())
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

    /// The same, but not known where it would be a no and there is a reason.
    pub(crate) fn unless_told(self, why: impl FnOnce() -> Option<String>) -> Self {
        match self {
            Self::DoesNotHold(no) => why().map_or(Self::DoesNotHold(no), Self::NotKnown),
            told => told,
        }
    }
}

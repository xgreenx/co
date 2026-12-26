//! Who holds the machine, until when, and what is due at a moment: a reminder, the end of a hold, or the machine's own.

use co_core::{
    MemberName,
    TaskId,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    routes::Because,
    rules::DockerRules,
};

/// Whose a hold is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Holder {
    /// A member's, for a task.
    Member {
        /// The member.
        name: MemberName,
        /// The task.
        task: TaskId,
    },
    /// The owner's.
    Owner,
}

/// The time for which somebody needs the machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// Whose it is.
    pub holder: Holder,
    /// What for, in one line; none for the owner's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<Because>,
    /// When it began.
    pub since: Timestamp,
    /// When it ends.
    pub until: Timestamp,
    /// Whether nothing more is said before this end.
    #[serde(default)]
    pub reminded: bool,
}

/// Why a hold is not given.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HoldError {
    /// It ends later than the settings allow.
    #[error("a hold ends at most {longest:#} from now; extend it before it ends")]
    TooLong {
        /// The longest time.
        longest: SignedDuration,
    },
    /// It has no time.
    #[error("a hold needs a time above zero")]
    NoTime,
    /// The caller holds nothing it could extend.
    #[error("you hold nothing there: `co docker hold` takes it")]
    NotHeld,
}

/// What a moment asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Due {
    /// The holds that end soon, each named once for each end.
    pub remind: Vec<Hold>,
    /// Whether the machine has to go off.
    pub off: bool,
    /// When the machine goes off unless somebody holds it before; none while it is held or off.
    pub off_at: Option<Timestamp>,
    /// The next moment that asks for something; none while nothing is held and the machine is off.
    pub next: Option<Timestamp>,
}

/// The holds, and since when a machine that runs has none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holds {
    #[serde(default)]
    holds: Vec<Hold>,
    /// Kept beside the holds, so that a daemon that starts again gives no new grace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unheld: Option<Timestamp>,
}

impl Holds {
    /// Each hold, in the order they were taken.
    pub fn all(&self) -> &[Hold] {
        &self.holds
    }

    /// The end a hold of `span` from `now` has.
    fn end(
        span: SignedDuration,
        now: Timestamp,
        rules: &DockerRules,
    ) -> Result<Timestamp, HoldError> {
        if !span.is_positive() {
            return Err(HoldError::NoTime);
        }
        let longest = rules.longest;
        let within = Some(span).filter(|span| *span <= longest);
        within
            .and_then(|span| now.checked_add(span).ok())
            .ok_or(HoldError::TooLong { longest })
    }

    /// Holds it for `holder` until `span` from `now`; a second hold of the same holder moves the end of the first, never
    /// to an earlier one, and says anew what it is for. Gives the end.
    pub fn hold(
        &mut self,
        holder: Holder,
        because: Option<Because>,
        span: SignedDuration,
        (now, rules): (Timestamp, &DockerRules),
    ) -> Result<Timestamp, HoldError> {
        let until = Self::end(span, now, rules)?;
        if let Some(hold) = self.holds.iter_mut().find(|hold| hold.holder == holder) {
            hold.because = because;
            return self.extend(&holder, span, (now, rules));
        }
        self.holds.push(Hold {
            holder,
            because,
            since: now,
            until,
            reminded: span <= rules.remind,
        });
        self.unheld = None;
        Ok(until)
    }

    /// Moves the end of `holder`'s hold to `span` from `now`, never to an earlier one, and gives it.
    pub fn extend(
        &mut self,
        holder: &Holder,
        span: SignedDuration,
        (now, rules): (Timestamp, &DockerRules),
    ) -> Result<Timestamp, HoldError> {
        let until = Self::end(span, now, rules)?;
        let mut held = self.holds.iter_mut();
        let hold = held
            .find(|hold| hold.holder == *holder)
            .ok_or(HoldError::NotHeld)?;
        if until > hold.until {
            hold.until = until;
            hold.reminded = span <= rules.remind;
        }
        Ok(hold.until)
    }

    /// Ends `holder`'s hold; whether there was one.
    pub fn done(&mut self, holder: &Holder) -> bool {
        let before = self.holds.len();
        self.holds.retain(|hold| hold.holder != *holder);
        self.holds.len() < before
    }

    /// Drops the holds that ended by `now`, and says what is due while the machine is on, or off.
    pub fn due(&mut self, on: bool, now: Timestamp, rules: &DockerRules) -> Due {
        let ended = self.holds.iter().filter(|hold| hold.until <= now);
        let last = ended.map(|hold| hold.until).max();
        self.holds.retain(|hold| hold.until > now);
        self.unheld = match on && self.holds.is_empty() {
            true => self.unheld.or(last).or(Some(now)),
            false => None,
        };
        // A sum past the end of time never comes due.
        let at = |from: Timestamp, span: SignedDuration| {
            from.checked_add(span).unwrap_or(Timestamp::MAX)
        };
        let off = self.unheld.map(|since| at(since, rules.grace));
        let mut remind = Vec::new();
        for hold in &mut self.holds {
            if !hold.reminded && at(hold.until, -rules.remind) <= now {
                hold.reminded = true;
                remind.push(hold.clone());
            }
        }
        let moments = self.holds.iter().map(|hold| match hold.reminded {
            true => hold.until,
            false => at(hold.until, -rules.remind),
        });
        Due {
            remind,
            off: off.is_some_and(|off| off <= now),
            off_at: off,
            next: moments.chain(off).min(),
        }
    }
}

//! Members put to rest: `co` offers them no work until somebody ends their rest.

use std::{
    collections::BTreeSet,
    fmt,
    ops::Range,
};

use co_core::{
    At,
    Body,
    MANAGER,
    Refusal,
    StaffLimits,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Change,
    Member,
    Roster,
};
use crate::{
    action::Action,
    task::Task,
};

/// A member put to rest: it gets no look, no free row, no call for a review and no reminder of a later look. It
/// ends its open requests and answers what it owes; from then on its messages wait unread until its rest ends, as its rows
/// do from the start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rest {
    /// Since when.
    pub at: At,
    /// The member's name.
    pub name: String,
    /// The session of the lead or manager who said so.
    pub by: String,
    /// Why.
    pub why: String,
    /// The size of the company that has no place for the member; none where somebody put this one to rest, whom no size
    /// brings back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
}

/// The end of a member's rest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestEnd {
    /// When.
    pub at: At,
    /// The member's name.
    pub name: String,
    /// The session of the lead or manager who called it.
    pub by: String,
}

impl fmt::Display for Rest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at rest since {} ({})", self.at, self.why)
    }
}

impl Roster {
    /// The rest that the member `name` was put to; none while it takes work.
    pub fn rest_of(&self, name: &str) -> Option<&Rest> {
        self.rests.get(name)
    }

    /// The sessions of the members put to rest.
    pub fn resting(&self) -> BTreeSet<String> {
        let members = self.members().iter();
        let resting = members.filter(|member| self.rest_of(&member.name).is_some());
        resting.map(|member| member.session.clone()).collect()
    }

    /// When the member `name` was at rest; a rest that stands has no end yet.
    pub fn rest_times(&self, name: &str) -> Vec<Range<Timestamp>> {
        let ended = self.ended_rests.get(name).into_iter().flatten().cloned();
        let stands = self
            .rest_of(name)
            .map(|rest| rest.at.into()..Timestamp::MAX);
        ended.chain(stands).collect()
    }

    /// When whoever had `row` of `task` was at rest: each of its takers from their take until the next one.
    pub fn rests_on(&self, task: &Task, row: &str) -> Vec<Range<Timestamp>> {
        let takes = task
            .events_of(row)
            .filter_map(|(_, event)| match &event.body {
                Body::Taken(taken) => Some((Timestamp::from(event.at), &*taken.name)),
                _ => None,
            });
        let takes: Vec<(Timestamp, &str)> = takes.collect();
        let next = takes.iter().skip(1).map(|(at, _)| *at);
        let had = takes.iter().zip(next.chain([Timestamp::MAX]));
        let rests = had.flat_map(|((since, name), until)| {
            let rests = self.rest_times(name).into_iter();
            rests.map(move |rest| rest.start.max(*since)..rest.end.min(until))
        });
        rests.filter(|rest| !rest.is_empty()).collect()
    }

    /// The member, by its session, whose chat had the conversation of one of `actions` at `at` for its summary alone; none where none
    /// had, and while it has it still.
    pub fn lent_to(&self, actions: &[Action], at: Timestamp) -> Option<&str> {
        let loans = actions.iter().filter_map(|action| self.loans.get(action));
        let mut loans = loans.flatten();
        let loan = loans.find(|(_, loan)| loan.contains(&at));
        loan.map(|(session, _)| session.as_str())
    }

    /// Ends the rest of the member `name` at `at`, where one stands.
    pub(crate) fn ends_rest(&mut self, name: &str, at: At) {
        if let Some(rest) = self.rests.remove(name) {
            let ended = rest.at.into()..at.into();
            self.ended_rests
                .entry(name.to_owned())
                .or_default()
                .push(ended);
        }
    }

    /// The line at `now` by which `by` puts the member `name` to rest: one at rest stays there since the same moment, so an ask
    /// that waits for its rest's end does not wake it. Refused where that leaves no manager at work. One whom
    /// `limits` keeps off is not at work.
    pub fn put_to_rest(
        &self,
        name: &str,
        by: &str,
        why: &str,
        (now, limits): (Timestamp, &StaffLimits),
    ) -> Result<Change, Refusal> {
        let member = self.on_staff(name)?;
        let why = why.trim();
        if why.is_empty() {
            return Err(Refusal::new("--because: say why the member rests"));
        }
        let manages = |other: &&Member| {
            other.role == MANAGER
                && other.name != member.name
                && self.rest_of(&other.name).is_none()
                && limits.off(&other.name).is_none()
        };
        if member.role == MANAGER && !self.members().iter().any(|other| manages(&other)) {
            return Err(Refusal::new(format!(
                "{name} is the last manager at work, who hears what nobody else can: end another one's rest first"
            )));
        }
        Ok(Change::Rest(Rest {
            at: self.rest_of(name).map_or(At::exact(now), |rest| rest.at),
            name: member.name.clone(),
            by: by.to_owned(),
            why: why.to_owned(),
            size: None,
        }))
    }

    /// The line at `now` by which `by` ends the rest of the member `name`.
    pub fn call(&self, name: &str, by: &str, now: Timestamp) -> Result<Change, Refusal> {
        let member = self.on_staff(name)?;
        if self.rest_of(name).is_none() {
            return Err(Refusal::new(format!("{name} is not at rest")));
        }
        Ok(Change::RestEnd(RestEnd {
            at: At::exact(now),
            name: member.name.clone(),
            by: by.to_owned(),
        }))
    }
}

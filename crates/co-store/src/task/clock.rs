//! How long a row took, from its take to the last merge of its requests, and what it waited for in that time, as the log
//! of its task tells.

use std::collections::BTreeSet;
use std::ops::Range;

use co_core::{Body, Decision, Event, PullRequestRef, Sha};
use jiff::{SignedDuration, Timestamp};

use super::Task;

/// What a stretch of a row's time went to. The later one stands where two fall together: a row that waits for one
/// request and for another's queue waits for its reviews.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Goes {
    /// A run that waits for its turn, or a request with every approve that waits for its merge.
    Queue,
    /// A request whose commit has an approve, until it has every one it needs or somebody asks for changes.
    Reviews,
    /// Let go, and not taken again yet.
    Parked,
}

/// A stretch and what it went to.
type Stretch = (Range<Timestamp>, Goes);

/// How long a row took and what that time went to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    /// Its member's own part: no wait that the records know.
    pub work: SignedDuration,
    /// The wait for the reviews.
    pub reviews: SignedDuration,
    /// The wait for a run's turn and for the merge.
    pub queue: SignedDuration,
    /// The time in which nobody held it: it counts as used for nobody.
    pub parked: SignedDuration,
}

impl Clock {
    /// The time used.
    pub fn used(&self) -> SignedDuration {
        self.work + self.reviews + self.queue
    }

    fn part(&mut self, goes: Option<Goes>) -> &mut SignedDuration {
        match goes {
            None => &mut self.work,
            Some(Goes::Queue) => &mut self.queue,
            Some(Goes::Reviews) => &mut self.reviews,
            Some(Goes::Parked) => &mut self.parked,
        }
    }
}

/// A row that its member ended, with its result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended<'t> {
    /// Its short name.
    pub row: &'t str,
    /// When its last request merged.
    pub merged: Timestamp,
    /// When its member ended it.
    pub at: Timestamp,
}

/// One round of a request: a commit, and the roles that approved it but for its author.
#[derive(Default)]
struct Round<'t> {
    sha: Option<&'t Sha>,
    approved: BTreeSet<&'t str>,
    /// Who asked for changes and did not approve it after: its author mends it, whoever else approves.
    against: BTreeSet<&'t str>,
    /// What the request waits for, and since when; none while its author works on it.
    waits: Option<(Goes, Timestamp)>,
}

impl Round<'_> {
    /// The request waits for `next` from `at` on, and the stretch before that is over.
    fn turns(&mut self, at: Timestamp, next: Option<Goes>, over: &mut Vec<Stretch>) {
        if self.waits.map(|(goes, _)| goes) == next {
            return;
        }
        if let Some((goes, since)) = self.waits {
            over.push((since..at, goes));
        }
        self.waits = next.map(|goes| (goes, at));
    }
}

impl Task {
    /// The rows that ended with a merged request of their own between the moments of `week`, by when.
    pub fn ended_in(&self, week: &Range<Timestamp>) -> Vec<Ended<'_>> {
        let ended = self.events.iter().filter_map(|event| match &event.body {
            Body::Finished(finished) if finished.dropped.is_none() && week.contains(&event.at.into()) => {
                let requests = self
                    .settled
                    .iter()
                    .filter(|(pr, _)| self.merged(pr) && self.rows_of(pr).contains(&finished.row));
                let merged = requests.map(|(_, settled)| Timestamp::from(settled.at)).max()?;
                Some(Ended {
                    row: &finished.row,
                    merged,
                    at: event.at.into(),
                })
            }
            _ => None,
        });
        ended.collect()
    }

    /// The time of `row` until `until`; `turns` are the waits of its member's runs. None for a row nobody took before.
    pub fn clock(&self, row: &str, until: Timestamp, turns: &[Range<Timestamp>]) -> Option<Clock> {
        let mut took = None;
        let mut let_go = None;
        let mut stretches: Vec<Stretch> = turns.iter().map(|turn| (turn.clone(), Goes::Queue)).collect();
        for event in &self.events {
            match &event.body {
                Body::Taken(taken) if taken.row == row => {
                    let at = Timestamp::from(event.at);
                    took.get_or_insert(at);
                    if let Some(since) = let_go.take() {
                        stretches.push((since..at, Goes::Parked));
                    }
                }
                Body::Left(left) if left.row == row => let_go = Some(Timestamp::from(event.at)),
                _ => {}
            }
        }
        let took = took.filter(|took| *took < until)?;
        stretches.extend(let_go.map(|since| (since..until, Goes::Parked)));
        for (pr, _) in self
            .prs
            .iter()
            .filter(|(pr, _)| self.rows_of(pr).iter().any(|one| one == row))
        {
            stretches.extend(self.waited(pr, until));
        }

        let within = |at: &Timestamp| *at > took && *at < until;
        let ends = stretches.iter().flat_map(|(range, _)| [range.start, range.end]);
        let mut marks: BTreeSet<Timestamp> = ends.filter(within).collect();
        marks.extend([took, until]);
        let mut clock = Clock::default();
        for (from, to) in marks.iter().zip(marks.iter().skip(1)) {
            let over = stretches.iter().filter(|(range, _)| range.contains(from));
            *clock.part(over.map(|(_, goes)| *goes).max()) += to.duration_since(*from);
        }
        Some(clock)
    }

    /// What `pr` waited for, stretch by stretch, until its end or `until`.
    fn waited(&self, pr: &PullRequestRef, until: Timestamp) -> Vec<Stretch> {
        let end = self
            .settled
            .get(pr)
            .map_or(until, |settled| until.min(settled.at.into()));
        let author = self.self_reviewer(pr);
        let mut over = Vec::new();
        let mut round = Round::default();
        for entry in self.thread(&pr.into()) {
            let event: &Event = entry.event;
            let (at, Some(verdict)) = (Timestamp::from(event.at), entry.verdict()) else {
                continue;
            };
            if at >= end {
                break;
            }
            if round.sha != verdict.sha.as_ref() {
                round.sha = verdict.sha.as_ref();
                round.approved.clear();
                round.against.clear();
                round.turns(at, None, &mut over);
            }
            if verdict.decision != Decision::Approve {
                round.against.insert(&event.session);
                round.turns(at, None, &mut over);
                continue;
            }
            round.against.remove(event.session.as_str());
            if author != Some(self.member_id(&event.session)) {
                round.approved.insert(verdict.role.as_str());
            }
            let every = |group: &Vec<String>| group.iter().any(|role| round.approved.contains(role.as_str()));
            let next = match verdict.required.iter().all(every) {
                _ if !round.against.is_empty() => None,
                true => Some(Goes::Queue),
                false => Some(Goes::Reviews),
            };
            round.turns(at, next, &mut over);
        }
        round.turns(end, None, &mut over);
        over
    }
}

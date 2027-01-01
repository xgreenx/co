//! How long a row took, from its take to the last merge of its requests, and what it waited for in that time, as the log
//! of its task tells.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ops::Range,
    sync::Arc,
};

use crate::task::Of;
use co_core::{
    Body,
    ChangeName,
    Decision,
    Event,
    Sha,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use super::{
    Entry,
    Task,
    Voice,
};

/// What a stretch of a row's time went to. The later one stands where two fall together: a row of which one request waits
/// for its merge and another for its reviews is in review.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Goes {
    /// A finished change waits for a place among the open requests.
    InLine,
    /// A run of its member's own goes.
    Testing,
    /// A reviewer asked for changes, and its author has not called the reviewers again.
    Mending,
    /// Its member reviews a request of somebody else or helps with it. It rests the member's own work alone: a wait goes on beside it.
    Helping,
    /// A run waits for its turn.
    InQueue,
    /// A request with every approve waits for its merge.
    ReadyToMerge,
    /// The reviewers were called to a commit, and not every approve is in, nor did anybody ask for changes.
    InReview,
    /// Nobody can work on it: it was let go and not taken again yet, or the owner holds it.
    Waiting,
}

impl Goes {
    /// What a moment goes to that `all` of these share; none for its member's writing. Whoever tests while a change of
    /// theirs waits for a place is at work on the next one.
    fn shared(all: &BTreeSet<Goes>) -> Option<Goes> {
        let last = all.last().copied()?;
        let works = last == Goes::Testing && all.contains(&Goes::InLine);
        (!works).then_some(last)
    }
}

/// A stretch and what it went to.
pub type Stretch = (Range<Timestamp>, Goes);

/// What the member's own part of a row's time went to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// All that the records name nothing for.
    pub writing: SignedDuration,
    /// Its runs, from their turns on.
    pub tests: SignedDuration,
    /// The wait for a place among the open requests.
    pub place: SignedDuration,
    /// The mends that a review asked for.
    pub mends: SignedDuration,
}

impl Work {
    /// The whole of it.
    pub fn whole(&self) -> SignedDuration {
        self.writing + self.tests + self.place + self.mends
    }
}

/// How long a row took and what that time went to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    /// Its member's own part: until its requests are ready, and each mend after a review.
    pub work: Work,
    /// The wait for the reviews, from the call to them on.
    pub reviews: SignedDuration,
    /// The wait for a run's turn and for the merge.
    pub queue: SignedDuration,
    /// The time in which nobody could work on it, or its member helped another in place of its own work: it counts as used
    /// for nobody.
    pub parked: SignedDuration,
}

/// A row's clock as of its last turn: what its time went to until then, and what it goes to since. It stays the same
/// while nothing turns, however long that lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turned {
    /// What the time went to until `at`.
    pub before: Clock,
    /// When it last turned to another part: the take, or the start or end of a wait.
    pub at: Timestamp,
    /// What it goes to since: its member's own work where none.
    pub since: Option<Goes>,
}

impl Turned {
    /// What the time went to until `end`.
    pub fn until(&self, end: Timestamp) -> Clock {
        let mut clock = self.before;
        *clock.part(self.since) += end.duration_since(self.at);
        clock
    }
}

impl Clock {
    /// What the time of `whole` went to: work, but for what `stretches` tell.
    pub fn over(whole: &Range<Timestamp>, stretches: &[Stretch]) -> Clock {
        Clock::turned(whole, stretches).until(whole.end)
    }

    /// The same as of the last turn within `whole`.
    pub fn turned(whole: &Range<Timestamp>, stretches: &[Stretch]) -> Turned {
        let within = |at: &Timestamp| *at > whole.start && *at < whole.end;
        let ends = stretches
            .iter()
            .flat_map(|(range, _)| [range.start, range.end]);
        let mut marks: BTreeSet<Timestamp> = ends.filter(within).collect();
        marks.insert(whole.start);
        let goes = |from: &Timestamp| {
            let over = stretches.iter().filter(|(range, _)| range.contains(from));
            Goes::shared(&over.map(|(_, goes)| *goes).collect())
        };
        let mut before = Clock::default();
        for (from, to) in marks.iter().zip(marks.iter().skip(1)) {
            *before.part(goes(from)) += to.duration_since(*from);
        }
        let at = marks.last().copied().unwrap_or(whole.start);
        Turned {
            before,
            at,
            since: goes(&at),
        }
    }

    /// The time used.
    pub fn used(&self) -> SignedDuration {
        self.work.whole() + self.reviews + self.queue
    }

    fn part(&mut self, goes: Option<Goes>) -> &mut SignedDuration {
        match goes {
            None => &mut self.work.writing,
            Some(Goes::Testing) => &mut self.work.tests,
            Some(Goes::InLine) => &mut self.work.place,
            Some(Goes::Mending) => &mut self.work.mends,
            Some(Goes::InQueue | Goes::ReadyToMerge) => &mut self.queue,
            Some(Goes::InReview) => &mut self.reviews,
            Some(Goes::Waiting | Goes::Helping) => &mut self.parked,
        }
    }
}

/// What the log of a task does not tell of a row's waits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beside {
    /// When its member's runs waited for their turns.
    pub turns: Vec<Range<Timestamp>>,
    /// When those runs went.
    pub tests: Vec<Range<Timestamp>>,
    /// When its finished change waited for a place among the open requests.
    pub places: Vec<Range<Timestamp>>,
    /// When the owner held it, or its member was at rest.
    pub held: Vec<Range<Timestamp>>,
    /// When its member reviewed requests of others or helped with them.
    pub helped: Vec<Range<Timestamp>>,
}

/// When each member reviewed requests of others or helped with them, by the member's name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Helped(BTreeMap<String, Vec<Range<Timestamp>>>);

impl Helped {
    /// How long before its verdict a review counts at most: whoever is called to one that nobody else can give may be away
    /// for hours before they begin. A help counts no longer: its time is the helper's own word.
    const LONGEST: SignedDuration = SignedDuration::from_mins(30);

    /// The reviews that ended with a verdict from `since` on and the helps told since, by the logs of `tasks`. A review
    /// that does not say when it was taken is left out.
    pub fn of<'t>(tasks: impl IntoIterator<Item = &'t Task>, since: Timestamp) -> Helped {
        let mut helped = Helped::default();
        for task in tasks {
            let late = task.events.iter().rev();
            let late = late.take_while(|event| Timestamp::from(event.at) >= since);
            for event in late {
                let end = Timestamp::from(event.at);
                let (name, from) = match &event.body {
                    Body::Verdict(verdict) => {
                        let Some(taken) = verdict.taken else {
                            continue;
                        };
                        let member = task.member_id(&event.session);
                        let name = match verdict.name.is_empty() {
                            true => task.names.get(member).map_or(member, String::as_str),
                            false => &verdict.name,
                        };
                        (name, Timestamp::from(taken))
                    }
                    Body::PrHelped(help) => {
                        let took = SignedDuration::from_mins(help.help.minutes.into());
                        (help.help.name.as_str(), end - took)
                    }
                    _ => continue,
                };
                let own = helped.0.entry(name.to_owned()).or_default();
                own.push(from.max(end - Helped::LONGEST)..end);
            }
        }
        helped
    }

    /// Those of the member that took `row` of `task`.
    pub fn beside(&self, task: &Task, row: &str) -> Vec<Range<Timestamp>> {
        let take = task.row_takes.get(row);
        let own = take.and_then(|take| self.0.get(&take.name));
        own.cloned().unwrap_or_default()
    }
}

/// A row that its member ended, with its result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended<'t> {
    /// Its short name.
    pub row: &'t str,
    /// When somebody first took it.
    pub took: Timestamp,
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
    against: BTreeSet<Voice<'t>>,
    /// Whether its author called the reviewers, which is the author's own approve; at a commit without one its first
    /// approve is all that the log tells.
    called: bool,
    /// Whether a reviewer ever asked for changes: what its author does on it since is a mend.
    mended: bool,
    /// What the request waits for, and since when; none while its author writes.
    waits: Option<(Goes, Timestamp)>,
}

impl Round<'_> {
    /// What it goes to while its author works on it.
    fn works(&self) -> Option<Goes> {
        self.mended.then_some(Goes::Mending)
    }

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
            Body::Finished(finished)
                if finished.dropped.is_none() && week.contains(&event.at.into()) =>
            {
                let requests = self.settled.iter().filter(|(pr, _)| {
                    self.merged(*pr)
                        && self.rows_of(*pr, Of::Work).contains(&finished.row)
                });
                let merges = requests.map(|(_, settled)| Timestamp::from(settled.at));
                // A repair of the row merges after its end and is none of its time.
                let merged = merges.filter(|merged| *merged <= event.at.into()).max()?;
                Some(Ended {
                    row: &finished.row,
                    took: self
                        .first_take(&finished.row)
                        .filter(|took| *took < merged)?,
                    merged,
                    at: event.at.into(),
                })
            }
            _ => None,
        });
        ended.collect()
    }

    /// When somebody first took `row`; none for one that nobody did.
    fn first_take(&self, row: &str) -> Option<Timestamp> {
        let mut takes = self.events_of(row);
        takes.find_map(|(_, event)| {
            matches!(event.body, Body::Taken(_)).then(|| event.at.into())
        })
    }

    /// What the time `whole` of `row` went to; `beside` holds the waits that the log does not tell.
    pub fn clock(&self, row: &str, whole: &Range<Timestamp>, beside: &Beside) -> Clock {
        self.turned(row, whole, beside).until(whole.end)
    }

    /// The same as of its last turn within `whole`.
    pub fn turned(&self, row: &str, whole: &Range<Timestamp>, beside: &Beside) -> Turned {
        let until = whole.end;
        let mut let_go = None;
        let told = [
            (&beside.turns, Goes::InQueue),
            (&beside.tests, Goes::Testing),
            (&beside.places, Goes::InLine),
            (&beside.held, Goes::Waiting),
            (&beside.helped, Goes::Helping),
        ];
        let told = told.into_iter().flat_map(|(ranges, goes)| {
            ranges.iter().map(move |range| (range.clone(), goes))
        });
        let mut stretches: Vec<Stretch> = told.collect();
        for (_, event) in self.events_of(row) {
            match &event.body {
                Body::Taken(_) => {
                    if let Some(since) = let_go.take() {
                        stretches.push((since..Timestamp::from(event.at), Goes::Waiting));
                    }
                }
                Body::Left(_) => let_go = Some(Timestamp::from(event.at)),
                _ => {}
            }
        }
        stretches.extend(let_go.map(|since| (since..until, Goes::Waiting)));
        for pr in self.requests_of(row, Of::Work) {
            match self.join_of(pr, row) {
                Some(join) if !self.prs.contains_key(pr) => {
                    // Its log tells nothing of the reviews: its own part was over once the change went in.
                    stretches
                        .push((join.at.into()..self.end_of(pr, until), Goes::Waiting));
                }
                _ => stretches.extend(self.waited(pr, until)),
            }
        }

        Clock::turned(whole, &stretches)
    }

    /// The rows of the take that gave `row` last: one member's takes that stand side by side in the log, itself among them.
    pub fn taken_with<'t>(&'t self, row: &str) -> Vec<&'t str> {
        let mut takes = self.events_of(row).rev();
        let Some((last, take)) =
            takes.find(|(_, event)| matches!(event.body, Body::Taken(_)))
        else {
            return Vec::new();
        };
        let beside = |event: &'t Arc<Event>| match &event.body {
            Body::Taken(taken) if event.session == take.session => {
                Some(taken.row.as_str())
            }
            _ => None,
        };
        let (before, after) = self.events.split_at(last);
        let mut rows: Vec<&str> = before.iter().rev().map_while(beside).collect();
        rows.reverse();
        rows.extend(after.iter().map_while(beside));
        rows
    }

    /// When `pr` merged or closed, at the latest `until`.
    fn end_of(&self, pr: &ChangeName, until: Timestamp) -> Timestamp {
        self.settled
            .get(pr)
            .map_or(until, |settled| until.min(settled.at.into()))
    }

    /// What `pr` waited for, stretch by stretch, until its end or `until`.
    fn waited(&self, pr: &ChangeName, until: Timestamp) -> Vec<Stretch> {
        let end = self.end_of(pr, until);
        let author = self.self_reviewer(pr);
        let own = |entry: &Entry<'_>| self.voice(entry).is_authors(author);
        let thread = self.thread(&pr.into());
        let own_approves = thread.iter().filter(|entry| own(entry));
        let own_approves = own_approves.filter_map(|entry| entry.verdict());
        let own_approves: BTreeSet<Option<&Sha>> = own_approves
            .filter(|verdict| verdict.decision == Decision::Approve)
            .map(|verdict| verdict.sha.as_ref())
            .collect();
        let mut over = Vec::new();
        let mut round = Round::default();
        for entry in &thread {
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
                round.called = !own_approves.contains(&round.sha);
                round.turns(at, round.works(), &mut over);
            }
            if verdict.decision != Decision::Approve {
                round.against.insert(self.voice(entry));
                round.mended |= !own(entry);
                round.turns(at, round.works(), &mut over);
                continue;
            }
            round.against.remove(&self.voice(entry));
            match own(entry) {
                true => round.called = true,
                false => drop(round.approved.insert(verdict.role.as_str())),
            }
            let every = |group: &Vec<String>| {
                group
                    .iter()
                    .any(|role| round.approved.contains(role.as_str()))
            };
            let next = match verdict.required.iter().all(every) {
                _ if !round.against.is_empty() => round.works(),
                true => Some(Goes::ReadyToMerge),
                false if round.called => Some(Goes::InReview),
                false => round.works(),
            };
            round.turns(at, next, &mut over);
        }
        round.turns(end, None, &mut over);
        over
    }
}

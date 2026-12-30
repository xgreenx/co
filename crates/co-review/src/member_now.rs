//! How a member stands now: at a look, at work or free, and what stops each of its rows.

use std::{
    cmp::Reverse,
    fmt,
};

use co_core::Doing;
use co_store::{
    Stage,
    Wait,
    order::Subtask,
    roster::Rest,
};
use jiff::Timestamp;

use crate::{
    allowance::{
        Bounds,
        InWork,
    },
    at_work::AtRest,
    free::FreeRow,
};

/// What a row waits for that leaves its member nothing to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WaitsFor {
    /// What its plan says.
    Plan(Wait),
    /// Other work, by how far it is.
    Work,
    /// Its review.
    Review,
    /// Its merge.
    Merge,
    /// A version that serves it.
    Version,
    /// The end that its merge brings.
    End,
    /// Its member, to mark its request ready.
    Ready,
}

impl WaitsFor {
    /// Those of a row at `stage` whose plan has it wait for `wait`; none as `stage` where nobody told it.
    pub(crate) fn of(wait: Option<Wait>, stage: Option<Stage>) -> WaitsFor {
        match (wait, stage) {
            (Some(wait @ Wait::For(_)), _)
            | (Some(wait @ Wait::State(_)), None | Some(Stage::Stopped)) => {
                WaitsFor::Plan(wait)
            }
            (_, Some(Stage::Waiting | Stage::NotStarted)) => WaitsFor::Work,
            (_, Some(Stage::ReadyToMerge)) => WaitsFor::Merge,
            (_, Some(Stage::Unreleased)) => WaitsFor::Version,
            (_, Some(Stage::Merged | Stage::Live)) => WaitsFor::End,
            (_, Some(Stage::Working)) => WaitsFor::Ready,
            (_, Some(Stage::InReview)) | (None, None | Some(Stage::Stopped)) => {
                WaitsFor::Review
            }
        }
    }
}

impl fmt::Display for WaitsFor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WaitsFor::Plan(Wait::For(needed)) => {
                let names: Vec<String> = needed.iter().map(ToString::to_string).collect();
                return f.write_str(&names.join(" and "));
            }
            WaitsFor::Plan(Wait::State(_)) | WaitsFor::Work => "other work",
            WaitsFor::Review => "its review",
            WaitsFor::Merge => "its merge",
            WaitsFor::Version => "a version",
            WaitsFor::End => "its end",
            WaitsFor::Ready => "you to mark it ready",
        })
    }
}

/// An unfinished row that a member alone owns.
#[derive(Clone, Debug)]
pub(crate) struct OwnRow {
    /// The row, with its task.
    pub(crate) row: FreeRow,
    /// What it waits for, whatever the owner's hold says; none for one that leaves its member something to write.
    pub(crate) waits: Option<WaitsFor>,
    /// Why its member stays with it although it waits; none for one that frees its member.
    pub(crate) stays: Option<Stay>,
    /// Whether the owner's hold stops it.
    pub(crate) held: bool,
}

impl OwnRow {
    /// Whether its member can work on it now.
    pub(crate) fn ready(&self) -> bool {
        self.waits.is_none() && !self.held
    }

    /// What stops it, in words; none for one that its member can work on now.
    pub(crate) fn stopped_by(&self) -> Option<String> {
        match self.held {
            true => Some("the end of the stop".to_owned()),
            false => self.waits.as_ref().map(ToString::to_string),
        }
    }
}

/// Why a member stays with a row that waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stay {
    /// The row waits for a run.
    Run,
    /// It waits for somebody else, and until then its member stays.
    Until(Timestamp),
}

/// A row that a member let go a moment ago for an answer.
#[derive(Clone, Debug)]
pub(crate) struct Parked {
    /// The row, with its task.
    pub(crate) row: FreeRow,
    /// Whether it still waits.
    pub(crate) waits: bool,
    /// Whether the owner's hold stops it.
    pub(crate) held: bool,
    /// Until then its member stays with it.
    pub(crate) until: Timestamp,
}

/// What a member has in one open task.
#[derive(Clone, Debug)]
pub(crate) struct OwnRows {
    /// The id of the task.
    pub(crate) task: String,
    /// Whether the task is paused.
    pub(crate) paused: bool,
    /// Its rows, in the plan's order.
    pub(crate) rows: Vec<OwnRow>,
    /// How many of its pull requests are open.
    pub(crate) requests: usize,
    /// How many of those hold work and name no row.
    pub(crate) rowless: usize,
}

impl OwnRows {
    /// Its rows that `can` go on, none where its requests without a row may be for all of them: nothing tells which of
    /// them those are for.
    fn begun(&self, can: impl Fn(&OwnRow) -> bool) -> Vec<&FreeRow> {
        let rows = self.rows.iter().filter(|own| can(own));
        let rows: Vec<&FreeRow> = rows.map(|own| &own.row).collect();
        match rows.len() > self.rowless {
            true => rows,
            false => Vec::new(),
        }
    }

    /// How many rows it can work on now: each open pull request that names no row takes one off those that are ready.
    pub(crate) fn to_start(&self) -> usize {
        self.ready().saturating_sub(self.rowless)
    }

    /// How many of its rows leave the member something to write.
    pub(crate) fn ready(&self) -> usize {
        self.rows.iter().filter(|own| own.ready()).count()
    }
}

/// How a member stands now, by the logs and the plans of the open tasks and by the roster.
#[derive(Clone, Debug)]
pub struct MemberNow {
    /// What it has in each open task, but for those where it has nothing.
    pub(crate) tasks: Vec<OwnRows>,
    /// The rows that it let go so lately that it stays with them.
    pub(crate) parked: Vec<Parked>,
    /// What it may hold.
    pub(crate) bounds: Bounds,
    /// The rest that it was put to, with rows of its own or without.
    pub put_to_rest: Option<Rest>,
}

impl MemberNow {
    /// What it does now, as an offer reads it.
    pub fn doing(&self) -> Doing {
        match self.in_work().rows.is_empty() {
            false => Doing::Works,
            true => Doing::Free,
        }
    }

    /// Whether it has no row to work on now, of a paused task either.
    pub fn rests(&self) -> bool {
        self.tasks.iter().all(|own| own.to_start() == 0)
    }

    /// Whether a pull request of it is open, a draft too, in a task that is not paused.
    pub fn has_request(&self) -> bool {
        self.going().any(|own| own.requests > 0)
    }

    /// What it has in work, nothing of a paused task or under the owner's hold: a row with an open pull request, a held
    /// one and one that waits don't count, but for one that it stays with. Nothing tells which row a pull request without
    /// one is for, so it takes off the largest.
    pub(crate) fn in_work(&self) -> InWork {
        let of = |own: &OwnRows| {
            let stays = |own: &&OwnRow| own.stays.is_some() && !own.held;
            let ready = own.rows.iter().filter(|own| own.ready());
            let mut ready: Vec<&OwnRow> = ready.collect();
            ready.sort_by_key(|own| Reverse(InWork::weight(&own.row.row)));
            let rows = ready.into_iter().skip(own.rowless);
            let rows = rows.chain(own.rows.iter().filter(stays));
            rows.map(|own| own.row.clone()).collect::<Vec<_>>()
        };
        let parked = self.parked.iter().filter(|one| one.waits && !one.held);
        let parked: Vec<FreeRow> = parked.map(|one| one.row.clone()).collect();
        let ids = parked
            .iter()
            .map(|one| (one.task.clone(), one.row.id().to_owned()));
        InWork {
            parked: ids.collect(),
            rows: self.going().flat_map(of).chain(parked).collect(),
            bounds: self.bounds,
        }
    }

    /// The rows of its own that it can work on now, none of a paused task. Where some of its open pull requests name no
    /// row, those of a task with more ready rows than such requests are all here.
    pub(crate) fn to_start(&self) -> impl Iterator<Item = &FreeRow> {
        self.going().flat_map(|own| own.begun(OwnRow::ready))
    }

    /// The rows whose member has to know what it did for them: those it can work on now, as if no hold of the owner's stood,
    /// and those it stays with.
    pub(crate) fn remembered(&self) -> impl Iterator<Item = &FreeRow> {
        self.going()
            .flat_map(|own| own.begun(|own| own.waits.is_none() || own.stays.is_some()))
    }

    /// When it stays no more with each row that waits for somebody else.
    pub(crate) fn stays_end(&self) -> impl Iterator<Item = Timestamp> {
        let own = self.going().flat_map(|own| &own.rows);
        let own = own.filter_map(|own| match own.stays? {
            Stay::Until(end) => Some(end),
            Stay::Run => None,
        });
        own.chain(self.parked.iter().map(|one| one.until))
    }

    /// Its open pieces that leave it nothing to write, each with what it waits for.
    pub fn at_rest(&self) -> AtRest {
        let rows = self.tasks.iter().flat_map(|own| &own.rows);
        let waits =
            rows.filter_map(|own| Some((own.row.row.id().to_owned(), own.stopped_by()?)));
        AtRest(waits.collect())
    }

    /// What `row` of its own waits for before the member goes on; none where the move is the member's, and for a row that it
    /// does not have.
    pub(crate) fn waits_for(&self, row: &Subtask) -> Option<String> {
        let own = self.own(row)?;
        let is_own_move = !own.held && own.waits == Some(WaitsFor::Ready);
        own.stopped_by().filter(|_| !is_own_move)
    }

    /// Whether `row` is an unfinished one of its own.
    pub(crate) fn has(&self, row: &Subtask) -> bool {
        self.own(row).is_some()
    }

    fn own(&self, row: &Subtask) -> Option<&OwnRow> {
        let own = self
            .tasks
            .iter()
            .filter(|own| own.task == row.task.as_str());
        let mut rows = own.flat_map(|own| &own.rows);
        rows.find(|own| own.row.row.id() == row.row)
    }

    /// The points of its unfinished rows, those that wait too.
    pub(crate) fn points(&self) -> u32 {
        let rows = self.tasks.iter().flat_map(|own| &own.rows);
        rows.map(|own| InWork::weight(&own.row.row)).sum()
    }

    /// What it has in the tasks that are not paused.
    fn going(&self) -> impl Iterator<Item = &OwnRows> {
        self.tasks.iter().filter(|own| !own.paused)
    }
}

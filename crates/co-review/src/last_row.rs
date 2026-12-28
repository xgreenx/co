//! Which members have a row to work on now, and the line the leads of one with none left hear once, before it stands
//! idle.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::Arc,
};

use co_core::{
    Body,
    ChangeName,
    Event,
    LastRows,
    StaffLimits,
    TaskId,
};
use co_ledger::stages::{
    Stages,
    Standing,
};
use co_store::{
    Plan,
    Row,
    RowState,
    Stage,
    Wait,
    Waits,
    order::{
        Orders,
        Places,
        Subtask,
    },
    raised::TaskQuestions,
    roster::{
        Hold,
        Member,
        Roster,
    },
    steps::Listed,
    store::{
        ReadStore,
        StoreError,
        Write,
    },
    task::{
        Listing,
        Take,
        Task,
        Tasks,
    },
};
use jiff::Timestamp;

use crate::{
    allowance::InWork,
    at_work::{
        AtRest,
        Known,
    },
    beside::SmallRows,
    company::{
        Company,
        CompanyError,
    },
    free::FreeRow,
    plan::Ended,
};

/// A member whose open rows are all in open pull requests or wait for other rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastRow {
    /// The member's name.
    pub name: String,
    /// How many open rows it alone owns.
    pub rows: usize,
    /// How many pull requests it has open for them.
    pub prs: usize,
    /// Its rows that wait, each with why.
    pub waiting: Vec<(String, Wait)>,
    /// The free rows it can take now.
    pub free: Vec<FreeRow>,
    /// How many others of its role have no row to start either.
    pub resting: usize,
    /// The features of the task that nothing builds, `T-0002/Talk`.
    pub unbuilt: Vec<String>,
}

/// How many features without a row one line names.
const NAMED: usize = 5;

/// How many of `what` there are, `no` for none.
pub(crate) fn count(many: usize, what: &str) -> String {
    match many {
        0 => format!("no {what}"),
        1 => format!("1 {what}"),
        many => format!("{many} {what}s"),
    }
}

impl fmt::Display for LastRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} owns {}", self.name, count(self.rows, "open row"))?;
        if self.rows > 0 {
            write!(f, " and has {}; ", count(self.prs, "open pull request"))?;
        }
        if self.rows == 0 {
            f.write_str(".")?;
        } else if self.waiting.is_empty() {
            f.write_str("no other row waits for them.")?;
        } else {
            let waiting = self
                .waiting
                .iter()
                .map(|(row, wait)| format!("`{row}` {wait}"));
            write!(f, "{}.", waiting.collect::<Vec<_>>().join("; "))?;
        }
        let free = match self.free.is_empty() {
            true => "none".to_owned(),
            false => {
                let free = self
                    .free
                    .iter()
                    .map(|free| format!("{} {}", free.task, free.row.id()));
                free.collect::<Vec<_>>().join(", ")
            }
        };
        write!(f, " Free rows that fit: {free}.")?;
        if self.unbuilt.is_empty() {
            return Ok(());
        }
        let rest = match self.resting {
            1 => "1 other of its role rests".to_owned(),
            many => format!("{many} others of its role rest"),
        };
        let named = self.unbuilt.iter().take(NAMED).map(String::as_str);
        let named = named.collect::<Vec<_>>().join(", ");
        write!(f, " {rest}. Decided features without a row: {named}")?;
        match self.unbuilt.len().saturating_sub(NAMED) {
            0 => f.write_str("."),
            more => write!(f, " and {more} more."),
        }
    }
}

/// Where a member stands among those who can take a free row: fewer open points first, then whoever heard of a piece the
/// longest ago.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Turn {
    /// The points of its unfinished rows.
    points: u32,
    /// When it last heard of a piece.
    heard: Option<Timestamp>,
}

/// An open task with its plan's unfinished rows.
struct OpenTask<'r> {
    task: Arc<Task>,
    rows: Vec<Row>,
    /// The member that alone owns each of `rows`.
    owners: Vec<Option<&'r Member>>,
}

impl OpenTask<'_> {
    /// What of it, a task of `board`, is `member`'s.
    fn share(&self, member: &Member, board: &Board<'_>) -> Share<'_> {
        let owned = self.rows.iter().zip(&self.owners);
        let mine = owned.filter(|(_, owner)| {
            owner.is_some_and(|owner| owner.session == member.session)
        });
        let rows: Vec<&Row> = mine.map(|(row, _)| row).collect();
        let linked = self
            .task
            .unsettled_links()
            .filter(|(_, by)| *by == member.session);
        let linked: Vec<&ChangeName> = linked.map(|(pr, _)| pr).collect();
        let states: Vec<RowState<'_>> = rows
            .iter()
            .map(|row| board.waits.state(&self.task.id, row))
            .collect();
        let waiting: Vec<(String, Wait)> = rows
            .iter()
            .zip(&states)
            .filter_map(|(row, state)| Some((row.id().to_owned(), state.wait()?)))
            .collect();
        // One whose requests are all merged waits until its change is live: nothing is left to do on it before.
        let merged = self.task.merged_rows(None);
        let in_main =
            |row: &Row| self.task.take_of(row).is_some() && merged.contains_key(row.id());
        // Of another task's requests, those that a change of its rows went into.
        let joined = self.task.joined_open();
        let requested: BTreeSet<&str> = linked
            .iter()
            .copied()
            .chain(joined)
            .flat_map(|pr| self.task.work_in(pr))
            .map(String::as_str)
            .collect();
        // A row the plan gives it and nobody took reads ready beside its own request.
        let asked = |row: &Row| requested.contains(row.id());
        let by_log = |row: &Row, state: &RowState<'_>| {
            matches!(state, RowState::Taken(_) | RowState::Ready(_))
                && !in_main(row)
                && !asked(row)
        };
        let ready = rows.iter().zip(&states).filter(|(row, state)| {
            let told = board.writes(&self.task, row);
            told.unwrap_or_else(|| by_log(row, state))
        });
        Share {
            ready: ready.map(|(row, _)| *row).collect(),
            rows,
            prs: linked.len(),
            rowless: linked
                .iter()
                .filter(|pr| self.task.rows_of(**pr).is_empty())
                .count(),
            waiting,
        }
    }
}

/// A member's part of one task.
struct Share<'p> {
    /// The unfinished rows it alone owns.
    rows: Vec<&'p Row>,
    /// Those that wait, each with why.
    waiting: Vec<(String, Wait)>,
    /// Its rows that leave it something to write.
    ready: Vec<&'p Row>,
    /// How many of its pull requests are open.
    prs: usize,
    /// How many of those name no row.
    rowless: usize,
}

impl Share<'_> {
    /// How many rows it can work on now: each open pull request that names no row takes one off those that are ready.
    fn to_start(&self) -> usize {
        self.ready.len().saturating_sub(self.rowless)
    }
}

/// Every task of one read, with the orders written over them.
pub(crate) struct Open {
    listing: Listing,
    orders: Orders,
}

impl Open {
    /// Those `tasks` has, a write included.
    pub(crate) fn of(tasks: &impl Tasks) -> Result<Open, CompanyError> {
        Ok(Open {
            listing: tasks.tasks()?,
            orders: Orders::of(tasks)?,
        })
    }

    /// The tasks.
    pub(crate) fn tasks(&self) -> &[Arc<Task>] {
        &self.listing.tasks
    }
}

/// The members whose rows a board tells apart, with what each may hold.
#[derive(Clone, Copy)]
pub(crate) struct Crew<'r> {
    members: &'r [Member],
    allowance: u8,
    /// The owner's hold.
    hold: Option<&'r Hold>,
}

impl<'r> Crew<'r> {
    /// Those of `roster`, each with up to `allowance` points in work.
    pub(crate) fn of(roster: &'r Roster, allowance: u8) -> Crew<'r> {
        Crew {
            members: roster.members(),
            allowance,
            hold: roster.hold.as_ref(),
        }
    }

    /// Those, as if no hold of the owner's stood.
    pub(crate) fn past_hold(self) -> Crew<'r> {
        Crew { hold: None, ..self }
    }
}

/// The open tasks as one read has them, in the order of the company's list.
pub(crate) struct Board<'r> {
    tasks: Vec<OpenTask<'r>>,
    /// The tasks with an open last look, closed ones too.
    looked: Vec<Arc<Task>>,
    /// What their rows wait for.
    pub(crate) waits: Waits,
    /// The place of each row in the one order they are offered in.
    pub(crate) places: Places,
    /// The points that a member may hold.
    pub(crate) allowance: u8,
    hold: Option<&'r Hold>,
    /// The rows with steps; none where a row is offered without them too.
    listed: Option<Listed>,
    /// How far the rows are, where somebody told it.
    stages: Option<Stages>,
}

impl<'r> Board<'r> {
    /// The open ones of `listing`, each with the plan that `text` reads for its id and its owners among `crew`,
    /// with the questions as `told` tells them.
    pub(crate) fn of(
        crew: Crew<'r>,
        Open {
            mut listing,
            orders,
        }: Open,
        plan: impl Fn(&str) -> Result<Arc<Plan>, StoreError>,
        told: &TaskQuestions,
    ) -> Result<Board<'r>, StoreError> {
        let Crew {
            members,
            allowance,
            hold,
        } = crew;
        listing
            .tasks
            .sort_by(|one, other| orders.by_task(one, other));
        let waits = Waits::of(&listing.tasks, plan, told)?;
        let looked = listing.tasks.iter();
        let looked = looked.filter(|task| task.looked_rows().next().is_some());
        let looked = looked.cloned().collect();
        let open = listing.tasks.into_iter().filter(|task| task.open());
        let sole = |row: &Row| {
            let mut owners = members.iter().filter(|one| row.owned_by(&one.name));
            owners.next().filter(|_| owners.next().is_none())
        };
        let read = |task: Arc<Task>| {
            let rows = waits
                .rows(&task.id)
                .iter()
                .filter(|row| row.unfinished())
                .cloned();
            let rows: Vec<Row> = rows.collect();
            // One that somebody looks at live counts among nobody's rows.
            let built =
                |row: &Row| sole(row).filter(|_| task.open_look(row.id()).is_none());
            let owners = rows.iter().map(built).collect();
            OpenTask { task, rows, owners }
        };
        let tasks: Vec<OpenTask<'_>> = open.map(read).collect();
        let places =
            orders.places(tasks.iter().map(|open| (&*open.task, open.rows.clone())));
        Ok(Board {
            tasks,
            looked,
            waits,
            places,
            allowance,
            hold,
            listed: None,
            stages: None,
        })
    }

    /// The same, where a row that is not among `listed` is offered to nobody.
    pub(crate) fn offering(self, listed: Option<Listed>) -> Board<'r> {
        Board { listed, ..self }
    }

    /// The same with how far its rows are.
    pub(crate) fn told(self, stages: Option<Stages>) -> Board<'r> {
        Board { stages, ..self }
    }

    /// Runs `check` over this board as if no hold of the owner's stood.
    pub(crate) fn without_hold<T>(&mut self, check: impl FnOnce(&Board<'r>) -> T) -> T {
        let hold = self.hold.take();
        let answer = check(self);
        self.hold = hold;
        answer
    }

    /// How far `row` of `task` is; none where nobody told it.
    fn standing(&self, task: &Task, row: &Row) -> Option<&Standing> {
        let subtask = Subtask {
            task: task.id.parse().ok()?,
            row: row.id().to_owned(),
        };
        self.stages.as_ref()?.rows.get(&subtask)
    }

    /// Whether `row` of `task` leaves its member something to write now; none where nobody told it, as of a stopped row on
    /// a board that no hold counts on.
    fn writes(&self, task: &Task, row: &Row) -> Option<bool> {
        let standing = self.standing(task, row)?;
        let past = self.hold.is_none() && standing.stage == Stage::Stopped;
        standing.writes.filter(|_| !past)
    }

    /// The open pieces of `member` that leave it nothing to write, each with what it waits for.
    pub(crate) fn at_rest(&self, member: &Member) -> AtRest {
        let of = |open: &OpenTask<'_>| {
            let share = open.share(member, self);
            let rests = share.rows.iter().filter(|row| !share.ready.contains(row));
            let named = rests.map(|row| {
                let stage = self
                    .standing(&open.task, row)
                    .map(|standing| standing.stage);
                let first = share.waiting.iter().find(|(id, _)| id == row.id());
                if stage != Some(Stage::Stopped)
                    && let Some((_, Wait::For(needed))) = first
                {
                    let names: Vec<String> =
                        needed.iter().map(ToString::to_string).collect();
                    return (row.id().to_owned(), names.join(" and "));
                }
                let waits = match stage {
                    Some(Stage::Stopped) => "the end of the stop",
                    Some(Stage::Waiting | Stage::NotStarted) => "other work",
                    Some(Stage::ReadyToMerge) => "its merge",
                    Some(Stage::Unreleased) => "a version",
                    Some(Stage::Merged | Stage::Live) => "its last look",
                    Some(Stage::InReview) => "its review",
                    Some(Stage::Working) => "you to mark it ready",
                    None if first.is_some() => "other work",
                    None => "its review",
                };
                (row.id().to_owned(), waits.to_owned())
            });
            named.collect::<Vec<_>>()
        };
        AtRest(self.tasks.iter().flat_map(of).collect())
    }

    /// Whether `row` of `task` has the steps that an offer needs.
    pub(crate) fn listed(&self, task: &Task, row: &Row) -> bool {
        self.listed
            .as_ref()
            .is_none_or(|listed| listed.has(&task.id, row.id()))
    }

    /// Whether `row` of `task` may be offered at all: it has points, and steps where they are asked for, and the owner's
    /// hold lets it go on.
    fn offered(&self, task: &Task, row: &Row) -> bool {
        row.points.is_some() && self.listed(task, row) && self.goes_on(task, row)
    }

    /// Whether the owner's hold lets `row` of `task` go on.
    pub(crate) fn goes_on(&self, task: &Task, row: &Row) -> bool {
        self.hold.is_none_or(|hold| !hold.stops(task, row))
    }

    /// The rows of [`FreeRow::among`] that wait for nothing and may be [offered](Board::offered) to `member`, none while it
    /// has something in work, those of each task as [`Orders::by_row`] has them.
    pub(crate) fn free(
        &self,
        member: &Member,
        limits: &StaffLimits,
        staff: Option<&Roster>,
    ) -> Vec<FreeRow> {
        let in_work = self.in_work(member);
        let of = |open: &OpenTask<'_>| {
            let rows = FreeRow::among(member, &open.rows, &open.task, limits, staff);
            let free = rows
                .filter(|row| in_work.rows.is_empty() && self.offered(&open.task, row))
                .filter(|row| self.waits.state(&open.task.id, row).ready())
                .map(|row| FreeRow::of(&open.task, row));
            free.collect::<Vec<FreeRow>>()
        };
        self.in_order(self.tasks.iter().flat_map(of))
    }

    /// Whether a pull request of `member` is open, a draft too, in a task that is not paused.
    pub(crate) fn has_request(&self, member: &Member) -> bool {
        let mut going = self.tasks.iter().filter(|open| open.task.paused.is_none());
        going.any(|open| open.share(member, self).prs > 0)
    }

    /// Whether a request for `one` is open, whoever linked it, or one that its change went into.
    pub(crate) fn has_open_request(&self, one: &FreeRow) -> bool {
        let open = self.tasks.iter().find(|open| open.task.id == one.task);
        open.is_some_and(|open| {
            let mut rows = open.task.awaited().flat_map(|pr| open.task.rows_of(pr));
            rows.any(|row| row == one.row.id())
        })
    }

    /// What `member` has in work, nothing of a paused task or under the owner's hold: a row with an open pull request, a
    /// held one and one that waits don't count. Nothing tells which row a pull request without one is for, so it takes off the largest.
    pub(crate) fn in_work(&self, member: &Member) -> InWork {
        let going = self.tasks.iter().filter(|open| open.task.paused.is_none());
        let of = |open: &OpenTask<'_>| {
            let share = open.share(member, self);
            let (mut ready, rowless) = (share.ready, share.rowless);
            ready.retain(|row| self.goes_on(&open.task, row));
            ready.sort_by_key(|row| Reverse(InWork::weight(row)));
            let rows = ready
                .into_iter()
                .skip(rowless)
                .map(|row| FreeRow::of(&open.task, row));
            rows.collect::<Vec<_>>()
        };
        InWork {
            rows: going.flat_map(of).collect(),
            allowance: self.allowance,
            look: self.looks(member),
        }
    }

    /// The rows of its own that `member` can work on now, none of a paused task. Where some of its open pull requests
    /// name no row, those of a task with more ready rows than such requests are all here: nothing tells which of them
    /// the requests are for. Those of each task go as [`Orders::by_row`] has them.
    pub(crate) fn to_start(&self, member: &Member) -> Vec<FreeRow> {
        let of = |open: &OpenTask<'_>| {
            let share = open.share(member, self);
            let mut ready = if share.to_start() > 0 {
                share.ready
            } else {
                Vec::new()
            };
            ready.retain(|row| self.goes_on(&open.task, row));
            let rows = ready.into_iter().map(|row| FreeRow::of(&open.task, row));
            rows.collect::<Vec<_>>()
        };
        let going = self.tasks.iter().filter(|open| open.task.paused.is_none());
        self.in_order(going.flat_map(of))
    }

    /// `rows` in the one order they are offered in.
    fn in_order(&self, rows: impl Iterator<Item = FreeRow>) -> Vec<FreeRow> {
        let mut rows: Vec<FreeRow> = rows.collect();
        rows.sort_by_cached_key(|one| self.places.of(&one.task, &one.row));
        rows
    }

    /// The open task `id` with the unfinished rows of its plan.
    pub(crate) fn planned(&self, id: &str) -> Option<(&Task, &[Row])> {
        let open = self.tasks.iter().find(|open| open.task.id == id)?;
        Some((&*open.task, &*open.rows))
    }

    /// Whether `member` gave `one` back as the last who let it go.
    pub(crate) fn gave_back(&self, one: &FreeRow, member: &Member) -> bool {
        let open = self.tasks.iter().find(|open| open.task.id == one.task);
        open.is_some_and(|open| open.task.gave_back(one.row.id(), &member.name))
    }

    /// The take that wrote the owner cell of `one`; none where the plan names its owner itself.
    pub(crate) fn take(&self, one: &FreeRow) -> Option<&Take> {
        let open = self.tasks.iter().find(|open| open.task.id == one.task)?;
        open.task.take_of(&one.row)
    }

    /// The rows that are free for a role, wait for nothing and may be [offered](Board::offered), each with its task, but
    /// for those of a paused task.
    pub(crate) fn vacant(&self) -> impl Iterator<Item = (&Arc<Task>, &Row)> {
        let goes_on = self.tasks.iter().filter(|open| open.task.paused.is_none());
        let rows = goes_on.flat_map(|open| open.rows.iter().map(|row| (&open.task, row)));
        rows.filter(|(task, row)| {
            self.offered(task, row)
                && row.free_for().is_some()
                && self.waits.state(&task.id, row).ready()
        })
    }

    /// What the logs of its tasks hold, each line with its task.
    pub(crate) fn events(&self) -> impl Iterator<Item = (&str, &Event)> {
        let tasks = self.tasks.iter().map(|open| &open.task);
        tasks.flat_map(|task| task.events.iter().map(|event| (task.id.as_str(), event)))
    }

    /// The points of the unfinished rows that `member` alone owns, those that wait too.
    fn points(&self, member: &Member) -> u32 {
        let shares = self.tasks.iter().map(|open| open.share(member, self));
        shares
            .flat_map(|share| share.rows)
            .map(InWork::weight)
            .sum()
    }

    /// Whether `member` has no row to work on now, of whatever task, and no last look.
    fn rests(&self, member: &Member) -> bool {
        let to_start = |open: &OpenTask| open.share(member, self).to_start();
        !self.looks(member) && self.tasks.iter().all(|open| to_start(open) == 0)
    }

    /// Whether `member` has the last look at a row, of whatever task, a closed one too, that neither the owner's hold nor a
    /// person holds.
    pub(crate) fn looks(&self, member: &Member) -> bool {
        self.looked.iter().any(|task| {
            let held = |row: &str| {
                let mut rows = self.waits.rows(&task.id).iter();
                self.hold.is_some_and(|hold| hold.holds(&task.id, row))
                    || rows.any(|one| {
                        one.id() == row && !one.closed() && one.on_hold().is_some()
                    })
            };
            let mut looks = task.looked_rows().filter(|row| !held(row));
            looks.any(|row| {
                let look = task.open_look(row);
                let holder = look.and_then(|look| look.holder.as_ref());
                holder.is_some_and(|one| one.member == member.session)
            })
        })
    }

    /// Whether the leads heard already that `member` has no row after `rows`.
    fn said(&self, member: &Member, rows: &BTreeSet<String>) -> bool {
        self.events()
            .filter_map(|(_, event)| match &event.body {
                Body::LastRows(last) if last.member == member.session => Some(&last.rows),
                _ => None,
            })
            .any(|said| rows.is_subset(said))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Those of `roster`.
    pub(crate) fn crew<'r>(&self, roster: &'r Roster) -> Crew<'r> {
        Crew::of(roster, self.config.routing.allowance)
    }

    /// The rows with steps that `store` holds, of those of `open`; none where a row is offered without them too.
    pub(crate) fn listed(&self, store: &impl Tasks, open: &Open) -> Option<Listed> {
        let tasks = open.tasks().iter().map(|task| &**task);
        self.config
            .routing
            .asks_steps
            .then(|| Listed::of(store, tasks))
    }

    /// The open tasks as the store has them, with the owners of their rows among `roster`. A turn's end waits
    /// for it, so it reads the store's index and files and starts no git: a take checks what is committed.
    pub(crate) fn board<'r>(
        &self,
        roster: &'r Roster,
    ) -> Result<Board<'r>, CompanyError> {
        let store = self.store.as_ref();
        let open = Open::of(store)?;
        let told = self.questions_of(open.tasks())?;
        let plan = |id: &str| store.plan(id);
        let listed = self.listed(store, &open);
        let board = Board::of(self.crew(roster), open, plan, &told)?;
        Ok(board.offering(listed).told(self.stages.stages()))
    }

    /// The open tasks of `open` under `write`, with the owners of their rows among `roster` and the questions and the
    /// stages as `known` tells them.
    pub(crate) fn board_of<'r>(
        &self,
        write: &Write<'_>,
        open: Open,
        roster: &'r Roster,
        known: Known,
    ) -> Result<Board<'r>, CompanyError> {
        let listed = self.listed(write, &open);
        let plan = |id: &str| write.plan(id);
        let board = Board::of(self.crew(roster), open, plan, &known.questions)?;
        Ok(board.offering(listed).told(known.stages))
    }

    /// The open tasks as `write` holds them, with the owners of their rows among `roster` and the questions and the
    /// stages as `known` tells them.
    pub(crate) fn board_in<'r>(
        &self,
        write: &Write<'_>,
        roster: &'r Roster,
        known: Known,
    ) -> Result<Board<'r>, CompanyError> {
        self.board_of(write, Open::of(write)?, roster, known)
    }

    /// The sessions of `roster` that a freed row is not offered to: each with a row to work on now, counted as
    /// [`Company::last_row`] counts them, and what it has in work.
    pub fn busy(
        &self,
        roster: &Roster,
    ) -> Result<BTreeMap<String, InWork>, CompanyError> {
        Ok(self.board(roster)?.busy(roster))
    }

    /// How each member of `roster` stands, all by one read of the plans.
    pub fn members_now<'c>(
        &'c self,
        roster: &'c Roster,
    ) -> Result<MembersNow<'c>, CompanyError> {
        let board = self.board(roster)?;
        let members = roster.members().iter();
        Ok(MembersNow {
            busy: board.busy(roster),
            turns: board.turns(roster),
            rest: members
                .map(|one| (one.session.clone(), board.at_rest(one)))
                .collect(),
            small: SmallRows {
                store: self.store.as_ref(),
                routing: &self.config.routing,
                limits: self.build.limits()?,
                board,
            },
        })
    }
}

/// How the members stand, each by its session.
pub struct MembersNow<'c> {
    /// What those have in work who have some.
    pub busy: BTreeMap<String, InWork>,
    /// Whose turn it is to hear of a free row first: the least of them.
    pub turns: BTreeMap<String, Turn>,
    /// Why each is free, as far as it is.
    pub rest: BTreeMap<String, AtRest>,
    /// What goes beside a free row for each.
    pub small: SmallRows<'c>,
}

impl Board<'_> {
    /// Each of `roster` with a row to work on now, and what it has in work.
    fn busy(&self, roster: &Roster) -> BTreeMap<String, InWork> {
        let busy = roster.members().iter().filter(|member| !self.rests(member));
        busy.map(|member| (member.session.clone(), self.in_work(member)))
            .collect()
    }

    /// Whose turn it is to hear of a free row first.
    fn turns(&self, roster: &Roster) -> BTreeMap<String, Turn> {
        let named = self.named(Timestamp::MIN);
        let heard: BTreeMap<&str, Timestamp> =
            named.iter().map(|one| (one.member, one.at)).collect();
        let turn = |member: &Member| Turn {
            points: self.points(member),
            heard: heard.get(member.session.as_str()).copied(),
        };
        let members = roster.members().iter();
        members
            .map(|member| (member.session.clone(), turn(member)))
            .collect()
    }
}

/// Who still has work to start after rows ended, and which ended members have no row left.
pub struct AfterEnded {
    /// Each member on the staff with a row to work on now, by session.
    pub busy: BTreeMap<String, InWork>,
    /// Each ended member with no row left to start, by session.
    pub last: BTreeMap<String, LastRow>,
}

/// The board and its staff under one write, for deciding whether an ended member has no row left.
struct LastBoard<'a> {
    /// The task whose rows ended.
    task_id: &'a TaskId,
    board: Board<'a>,
    roster: &'a Roster,
    limits: StaffLimits,
}

impl LastBoard<'_> {
    /// What the leads hear of `member` after its rows `ended`, written to the task's log; none where they need not.
    fn record(
        &self,
        company: &mut Company<'_>,
        write: &mut Write<'_>,
        member: &Member,
        ended: &[String],
    ) -> Result<Option<LastRow>, CompanyError> {
        let task_id = self.task_id;
        let here = |planned: &&OpenTask<'_>| planned.task.id == task_id.as_str();
        let owns_here = self.board.tasks.iter().find(here);
        if ended.is_empty()
            && owns_here
                .is_none_or(|planned| planned.share(member, &self.board).rows.is_empty())
        {
            return Ok(None);
        }
        let mut held: BTreeSet<String> =
            ended.iter().map(|row| format!("{task_id} {row}")).collect();
        let mut last = LastRow {
            name: member.name.clone(),
            rows: 0,
            prs: 0,
            waiting: Vec::new(),
            free: self.board.free(
                member,
                &self.limits,
                company.sharing(self.roster, write.now()),
            ),
            resting: self
                .roster
                .members()
                .iter()
                .filter(|other| {
                    other.role == member.role
                        && other.session != member.session
                        && self.board.rests(other)
                })
                .count(),
            unbuilt: Vec::new(),
        };
        let (mut to_start, mut had_one) = (0, ended.is_empty());
        for planned in &self.board.tasks {
            let (task, share) = (&planned.task, planned.share(member, &self.board));
            to_start += share.to_start();
            had_one |= here(&planned) && share.ready.len() + ended.len() > share.rowless;
            held.extend(
                share
                    .rows
                    .iter()
                    .map(|row| format!("{} {}", task.id, row.id())),
            );
            last.rows += share.rows.len();
            last.prs += if share.rows.is_empty() { 0 } else { share.prs };
            last.waiting.extend(share.waiting);
        }
        if to_start > 0 || !had_one || self.board.said(member, &held) {
            return Ok(None);
        }
        let heard = LastRows {
            member: member.session.clone(),
            rows: held,
        };
        last.unbuilt = Company::unbuilt(write, task_id)?;
        company.append(write, task_id.as_str(), heard.into(), None)?;
        Ok(Some(last))
    }
}

impl Company<'_> {
    /// Checks which members are busy after rows of `task_id` ended and records `LastRows` for each of `ended` that has
    /// no row left to start, in one write and one read of the board. `skip_last` names a lead writer whose own rows are
    /// not reported as last.
    pub fn after_ended(
        &mut self,
        task_id: &TaskId,
        ended: &[Ended],
        skip_last: Option<&str>,
        questions: TaskQuestions,
    ) -> Result<AfterEnded, CompanyError> {
        let roster = self.staff()?;
        let limits = self.build.limits()?;
        let store = self.store;
        let known = Known {
            questions,
            stages: self.stages.stages(),
        };
        store.write(|write| {
            let board = LastBoard {
                task_id,
                board: self.board_in(write, &roster, known.clone())?,
                roster: &roster,
                limits: limits.clone(),
            };
            let busy = board.board.busy(&roster);
            let mut last = BTreeMap::new();
            for one in ended {
                if skip_last == Some(one.member.as_str()) {
                    continue;
                }
                let Some(member) = roster.by_session(&one.member) else {
                    continue;
                };
                if let Some(row) = board.record(self, write, member, &one.rows)? {
                    last.insert(one.member.clone(), row);
                }
            }
            Ok(AfterEnded { busy, last })
        })
    }

    /// What the leads of `task_id` hear of the staff member `session` after its pull request was linked there, or after
    /// a write closed its rows `ended` there: that it has no row left to start. None while it has one, when it owns no
    /// open row there and `ended` none, and when they heard it for these rows before; the task records that they did.
    ///
    /// A row counts when it is unfinished, the member alone owns it and nothing holds it ([`Wait`]); an open pull
    /// request it linked takes off the row it names, or one among the rows of its own task where it names none.
    pub fn last_row(
        &mut self,
        task_id: &TaskId,
        session: &str,
        ended: &[String],
    ) -> Result<Option<LastRow>, CompanyError> {
        let roster = self.staff()?;
        let Some(member) = roster.by_session(session) else {
            return Ok(None);
        };
        let limits = self.build.limits()?;
        let store = self.store;
        let known = self.known_now()?;
        store.write(|write| {
            let board = LastBoard {
                task_id,
                board: self.board_in(write, &roster, known.clone())?,
                roster: &roster,
                limits: limits.clone(),
            };
            board.record(self, write, member, ended)
        })
    }
}

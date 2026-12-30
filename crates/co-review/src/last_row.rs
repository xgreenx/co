//! Which members have a row to work on now, and the line the leads of one with none left hear once, before it stands
//! idle.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    ChangeName,
    Doing,
    Event,
    LastRows,
    StaffLimits,
    TaskId,
};
use co_ledger::{
    stages::{
        Stages,
        Standing,
    },
    times::Waits as Times,
};
use co_store::{
    Plan,
    Row,
    RowState,
    Stage,
    Wait,
    Waits,
    What,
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
        Of,
        Take,
        Task,
        Tasks,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    allowance::Bounds,
    at_rest::Moves,
    at_work::Known,
    beside::SmallRows,
    company::{
        Company,
        CompanyError,
    },
    free::FreeRow,
    fresh::OpenRow,
    member_now::{
        MemberNow,
        OwnRow,
        OwnRows,
        Parked,
        Stay,
        WaitsFor,
    },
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
    /// What of it, a task of `board`, is `member`'s; none where it has neither a row nor an open pull request there.
    fn own(&self, member: &Member, board: &Board<'_>) -> Option<OwnRows> {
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
        if rows.is_empty() && linked.is_empty() {
            return None;
        }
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
            .flat_map(|pr| self.task.rows_of(pr, Of::Work))
            .map(String::as_str)
            .collect();
        // A row the plan gives it and nobody took reads ready beside its own request.
        let asked = |row: &Row| requested.contains(row.id());
        let own = |row: &Row| {
            let state = board.waits.state(&self.task.id, row);
            let standing = board.standing(&self.task, row);
            // A stage that tells of the owner's hold alone says nothing of the row.
            let told = standing.filter(|standing| standing.stage != Stage::Stopped);
            let writes = told.and_then(|standing| standing.writes);
            let writes = writes.unwrap_or_else(|| {
                matches!(state, RowState::Taken(_) | RowState::Ready(_))
                    && !in_main(row)
                    && !asked(row)
            });
            let waits = (!writes)
                .then(|| WaitsFor::of(state.wait(), told.map(|standing| standing.stage)));
            OwnRow {
                row: FreeRow::of(&self.task, row),
                stays: waits
                    .as_ref()
                    .and_then(|waits| board.stays(&self.task, row, waits)),
                waits,
                held: !board.goes_on(&self.task, row),
            }
        };
        Some(OwnRows {
            task: self.task.id.clone(),
            paused: self.task.paused.is_some(),
            rows: rows.into_iter().map(own).collect(),
            requests: linked.len(),
            rowless: linked
                .iter()
                .filter(|pr| self.task.names_no_row(**pr))
                .count(),
        })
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
    roster: &'r Roster,
    bounds: Bounds,
    /// When the board is read.
    now: Timestamp,
    /// The owner's hold.
    hold: Option<&'r Hold>,
}

impl<'r> Crew<'r> {
    /// Those of `roster` at `now`, each within `bounds`.
    pub(crate) fn of(roster: &'r Roster, bounds: Bounds, now: Timestamp) -> Crew<'r> {
        Crew {
            roster,
            bounds,
            now,
            hold: roster.hold.as_ref(),
        }
    }

    /// Those, as if no hold of the owner's stood.
    pub(crate) fn past_hold(self) -> Crew<'r> {
        Crew { hold: None, ..self }
    }
}

/// What a company asks of a row before anybody is offered it, beside its points.
#[derive(Default)]
pub(crate) struct OfferNeeds {
    /// The rows with steps; none where a row is offered without them too.
    steps: Option<Listed>,
    /// Whether it says which features it serves, since its take is refused otherwise.
    feature: bool,
}

/// The open tasks as one read has them, in the order of the company's list.
pub(crate) struct Board<'r> {
    /// Who was put to rest.
    roster: &'r Roster,
    tasks: Vec<OpenTask<'r>>,
    /// What their rows wait for.
    pub(crate) waits: Waits,
    /// The place of each row in the one order they are offered in.
    pub(crate) places: Places,
    /// What a member may hold.
    pub(crate) bounds: Bounds,
    /// When it is read.
    pub(crate) now: Timestamp,
    hold: Option<&'r Hold>,
    /// What it asks of a row that it offers.
    needs: OfferNeeds,
    /// How far the rows are, where somebody told it.
    stages: Option<Stages>,
    /// The rows that an open ask waits at: they are offered before the others.
    asks_wait: BTreeSet<Subtask>,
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
            roster,
            bounds,
            now,
            hold,
        } = crew;
        listing
            .tasks
            .sort_by(|one, other| orders.by_task(one, other));
        let waits = Waits::of(&listing.tasks, plan, told)?;
        let open = listing.tasks.into_iter().filter(|task| task.open());
        let sole = |row: &Row| {
            let mut owners = roster
                .members()
                .iter()
                .filter(|one| row.owned_by(&one.name));
            owners.next().filter(|_| owners.next().is_none())
        };
        let read = |task: Arc<Task>| {
            let rows = waits
                .rows(&task.id)
                .iter()
                .filter(|row| row.open())
                .cloned();
            let rows: Vec<Row> = rows.collect();
            let owners = rows.iter().map(&sole).collect();
            OpenTask { task, rows, owners }
        };
        let tasks: Vec<OpenTask<'_>> = open.map(read).collect();
        let places =
            orders.places(tasks.iter().map(|open| (&*open.task, open.rows.clone())));
        Ok(Board {
            roster,
            tasks,
            waits,
            places,
            bounds,
            now,
            hold,
            needs: OfferNeeds::default(),
            stages: None,
            asks_wait: told.asks_wait().clone(),
        })
    }

    /// The same, where a row that lacks one of `needs` is offered to nobody.
    pub(crate) fn offering(self, needs: OfferNeeds) -> Board<'r> {
        Board { needs, ..self }
    }

    /// The same with how far its rows are.
    pub(crate) fn told(self, stages: Option<Stages>) -> Board<'r> {
        Board { stages, ..self }
    }

    /// How far `row` of `task` is; none where nobody told it.
    fn standing(&self, task: &Task, row: &Row) -> Option<&Standing> {
        let subtask = Subtask {
            task: task.id.parse().ok()?,
            row: row.id().to_owned(),
        };
        self.stages.as_ref()?.rows.get(&subtask)
    }

    /// Why the member that took `row` of `task` stays with it although it waits for `waits`: for a run, or for somebody
    /// else since a moment ago. One that was handed in keeps nobody. Where nobody told since when it waits, it does since
    /// its take.
    fn stays(&self, task: &Task, row: &Row, waits: &WaitsFor) -> Option<Stay> {
        let (WaitsFor::Plan(wait), Some(take)) = (waits, task.take_of(row)) else {
            return None;
        };
        let standing = self.standing(task, row);
        if standing.is_some_and(|one| !one.requests.is_empty() && one.drafts.is_empty()) {
            return None;
        }
        let runs = match wait {
            Wait::For(needed) => needed
                .iter()
                .any(|one| matches!(one.need.what, What::Run(_))),
            Wait::State(_) => false,
        };
        if runs {
            return Some(Stay::Run);
        }
        let subtask = Subtask {
            task: task.id.parse().ok()?,
            row: row.id().to_owned(),
        };
        let shown = self
            .stages
            .as_ref()
            .and_then(|stages| stages.shown(&subtask));
        let since = shown.and_then(|shown| shown.standing.waits_since);
        self.stays_until(since.map_or(take.at, |since| since.max(take.at)))
            .map(Stay::Until)
    }

    /// Until when a member stays with a row that waits for somebody else since `at`; none once that is over.
    pub(crate) fn stays_until(&self, at: At) -> Option<Timestamp> {
        let end = Timestamp::from(at)
            .checked_add(SignedDuration::from(self.bounds.stuck))
            .unwrap_or(Timestamp::MAX);
        (end > self.now).then_some(end)
    }

    /// The rows that `member` let go for an answer so lately that it stays with them, and that nobody took since.
    fn parked(&self, member: &Member) -> Vec<Parked> {
        let let_go = |event: &Event| match &event.body {
            Body::Left(left) => {
                event.session == member.session
                    && left.because.is_none()
                    && !left.waits.is_empty()
            }
            _ => false,
        };
        let of = |open: &OpenTask<'_>| {
            let rows = open.rows.iter().filter(|row| row.taker().is_none());
            let parked = rows.filter_map(|row| {
                let (_, last) = open.task.events_of(row.id()).next_back()?;
                let until = self.stays_until(last.at).filter(|_| let_go(last))?;
                Some(Parked {
                    row: FreeRow::of(&open.task, row),
                    waits: !self.waits.state(&open.task.id, row).ready(),
                    held: !self.goes_on(&open.task, row),
                    until,
                })
            });
            parked.collect::<Vec<Parked>>()
        };
        let going = self.tasks.iter().filter(|open| open.task.paused.is_none());
        going.flat_map(of).collect()
    }

    /// How `member` stands.
    pub(crate) fn now(&self, member: &Member) -> MemberNow {
        let own = self.tasks.iter().filter_map(|open| open.own(member, self));
        MemberNow {
            tasks: own.collect(),
            parked: self.parked(member),
            bounds: self.bounds,
            put_to_rest: self.roster.rest_of(&member.name).cloned(),
        }
    }

    /// Whether `row` of `task` has what an offer needs beside its points.
    pub(crate) fn meets_needs(&self, task: &Task, row: &Row) -> bool {
        let steps = self.needs.steps.as_ref();
        steps.is_none_or(|steps| steps.has(&task.id, row.id()))
            && !(self.needs.feature && row.names_no_feature)
    }

    /// Whether `row` of `task` may be offered at all: it has points and what else an offer needs, and the owner's hold lets
    /// it go on.
    fn offered(&self, task: &Task, row: &Row) -> bool {
        row.points.is_some() && self.meets_needs(task, row) && self.goes_on(task, row)
    }

    /// Whether the owner's hold lets `row` of `task` go on.
    pub(crate) fn goes_on(&self, task: &Task, row: &Row) -> bool {
        self.hold.is_none_or(|hold| !hold.stops(task, row))
    }

    /// The rows of [`FreeRow::among`] that wait for nothing and may be [offered](Board::offered) to `member`, none while it
    /// has something [in hand](Board::in_hand) beside `moves`, those of each task as [`Orders::by_row`] has them.
    pub(crate) fn free(
        &self,
        member: &Member,
        limits: &StaffLimits,
        staff: Option<&Roster>,
        moves: &Moves,
    ) -> Vec<FreeRow> {
        let in_work = self.in_hand(member, moves);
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

    /// Whether a request for `one` is open, whoever linked it, or one that its change went into.
    pub(crate) fn has_open_request(&self, one: &FreeRow) -> bool {
        let open = self.tasks.iter().find(|open| open.task.id == one.task);
        open.is_some_and(|open| {
            open.task
                .open_requests_of(one.row.id(), Of::Work)
                .next()
                .is_some()
        })
    }

    /// The rows of [`MemberNow::to_start`], those of each task as [`Orders::by_row`] has them.
    pub(crate) fn to_start(&self, now: &MemberNow) -> Vec<FreeRow> {
        self.in_order(now.to_start().cloned())
    }

    /// `rows` in the one order they are offered in, those that an open ask waits at before the others.
    fn in_order(&self, rows: impl Iterator<Item = FreeRow>) -> Vec<FreeRow> {
        let mut rows: Vec<FreeRow> = rows.collect();
        rows.sort_by_cached_key(|one| {
            let asked =
                |row: &Subtask| row.task.as_str() == one.task && row.row == one.row.id();
            let waits = self.asks_wait.iter().any(asked);
            (!waits, self.places.of(&one.task, &one.row))
        });
        rows
    }

    /// The open task `id` with the unfinished rows of its plan.
    pub(crate) fn planned(&self, id: &str) -> Option<(&Task, &[Row])> {
        let open = self.tasks.iter().find(|open| open.task.id == id)?;
        Some((&*open.task, &*open.rows))
    }

    /// Whether `change` is linked for the work of `row`, on an open task.
    pub(crate) fn links(&self, row: &Subtask, change: &ChangeName) -> bool {
        let planned = self.planned(row.task.as_str());
        planned.is_some_and(|(task, _)| task.rows_of(change, Of::Work).contains(&row.row))
    }

    /// Whether `member` gave `one` back as the last who let it go.
    pub(crate) fn gave_back(&self, one: &FreeRow, member: &Member) -> bool {
        let open = self.tasks.iter().find(|open| open.task.id == one.task);
        open.is_some_and(|open| open.task.gave_back(one.row.id(), &member.name))
    }

    /// The rows that `member` took and that are not ended.
    pub(crate) fn held(&self, member: &Member) -> BTreeSet<Subtask> {
        let took = |open: &OpenTask<'_>| {
            let rows = open.rows.iter().filter(|row| {
                let take = open.task.take_of(row);
                take.is_some_and(|take| take.name == member.name)
            });
            let task = open.task.id.parse::<TaskId>().ok();
            let held = rows.filter_map(|row| {
                Some(Subtask {
                    task: task.clone()?,
                    row: row.id().to_owned(),
                })
            });
            held.collect::<Vec<Subtask>>()
        };
        self.tasks.iter().flat_map(took).collect()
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
        tasks
            .flat_map(|task| task.events.iter().map(|event| (task.id.as_str(), &**event)))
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
    pub(crate) fn crew<'r>(&self, roster: &'r Roster) -> Result<Crew<'r>, CompanyError> {
        let now = self.store.as_ref().now();
        Ok(Crew::of(roster, self.bounds()?, now))
    }

    /// What the company lets a member hold.
    pub(crate) fn bounds(&self) -> Result<Bounds, CompanyError> {
        Ok(Bounds {
            allowance: self.config.routing.allowance,
            stuck: Times::of(self.build)?.stuck,
        })
    }

    /// What an offer of a row of `open` needs, with the steps that `store` holds.
    pub(crate) fn offer_needs(&self, store: &impl Tasks, open: &Open) -> OfferNeeds {
        let tasks = open.tasks().iter().map(|task| &**task);
        let asks_steps = self.config.routing.asks_steps;
        OfferNeeds {
            steps: asks_steps.then(|| Listed::of(store, tasks)),
            feature: self.asks_before_code(),
        }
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
        let needs = self.offer_needs(store, &open);
        let board = Board::of(self.crew(roster)?, open, plan, &told)?;
        Ok(board.offering(needs).told(self.stages.stages()))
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
        let needs = self.offer_needs(write, &open);
        let plan = |id: &str| write.plan(id);
        let board = Board::of(self.crew(roster)?, open, plan, &known.questions)?;
        Ok(board.offering(needs).told(known.stages))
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

    /// How each member of `roster` stands, by its session, as [`Company::last_row`] counts its rows.
    pub fn each_now(
        &self,
        roster: &Roster,
    ) -> Result<BTreeMap<String, MemberNow>, CompanyError> {
        Ok(self.board(roster)?.each_now())
    }

    /// How each member of `roster` stands, whose turn it is, and what goes beside a free row, all by one read of the plans.
    pub fn members_now<'c>(
        &'c self,
        roster: &'c Roster,
    ) -> Result<MembersNow<'c>, CompanyError> {
        let board = self.board(roster)?;
        let now = board.each_now();
        let moves = self.moves.moves();
        let asked = roster.members().iter().filter(|member| {
            let works = now.get(&member.session).map(MemberNow::doing);
            works == Some(Doing::Works)
                && board.in_hand(member, &moves.of(member)).rows.is_empty()
        });
        Ok(MembersNow {
            asked: asked.map(|member| member.session.clone()).collect(),
            turns: board.turns(&now),
            now,
            small: SmallRows {
                store: self.store.as_ref(),
                routing: &self.config.routing,
                limits: self.build.limits_by(&self.config.routing)?,
                board,
            },
        })
    }
}

/// How the members stand, each by its session.
pub struct MembersNow<'c> {
    /// How each stands.
    pub now: BTreeMap<String, MemberNow>,
    /// The sessions of those whose every row in work waits for an answer that no plan names, so long that they may take
    /// another one.
    pub asked: BTreeSet<String>,
    /// Whose turn it is to hear of a free row first: the least of them.
    pub turns: BTreeMap<String, Turn>,
    /// What goes beside a free row for each.
    pub small: SmallRows<'c>,
}

impl Board<'_> {
    /// The open rows of `member`, as its empty conversation reads of them.
    pub(crate) fn open_rows(&self, member: &Member) -> Vec<OpenRow> {
        let now = self.now(member);
        let rows = now.tasks.iter().flat_map(|own| &own.rows);
        let told = rows.filter_map(|own| {
            let (task, _) = self.planned(&own.row.task)?;
            let id = own.row.row.id();
            let requests = task.requests_of(id, Of::Any);
            Some(OpenRow {
                row: Subtask {
                    task: task.id.parse().ok()?,
                    row: id.to_owned(),
                },
                waits: match own.held {
                    true => Some("the end of the stop".to_owned()),
                    false => own.waits.as_ref().map(ToString::to_string),
                },
                requests: requests
                    .filter(|pr| !task.settled.contains_key(*pr))
                    .cloned()
                    .collect(),
                summary: task.summaries.get(id).map(|summary| summary.text.clone()),
            })
        });
        told.collect()
    }

    /// How each member of its roster stands, by its session.
    fn each_now(&self) -> BTreeMap<String, MemberNow> {
        let members = self.roster.members().iter();
        members
            .map(|member| (member.session.clone(), self.now(member)))
            .collect()
    }

    /// Whose turn it is to hear of a free row first, among those that `now` tells of.
    fn turns(&self, now: &BTreeMap<String, MemberNow>) -> BTreeMap<String, Turn> {
        let named = self.named(Timestamp::MIN);
        let heard: BTreeMap<&str, Timestamp> =
            named.iter().map(|one| (one.member, one.at)).collect();
        let turn = |session: &str, now: &MemberNow| Turn {
            points: now.points(),
            heard: heard.get(session).copied(),
        };
        now.iter()
            .map(|(session, now)| (session.clone(), turn(session, now)))
            .collect()
    }
}

/// Who still has work to start after rows ended, and which ended members have no row left.
pub struct AfterEnded {
    /// How each member on the staff stands, by session.
    pub now: BTreeMap<String, MemberNow>,
    /// Each ended member with no row left to start, by session.
    pub last: BTreeMap<String, LastRow>,
}

/// The board and its staff under one write, for deciding whether an ended member has no row left.
struct LastBoard<'a> {
    /// The task whose rows ended.
    task_id: &'a TaskId,
    board: Board<'a>,
    /// How each of the staff stands on the board.
    now: BTreeMap<String, MemberNow>,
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
        let tasks = self
            .now
            .get(&member.session)
            .map(|now| now.tasks.as_slice());
        let tasks = tasks.unwrap_or_default();
        let here = tasks.iter().find(|own| own.task == task_id.as_str());
        if ended.is_empty() && here.is_none_or(|own| own.rows.is_empty()) {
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
                &Moves::default(),
            ),
            resting: self
                .roster
                .members()
                .iter()
                .filter(|other| {
                    other.role == member.role
                        && other.session != member.session
                        && self.now.get(&other.session).is_some_and(MemberNow::rests)
                })
                .count(),
            unbuilt: Vec::new(),
        };
        let had_one = ended.is_empty()
            || here.is_none_or(|own| own.ready() + ended.len() > own.rowless);
        for own in tasks {
            held.extend(
                own.rows
                    .iter()
                    .map(|one| format!("{} {}", own.task, one.row.row.id())),
            );
            last.rows += own.rows.len();
            last.prs += if own.rows.is_empty() { 0 } else { own.requests };
            let waits = own.rows.iter().filter_map(|one| {
                let state = self.board.waits.state(&own.task, &one.row.row);
                Some((one.row.row.id().to_owned(), state.wait()?))
            });
            last.waiting.extend(waits);
        }
        let to_start: usize = tasks.iter().map(OwnRows::to_start).sum();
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
        let limits = self.build.limits_by(&self.config.routing)?;
        let store = self.store;
        let known = Known {
            questions,
            stages: self.stages.stages(),
        };
        store.write(|write| {
            let board = self.board_in(write, &roster, known.clone())?;
            let board = LastBoard {
                task_id,
                now: board.each_now(),
                board,
                roster: &roster,
                limits: limits.clone(),
            };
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
            Ok(AfterEnded {
                now: board.now,
                last,
            })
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
        let limits = self.build.limits_by(&self.config.routing)?;
        let store = self.store;
        let known = self.known_now()?;
        store.write(|write| {
            let board = self.board_in(write, &roster, known.clone())?;
            let board = LastBoard {
                task_id,
                now: board.each_now(),
                board,
                roster: &roster,
                limits: limits.clone(),
            };
            board.record(self, write, member, ended)
        })
    }
}

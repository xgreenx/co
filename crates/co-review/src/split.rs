//! What the split of a plan comes to, counted: how long it takes at least, and what in it could go on at once.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    iter::successors,
    sync::Arc,
};

use co_core::{
    Body,
    Globs,
    PlanSplit,
    Refusal,
    Repo,
    SplitWhy,
    StaffLimits,
    TaskId,
};
use co_store::{
    Plan,
    Row,
    Stands,
    What,
    roster::{
        Member,
        Roster,
    },
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};

use crate::{
    allowance::InWork,
    company::{
        Company,
        CompanyError,
    },
    free::FreeRow,
    last_row::{
        Board,
        Open,
    },
    plan::{
        HandFile,
        Rewrite,
    },
};

mod near;

use near::NearRows;

/// So many shared files are named; the rest are counted.
const NAMED: usize = 5;

/// What `co` counts of a task's unfinished rows. A row stands here by its id, and one without points counts as
/// [`InWork::weight`](crate::allowance::InWork) has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Split {
    /// The rows that wait for each other and hold the most points together, the first to start first.
    pub chain: Vec<String>,
    /// The points of that chain.
    pub longest: u32,
    /// The points of all rows.
    pub points: u32,
    /// Each row of more points than a member may hold, with its points.
    pub over: Vec<(String, u32)>,
    /// Each file that rows own which can run at the same time, with those rows.
    pub shared: BTreeMap<String, Vec<String>>,
    /// The rows that somebody can start now, against who is free for them, by role.
    pub ready: BTreeMap<String, Ready>,
    /// The rows that wait for each other in a ring, so that none of them ever starts.
    pub ring: Vec<String>,
}

/// The free rows of one role that wait for nothing, and its members with nothing in work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ready {
    /// The rows.
    pub rows: Vec<String>,
    /// The names of the members.
    pub members: Vec<String>,
}

impl Split {
    /// The split of `task`, whose plan `board` holds, among `members` by what `limits` lets each take.
    pub(crate) fn of(
        board: &Board<'_>,
        task: &TaskId,
        members: &[Member],
        limits: &StaffLimits,
    ) -> Split {
        let Some((task, rows)) = board.planned(task.as_str()) else {
            return Split::default();
        };
        let order = Order::of(board, task, rows);
        let (chain, longest) = order.longest();
        let ids =
            |rows: Vec<&Row>| rows.into_iter().map(|row| row.id().to_owned()).collect();
        let over = rows
            .iter()
            .map(|row| (row.id().to_owned(), InWork::weight(row)));
        Split {
            chain: ids(chain),
            longest,
            points: rows.iter().map(InWork::weight).sum(),
            over: over
                .filter(|(_, points)| *points > u32::from(board.allowance))
                .collect(),
            shared: order.shared(task),
            ready: Ready::of(board, task, members, limits),
            ring: ids(order.ring()),
        }
    }
}

impl Ready {
    /// Those of `task` by the role each row is free for: the rows that [`Board::vacant`] has offered, and those of
    /// `members` that can take one of them and have nothing in work.
    fn of(
        board: &Board<'_>,
        task: &Task,
        members: &[Member],
        limits: &StaffLimits,
    ) -> BTreeMap<String, Ready> {
        let mut free: BTreeMap<&str, Vec<Row>> = BTreeMap::new();
        for (_, row) in board.vacant().filter(|(of, _)| of.id == task.id) {
            if let Some(role) = row.free_for() {
                free.entry(role).or_default().push(row.clone());
            }
        }
        let ready = free.into_iter().map(|(role, rows)| {
            let able = members.iter().filter(|member| {
                let takes = FreeRow::among(member, &rows, task, limits, None)
                    .next()
                    .is_some();
                takes && board.in_work(member).rows.is_empty()
            });
            let members = able.map(|member| member.name.clone()).collect();
            let rows = rows.iter().map(|row| row.id().to_owned()).collect();
            (role.to_owned(), Ready { rows, members })
        });
        ready.collect()
    }
}

/// The unfinished rows of one plan, each by its place there, and what each of them waits for among the others.
struct Order<'r> {
    rows: &'r [Row],
    /// The rows that each one names.
    after: Vec<BTreeSet<usize>>,
    /// Those and all that they wait for in turn: a row in a ring is among its own.
    before: Vec<BTreeSet<usize>>,
}

impl<'r> Order<'r> {
    /// That of `rows`, the unfinished ones of `task`, by what `board` knows each to wait for. A name that is no
    /// unfinished row of this plan is left out.
    fn of(board: &Board<'_>, task: &Task, rows: &'r [Row]) -> Order<'r> {
        let mut places: BTreeMap<&str, usize> = BTreeMap::new();
        for (place, row) in rows.iter().enumerate() {
            places.entry(row.id()).or_insert(place);
        }
        let named = |row: &Row| {
            let needed = board.waits.needed(&task.id, row).into_iter();
            let open = needed.filter(|one| one.stands != Stands::Done);
            let here = open.filter_map(|one| match one.need.what {
                What::Row { task: of, id }
                    if of.as_ref().is_none_or(|of| of.as_str() == task.id) =>
                {
                    places.get(id.as_str()).copied()
                }
                _ => None,
            });
            here.collect::<BTreeSet<usize>>()
        };
        let after: Vec<BTreeSet<usize>> = rows.iter().map(named).collect();
        let all = |first: &BTreeSet<usize>| {
            let mut found = BTreeSet::new();
            let mut next: Vec<usize> = first.iter().copied().collect();
            while let Some(place) = next.pop() {
                if found.insert(place) {
                    next.extend(&after[place]);
                }
            }
            found
        };
        let before = after.iter().map(all).collect();
        Order {
            rows,
            after,
            before,
        }
    }

    /// Whether the row at `place` waits for itself in the end.
    fn in_ring(&self, place: usize) -> bool {
        self.before[place].contains(&place)
    }

    /// The rows in a ring.
    fn ring(&self) -> Vec<&'r Row> {
        let places = 0..self.rows.len();
        places
            .filter(|place| self.in_ring(*place))
            .map(|place| &self.rows[place])
            .collect()
    }

    /// The chain of the most points and those points; of two alike the one that ends first in the plan. A row in a ring
    /// is part of none.
    fn longest(&self) -> (Vec<&'r Row>, u32) {
        let mut places: Vec<usize> = (0..self.rows.len())
            .filter(|place| !self.in_ring(*place))
            .collect();
        // Whatever a row waits for waits for fewer rows than it does.
        places.sort_by_key(|place| self.before[*place].len());
        // By a chain's last row: its points, and the row before the last.
        let mut chains: BTreeMap<usize, (u32, Option<usize>)> = BTreeMap::new();
        for place in places {
            let ends = self.after[place]
                .iter()
                .filter_map(|last| Some((chains.get(last)?.0, *last)));
            let longest = ends.max_by_key(|(points, last)| (*points, Reverse(*last)));
            let points = longest.map_or(0, |(points, _)| points)
                + InWork::weight(&self.rows[place]);
            chains.insert(place, (points, longest.map(|(_, last)| last)));
        }
        let end = chains
            .iter()
            .max_by_key(|(place, (points, _))| (*points, Reverse(**place)));
        let Some((end, (points, _))) = end else {
            return (Vec::new(), 0);
        };
        let last = successors(Some(*end), |place| {
            chains.get(place).and_then(|(_, before)| *before)
        });
        let mut chain: Vec<&Row> = last.map(|place| &self.rows[place]).collect();
        chain.reverse();
        (chain, *points)
    }

    /// Whether the rows at the two places can run at the same time: neither waits for the other, and both can start.
    fn at_once(&self, one: usize, other: usize) -> bool {
        let waits =
            self.before[one].contains(&other) || self.before[other].contains(&one);
        !waits && !self.in_ring(one) && !self.in_ring(other)
    }

    /// Each file that two rows of `task` own which can run at the same time, with all such rows. Where one names a glob
    /// that holds the other's path, the file is that path. The same path in two repositories is two files, and only a
    /// task of one repository leaves its name out.
    fn shared(&self, task: &Task) -> BTreeMap<String, Vec<String>> {
        let files: Vec<Vec<Owned>> =
            self.rows.iter().map(|row| Owned::of(row, task)).collect();
        let several = task.repos.len() > 1;
        let mut shared: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for (one, first) in files.iter().enumerate() {
            for (other, second) in files.iter().enumerate().skip(one + 1) {
                if !self.at_once(one, other) {
                    continue;
                }
                let pairs = first
                    .iter()
                    .flat_map(|file| second.iter().map(move |other| (file, other)));
                for (repo, path) in
                    pairs.filter_map(|(file, other)| file.shared_with(other))
                {
                    let file = match repo.filter(|_| several) {
                        Some(repo) => format!("{repo}: {path}"),
                        None => path.to_owned(),
                    };
                    shared.entry(file).or_default().extend([one, other]);
                }
            }
        }
        let ids = |places: BTreeSet<usize>| {
            places
                .into_iter()
                .map(|place| self.rows[place].id().to_owned())
                .collect()
        };
        shared
            .into_iter()
            .map(|(file, places)| (file, ids(places)))
            .collect()
    }
}

/// A path or a glob that a row owns.
pub(crate) struct Owned {
    /// The name of its repository; none where the plan doesn't say.
    repo: Option<String>,
    path: String,
    /// The path as a glob, where it reads as one.
    glob: Option<Globs>,
}

impl Owned {
    /// Those of `row`, a row of `task`.
    pub(crate) fn of(row: &Row, task: &Task) -> Vec<Owned> {
        let paths: BTreeSet<_> = row.paths_in(&task.repos).into_iter().collect();
        let owned = paths.into_iter().map(|(repo, path)| Owned {
            glob: Globs::new(vec![path.clone()]).ok(),
            repo,
            path,
        });
        owned.collect()
    }

    fn holds(&self, path: &str) -> bool {
        self.path == path || self.glob.as_ref().is_some_and(|glob| glob.holds(path))
    }

    /// Whether it is the `file` of `repo` or a folder that holds it.
    pub(crate) fn owns(&self, repo: &Repo, file: &str) -> bool {
        let here = self
            .repo
            .as_deref()
            .is_none_or(|own| repo.name().eq_ignore_ascii_case(own));
        let within = || {
            file.strip_prefix(self.path.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
        };
        here && (self.holds(file) || within())
    }

    /// The file that this and `other` both name, with its repository where one of them says it.
    fn shared_with<'a>(&'a self, other: &'a Owned) -> Option<(Option<&'a str>, &'a str)> {
        let (here, there) = (self.repo.as_deref(), other.repo.as_deref());
        if here.is_some() && there.is_some() && here != there {
            return None;
        }
        let path = match other.holds(&self.path) {
            true => &self.path,
            false => Some(&other.path).filter(|path| self.holds(path))?,
        };
        Some((here.or(there), path))
    }
}

/// What a write of a plan says of its split.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitAnswer<'a> {
    /// The file that says why no other split is faster in solid quality: a [`SplitWhy`] in TOML.
    Given(&'a str),
    /// Nothing: the write is refused where it needs the answer.
    Missing,
    /// Nothing, and the write stands: it records the owner's words. The plan's next one owes the answer.
    Owed,
}

/// What each row that a plan opens needs from the open rows it waits for, or says it comes after, a question a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs {
    /// Those that its `after` cell names.
    waits: Vec<(String, String)>,
    /// Those that its text alone names.
    said: Vec<(String, String)>,
}

impl Needs {
    /// Those of the rows that `after` opens over `before`.
    pub fn of(before: &str, after: &str) -> Needs {
        let (before, after) = (Plan::from(before), Plan::from(after));
        let named = |(row, first): (Row, BTreeSet<String>)| {
            let first: Vec<String> = first.into_iter().collect();
            (row.id().to_owned(), first.join("`, `"))
        };
        Needs {
            waits: after
                .waiting_since(&before)
                .into_iter()
                .map(named)
                .collect(),
            said: after
                .said_to_wait_since(&before)
                .into_iter()
                .map(named)
                .collect(),
        }
    }
}

impl fmt::Display for Needs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.waits.iter().try_for_each(|(row, first)| {
            writeln!(
                f,
                "- `{row}` waits for `{first}`. What does it need from it: a type, a trait, an endpoint? Make that a small \
                 first row with the simplest working body, and start both now. If it must wait, write why."
            )
        })?;
        self.said.iter().try_for_each(|(row, first)| {
            writeln!(
                f,
                "- The text of `{row}` says that it comes after `{first}`, which is open, and its `after` cell does not. Does it \
                 wait? Then write it there with `co plan row <task>/{row} --set \"after={first}\"`, so that nobody is offered it \
                 too early."
            )
        })
    }
}

/// The question a planner answers before `rows` of `task` stand, with what `co` counts in the plan they make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asks {
    task: TaskId,
    rows: Vec<String>,
    needs: Needs,
    /// None where they were not read.
    split: Option<Split>,
    near: NearRows,
}

impl fmt::Display for Asks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Asks {
            task,
            rows,
            needs,
            split,
            near,
        } = self;
        let counts = split.as_ref().map(Split::to_string);
        write!(
            f,
            "Is this the split that delivers {task} soonest in solid quality? New or split anew: {}.\n{needs}{}{near}Answer in a file, \
             which `co plan {task} {}` takes with `--split-file <file>`:\nfirst = \"which shared part comes first\"\nbeside = \
             \"what then runs side by side; do these share a type, a stored form or a file?\"\ntests = \"who tests while others write\"",
            rows.join(", "),
            counts.as_deref().unwrap_or(UNREAD),
            HandFile::Plan,
        )?;
        match near.is_empty() {
            true => Ok(()),
            false => f.write_str(
                "\nnear = \"which near row is extended, or what differs, and which row owns a part that both need\"",
            ),
        }
    }
}

/// What stands in place of the counts where they were not read.
pub const UNREAD: &str = "- `co` could not count what the plan comes to.\n";

/// How a task's plan was split.
pub trait Splits {
    /// The lines on it, the newest first.
    fn splits(&self) -> impl Iterator<Item = &PlanSplit>;

    /// The newest one; none where no write needed the answer.
    fn last_split(&self) -> Option<&PlanSplit> {
        self.splits().next()
    }

    /// Whether `row` first came into the plan after the last take of the row `of`; false where the plan's splits are not in
    /// the log.
    fn came_since(&self, row: &str, of: &str) -> bool;
}

impl Splits for Task {
    fn splits(&self) -> impl Iterator<Item = &PlanSplit> {
        self.events
            .iter()
            .rev()
            .filter_map(|event| match &event.body {
                Body::PlanSplit(split) => Some(&**split),
                _ => None,
            })
    }

    fn came_since(&self, row: &str, of: &str) -> bool {
        let came = self.events.iter().position(|event| match &event.body {
            Body::PlanSplit(split) => split.rows.iter().any(|id| id == row),
            _ => false,
        });
        let taken = self.events.iter().rposition(|event| match &event.body {
            Body::Taken(taken) => taken.row == of,
            _ => false,
        });
        came.zip(taken).is_some_and(|(came, taken)| came > taken)
    }
}

/// A write of a plan that lacks its answer: nothing of it stands.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{why}: say with `--split-file <file>` why no other split of {} is faster", rows.join(", "))]
pub struct Unanswered {
    task: TaskId,
    rows: Vec<String>,
    /// The plan as it stands.
    held: String,
    /// The one it would have made.
    text: String,
    why: String,
}

/// A planner's answer as a file gives it.
trait GivenWhy: Sized {
    /// The one that `text` holds, each part without the blanks around it; why it is none where a part is missing or empty.
    fn given(text: &str) -> Result<Self, String>;
}

impl GivenWhy for SplitWhy {
    fn given(text: &str) -> Result<SplitWhy, String> {
        let read: SplitWhy = toml::from_str(text).map_err(|error| {
            let error = error.message();
            format!("the answer on the split does not read: {error}")
        })?;
        let why = SplitWhy {
            first: read.first.trim().to_owned(),
            beside: read.beside.trim().to_owned(),
            tests: read.tests.trim().to_owned(),
            near: read
                .near
                .map(|near| near.trim().to_owned())
                .filter(|near| !near.is_empty()),
        };
        let parts = [
            ("first", &why.first),
            ("beside", &why.beside),
            ("tests", &why.tests),
        ];
        match parts.iter().find(|(_, said)| said.is_empty()) {
            Some((part, _)) => Err(format!(
                "the answer on the split says nothing under `{part}`"
            )),
            None => Ok(why),
        }
    }
}

impl Rewrite<'_> {
    /// The line on the split that this rewrite, which makes `text` of the plan `held`, writes to the log of `task`; none
    /// for a write that needs no answer and gives none.
    pub(crate) fn split_line(
        &self,
        task: &Task,
        held: &str,
        text: &str,
    ) -> Result<Option<PlanSplit>, Unanswered> {
        let plan = Plan::from(text);
        let anew = plan.split_since(&Plan::from(held));
        let owed = task.last_split().filter(|last| last.answer.is_none());
        let owed = owed.map_or(&[][..], |last| &last.rows);
        let mut rows = plan.open_rows();
        rows.retain(|row| anew.contains(row) || owed.iter().any(|id| id == row.id()));
        let rows: Vec<String> = rows.iter().map(|row| row.id().to_owned()).collect();
        let said = task.splits().find_map(|split| split.answer.as_ref());
        let why = match self.split {
            SplitAnswer::Given(answer) => match SplitWhy::given(answer) {
                Ok(answer) if said == Some(&answer) => {
                    "the answer on the split repeats the last one, which was on another plan".to_owned()
                }
                Ok(answer) => {
                    let answer = Some(answer);
                    return Ok(Some(PlanSplit { rows, answer }));
                }
                Err(why) => why,
            },
            _ if rows.is_empty() => return Ok(None),
            SplitAnswer::Owed => return Ok(Some(PlanSplit { rows, answer: None })),
            SplitAnswer::Missing => "nothing is written yet".to_owned(),
        };
        Err(self.unanswered(rows, (held, text), why))
    }

    /// This write, which makes `text` of the plan `held`, without the answer on `rows` that it needs, by `why`.
    fn unanswered(
        &self,
        rows: Vec<String>,
        (held, text): (&str, &str),
        why: String,
    ) -> Unanswered {
        Unanswered {
            task: self.task_id.clone(),
            rows,
            held: held.to_owned(),
            text: text.to_owned(),
            why,
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The split of the plan `text` of `task`, beside the other open tasks and as if no hold of the owner's stood: a hold
    /// ends, the split stays.
    pub fn split_of(&self, task: &TaskId, text: &str) -> Result<Split, CompanyError> {
        let store = self.store.as_ref();
        let roster = Roster::of(store)?;
        let open = Open::of(store)?;
        let told = self.questions_of(open.tasks())?;
        let plan = |id: &str| match id == task.as_str() {
            true => Ok(Arc::new(Plan::from(text))),
            false => store.plan(id),
        };
        let board = Board::of(self.crew(&roster).past_hold(), open, plan, &told)?;
        Ok(Split::of(
            &board,
            task,
            roster.members(),
            &self.build.limits_by(&self.config.routing)?,
        ))
    }

    /// The question on `rows` of the plan `text` of `task`, which replaces `held`; without the counts where they do not read, since the question
    /// stands without them. Not inside a write: the daemon, which tells the questions that rows wait for, would wait for
    /// the store.
    pub fn asks_split(
        &self,
        task: &TaskId,
        rows: &[String],
        (held, text): (&str, &str),
    ) -> Asks {
        let split = self.split_of(task, text);
        let split = split.inspect_err(
            |error| tracing::warn!(%error, %task, "the counts of a plan's split"),
        );
        let near = self.near_rows(task, rows, (held, text));
        let near = near.inspect_err(
            |error| tracing::warn!(%error, %task, "the open rows near a plan's new ones"),
        );
        Asks {
            task: task.clone(),
            rows: rows.to_vec(),
            needs: Needs::of(held, text),
            split: split.ok(),
            near: near.unwrap_or_default(),
        }
    }

    /// `error`, with the question where a plan lacks its answer.
    pub(crate) fn counted(&self, error: CompanyError) -> CompanyError {
        let CompanyError::Unanswered(lacks) = &error else {
            return error;
        };
        let asks = self.asks_split(&lacks.task, &lacks.rows, (&lacks.held, &lacks.text));
        Refusal::new(format!("{}.\n{asks}", lacks.why)).into()
    }
}

/// A line for each count that says something, the chain first.
impl fmt::Display for Split {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Split {
            chain,
            longest,
            points,
            ..
        } = self;
        if !chain.is_empty() {
            let chain = chain.join(", ");
            writeln!(
                f,
                "- The longest chain holds {longest} of {points} points: {chain}"
            )?;
        }
        if !self.ring.is_empty() {
            let ring = self.ring.join(", ");
            writeln!(
                f,
                "- These wait for each other in a ring, so none can start: {ring}"
            )?;
        }
        if !self.over.is_empty() {
            let over = self
                .over
                .iter()
                .map(|(row, points)| format!("{row} ({points})"));
            let over = over.collect::<Vec<_>>().join(", ");
            writeln!(f, "- More points than a member may hold: {over}")?;
        }
        if !self.shared.is_empty() {
            let shared = self
                .shared
                .iter()
                .map(|(file, rows)| format!("`{file}` ({})", rows.join(", ")));
            let named = shared.take(NAMED).collect::<Vec<_>>().join(", ");
            write!(
                f,
                "- Rows that can run at the same time own the same file: {named}"
            )?;
            match self.shared.len().saturating_sub(NAMED) {
                0 => f.write_str("\n")?,
                more => writeln!(f, " and {more} more")?,
            }
        }
        for (role, Ready { rows, members }) in &self.ready {
            let (count, free) = (rows.len(), members.len());
            let (rows, names) = (rows.join(", "), members.join(", "));
            write!(
                f,
                "- Ready for the role {role}: {count} ({rows}), free members: {free}"
            )?;
            match names.is_empty() {
                true => f.write_str("\n")?,
                false => writeln!(f, " ({names})")?,
            }
        }
        Ok(())
    }
}

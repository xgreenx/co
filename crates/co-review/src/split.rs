//! What the split of a plan comes to, counted: how long it takes at least, and what in it could go on at once.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::iter::successors;

use co_core::{Globs, StaffLimits, TaskId};
use co_store::roster::Member;
use co_store::store::Write;
use co_store::task::{Task, TaskFile, Tasks as _};
use co_store::{Row, Stands, What};

use crate::allowance::InWork;
use crate::company::{Company, CompanyError};
use crate::free::FreeRow;
use crate::last_row::{Board, Open};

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
    pub(crate) fn of(board: &Board<'_>, task: &TaskId, members: &[Member], limits: &StaffLimits) -> Split {
        let Some((task, rows)) = board.planned(task.as_str()) else {
            return Split::default();
        };
        let order = Order::of(board, task, rows);
        let (chain, longest) = order.longest();
        let ids = |rows: Vec<&Row>| rows.into_iter().map(|row| row.id().to_owned()).collect();
        let over = rows.iter().map(|row| (row.id().to_owned(), InWork::weight(row)));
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
    fn of(board: &Board<'_>, task: &Task, members: &[Member], limits: &StaffLimits) -> BTreeMap<String, Ready> {
        let mut free: BTreeMap<&str, Vec<Row>> = BTreeMap::new();
        for (_, row) in board.vacant().filter(|(of, _)| of.id == task.id) {
            if let Some(role) = row.free_for() {
                free.entry(role).or_default().push(row.clone());
            }
        }
        let ready = free.into_iter().map(|(role, rows)| {
            let able = members.iter().filter(|member| {
                let takes = FreeRow::among(member, &rows, task, limits, None).next().is_some();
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
                What::Row { task: of, id } if of.as_ref().is_none_or(|of| of.as_str() == task.id) => {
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
        Order { rows, after, before }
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
        let mut places: Vec<usize> = (0..self.rows.len()).filter(|place| !self.in_ring(*place)).collect();
        // Whatever a row waits for waits for fewer rows than it does.
        places.sort_by_key(|place| self.before[*place].len());
        // By a chain's last row: its points, and the row before the last.
        let mut chains: BTreeMap<usize, (u32, Option<usize>)> = BTreeMap::new();
        for place in places {
            let ends = self.after[place]
                .iter()
                .filter_map(|last| Some((chains.get(last)?.0, *last)));
            let longest = ends.max_by_key(|(points, last)| (*points, Reverse(*last)));
            let points = longest.map_or(0, |(points, _)| points) + InWork::weight(&self.rows[place]);
            chains.insert(place, (points, longest.map(|(_, last)| last)));
        }
        let end = chains
            .iter()
            .max_by_key(|(place, (points, _))| (*points, Reverse(**place)));
        let Some((end, (points, _))) = end else {
            return (Vec::new(), 0);
        };
        let last = successors(Some(*end), |place| chains.get(place).and_then(|(_, before)| *before));
        let mut chain: Vec<&Row> = last.map(|place| &self.rows[place]).collect();
        chain.reverse();
        (chain, *points)
    }

    /// Whether the rows at the two places can run at the same time: neither waits for the other, and both can start.
    fn at_once(&self, one: usize, other: usize) -> bool {
        let waits = self.before[one].contains(&other) || self.before[other].contains(&one);
        !waits && !self.in_ring(one) && !self.in_ring(other)
    }

    /// Each file that two rows of `task` own which can run at the same time, with all such rows. Where one names a glob
    /// that holds the other's path, the file is that path.
    fn shared(&self, task: &Task) -> BTreeMap<String, Vec<String>> {
        let files = |row: &Row| {
            let repos = row.repos_in(&task.repos);
            let paths: BTreeSet<String> = row.paths().into_iter().collect();
            // A files cell names its repository too, which reads as a path: `owner/name: src/a.rs`.
            let repo = |path: &String| repos.contains(path) || row.files.contains(&format!("{path}: "));
            let paths = paths.into_iter().filter(|path| !repo(path));
            paths.map(|path| (Globs::new(vec![path.clone()]).ok(), path)).collect()
        };
        let files: Vec<Vec<(Option<Globs>, String)>> = self.rows.iter().map(files).collect();
        let holds = |glob: &Option<Globs>, path: &str| glob.as_ref().is_some_and(|glob| glob.holds(path));
        let mut shared: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
        for (one, first) in files.iter().enumerate() {
            for (other, second) in files.iter().enumerate().skip(one + 1) {
                if !self.at_once(one, other) {
                    continue;
                }
                for (glob, path) in first {
                    for (wide, name) in second {
                        let file = match path == name || holds(wide, path) {
                            true => path,
                            false if holds(glob, name) => name,
                            false => continue,
                        };
                        shared.entry(file).or_default().extend([one, other]);
                    }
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
            .map(|(file, places)| (file.to_owned(), ids(places)))
            .collect()
    }
}

impl Company<'_> {
    /// The split that `task` gets with `text` for its plan, beside the other plans as `write` has them and as if no hold
    /// of the owner's stood: a hold ends, the split stays.
    pub fn split_of(&self, write: &Write<'_>, task: &TaskId, text: &str) -> Result<Split, CompanyError> {
        let roster = self.staff()?;
        let open = Open::of(write)?;
        let told = self.questions_of(open.tasks())?;
        let plan = |id: &str| match id == task.as_str() {
            true => Ok(text.to_owned()),
            false => write.text(id, TaskFile::Plan),
        };
        let now = self.store.now();
        let board = Board::of(self.crew(&roster).past_hold(), open, plan, now, &told)?;
        Ok(Split::of(&board, task, roster.members(), &self.build.limits()?))
    }
}

/// A line for each count that says something, the chain first.
impl fmt::Display for Split {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Split {
            chain, longest, points, ..
        } = self;
        if !chain.is_empty() {
            let chain = chain.join(", ");
            writeln!(f, "- The longest chain holds {longest} of {points} points: {chain}")?;
        }
        if !self.ring.is_empty() {
            let ring = self.ring.join(", ");
            writeln!(f, "- These wait for each other in a ring, so none can start: {ring}")?;
        }
        if !self.over.is_empty() {
            let over = self.over.iter().map(|(row, points)| format!("{row} ({points})"));
            let over = over.collect::<Vec<_>>().join(", ");
            writeln!(f, "- More points than a member may hold: {over}")?;
        }
        if !self.shared.is_empty() {
            let shared = self
                .shared
                .iter()
                .map(|(file, rows)| format!("`{file}` ({})", rows.join(", ")));
            let named = shared.take(NAMED).collect::<Vec<_>>().join(", ");
            write!(f, "- Rows that can run at the same time own the same file: {named}")?;
            match self.shared.len().saturating_sub(NAMED) {
                0 => f.write_str("\n")?,
                more => writeln!(f, " and {more} more")?,
            }
        }
        for (role, Ready { rows, members }) in &self.ready {
            let (count, free) = (rows.len(), members.len());
            let (rows, names) = (rows.join(", "), members.join(", "));
            write!(f, "- Ready for the role {role}: {count} ({rows}), free members: {free}")?;
            match names.is_empty() {
                true => f.write_str("\n")?,
                false => writeln!(f, " ({names})")?,
            }
        }
        Ok(())
    }
}

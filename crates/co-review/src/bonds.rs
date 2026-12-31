//! The rows of different repositories that do one thing together: what a plan may say of them, and both ends of each.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::Arc,
};

use co_core::{
    Refusal,
    Repo,
    TaskId,
};
use co_store::{
    Plan,
    Row,
    SHARES,
    order::Subtask,
    store::{
        ReadStore,
        Write,
    },
    task::{
        Task,
        Tasks as _,
    },
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    plan::{
        HandFile,
        PastCo,
        Planned,
        Rewrite,
    },
};

/// So many rows are named beside a new one; the rest are counted.
const NAMED: usize = 5;

/// The other end of what a row shares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bond {
    /// The other row.
    pub with: Subtask,
    /// What both hold to.
    pub what: String,
    /// No plan has the other row any more: it went, or has another id.
    pub gone: bool,
}

impl fmt::Display for Bond {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "shares {} with {}", self.what, self.with)?;
        match self.gone {
            true => f.write_str(", which no plan has now: mend its cell `shares`"),
            false => Ok(()),
        }
    }
}

/// The bonds of a task's rows by the row's id, whichever end names them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bonds(BTreeMap<String, Vec<Bond>>);

impl Bonds {
    /// Those of `row`.
    pub fn of(&self, row: &str) -> &[Bond] {
        self.0.get(row).map_or(&[], Vec::as_slice)
    }

    fn add(&mut self, row: String, bond: Bond) {
        let held = self.0.entry(row).or_default();
        if !held.contains(&bond) {
            held.push(bond);
        }
    }
}

/// Why a row's `shares` cell does not stand.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Unbound {
    /// It names its own row.
    Itself,
    /// The texts of the other row's task stay with its members, so nothing is said of what its plan holds.
    Closed,
    /// No plan has the row it names.
    Nowhere,
    /// Both rows work in this repository alone, where one request can hold them.
    Together(Repo),
}

impl fmt::Display for Unbound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unbound::Itself => f.write_str("which is the row itself"),
            Unbound::Closed => {
                f.write_str("which is of a task whose texts stay with its members")
            }
            Unbound::Nowhere => f.write_str("which no plan has"),
            Unbound::Together(repo) => write!(
                f,
                "which works in {repo} too: `shares` is for rows of two repositories, and `after` says an order"
            ),
        }
    }
}

/// A row and the task whose plan has it.
struct End<'e> {
    task: &'e Task,
    row: &'e Row,
}

impl End<'_> {
    /// The repositories it works in.
    fn repos(&self) -> BTreeSet<Repo> {
        self.task.works_in(self.row).into_iter().collect()
    }

    /// The one repository in which both this row and `other` work; none where either works in another too.
    fn only_with(&self, other: &End<'_>) -> Option<Repo> {
        let mut own = self.repos();
        (own.len() == 1 && own == other.repos())
            .then(|| own.pop_first())
            .flatten()
    }
}

/// An open row of a plan, with its task.
struct Standing {
    task: Arc<Task>,
    at: Subtask,
    row: Row,
}

impl Standing {
    fn repos(&self) -> BTreeSet<Repo> {
        let (task, row) = (&self.task, &self.row);
        End { task, row }.repos()
    }

    /// The features it serves, each with its task.
    fn features(&self) -> BTreeSet<String> {
        let own = self.at.task.as_str();
        let features = self.row.features.iter();
        features.map(|feature| feature.qualified(own)).collect()
    }
}

/// The new rows of a plan whose cell `shares` says nothing, though an open row of another repository serves the same
/// feature: each with those.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unshared(Vec<(String, Vec<OtherSide>)>);

/// A row that may do one thing with a new one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OtherSide {
    at: Subtask,
    repos: BTreeSet<Repo>,
    /// The features that both serve.
    features: BTreeSet<String>,
}

impl fmt::Display for Unshared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (row, others) in &self.0 {
            writeln!(
                f,
                "- `{row}` says nothing in its cell `{SHARES}`, and these open rows of other repositories serve its feature:"
            )?;
            for OtherSide {
                at,
                repos,
                features,
            } in others.iter().take(NAMED)
            {
                let repos: Vec<String> = repos.iter().map(Repo::to_string).collect();
                let features: Vec<&str> = features.iter().map(String::as_str).collect();
                writeln!(
                    f,
                    "  - {at} in {}: {}",
                    repos.join(", "),
                    features.join(", ")
                )?;
            }
            if let Some(more) = others.len().checked_sub(NAMED).filter(|more| *more > 0) {
                writeln!(f, "  - and {more} more")?;
            }
        }
        f.write_str(
            "Say what the two hold to together, a semicolon between two rows, or `none`: \
             `--set \"shares=T-0002/Marks: the marks of the page\"`. Whoever writes, reviews or merges one side is then asked \
             for the other.",
        )
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The rows of the plan `after` of `task`, new over `before`, that serve a feature of an open row with which they have no
    /// repository in common, where the new one's cell says nothing; none where there is no such row. A pair of new rows stands once, and not where one of them says something. The rows of another task whose texts
    /// stay with its members are passed over.
    pub fn unshared(
        &self,
        task: &TaskId,
        (before, after): (&str, &str),
    ) -> Result<Option<Unshared>, CompanyError> {
        let (before, after) = (Plan::from(before), Arc::new(Plan::from(after)));
        let is_new = |row: &Row| before.of_id(row.id()).next().is_none();
        let asks = |row: &Row| {
            row.names_no_share && !row.features.is_empty() && row.open() && is_new(row)
        };
        if !after.every().iter().any(asks) {
            return Ok(None);
        }
        let store = self.store.as_ref();
        let closed = self.build.closed_tasks()?;
        let mut open: Vec<Standing> = Vec::new();
        for one in store.tasks()?.tasks {
            let own = one.id == task.as_str();
            if !own && (!one.open() || closed.named(&one.id).is_some()) {
                continue;
            }
            let of: TaskId = one.id.parse().map_err(Refusal::of)?;
            let plan = match own {
                true => Arc::clone(&after),
                false => store.plan(&one.id)?,
            };
            for row in plan.open_rows() {
                if !row.features.is_empty() {
                    let at = Subtask {
                        task: of.clone(),
                        row: row.id().to_owned(),
                    };
                    let task = Arc::clone(&one);
                    open.push(Standing { task, at, row });
                }
            }
        }
        let mut rows: Vec<(String, Vec<OtherSide>)> = Vec::new();
        let mut asked: BTreeSet<&str> = BTreeSet::new();
        for one in open
            .iter()
            .filter(|one| one.at.task == *task && asks(&one.row))
        {
            let (repos, features) = (one.repos(), one.features());
            let others = open.iter().filter_map(|other| {
                let own = other.at.task == *task;
                let is_settled = own
                    && is_new(&other.row)
                    && (!other.row.names_no_share || asked.contains(other.row.id()));
                let (others, both) = (other.repos(), &other.features() & &features);
                let is_pair = !both.is_empty() && repos.is_disjoint(&others);
                (is_pair && !is_settled).then(|| OtherSide {
                    at: other.at.clone(),
                    repos: others,
                    features: both,
                })
            });
            let others: Vec<OtherSide> = others.collect();
            if !others.is_empty() {
                asked.insert(one.row.id());
                rows.push((one.row.id().to_owned(), others));
            }
        }
        Ok((!rows.is_empty()).then_some(Unshared(rows)))
    }

    /// `planned`, a write of the plan of `task`; refused where a new row leaves open what it shares.
    pub(crate) fn says_shares(
        &self,
        task: &TaskId,
        planned: Planned,
    ) -> Result<Planned, CompanyError> {
        if planned.file != HandFile::Plan {
            return Ok(planned);
        }
        match self.unshared(task, (&planned.before, &planned.after))? {
            None => Ok(planned),
            Some(rows) => {
                let refusal = Refusal::new(format!(
                    "nothing is written: a new row may be one side of a thing that two repositories do together.\n{rows}"
                ));
                Err(PastCo(planned.took_over).beside(refusal).into())
            }
        }
    }

    /// The bonds of the rows of `task`, by the `shares` cells of its plan and of every other open task's. A dropped row has
    /// none, one that no plan has is named as gone, and the rows of another task whose texts stay with its members are passed
    /// over.
    pub fn bonds_of(&self, task: &TaskId) -> Result<Bonds, CompanyError> {
        self.bonds_among(&self.store.as_ref().tasks()?.tasks, task)
    }

    /// [`Company::bonds_of`], where `tasks` are all.
    fn bonds_among(
        &self,
        tasks: &[Arc<Task>],
        task: &TaskId,
    ) -> Result<Bonds, CompanyError> {
        let store = self.store.as_ref();
        let closed = self.build.closed_tasks()?;
        let mut plans: BTreeMap<TaskId, Arc<Plan>> = BTreeMap::new();
        for one in tasks {
            let own = one.id == task.as_str();
            if !own && (!one.open() || closed.named(&one.id).is_some()) {
                continue;
            }
            if let Ok(of) = one.id.parse() {
                plans.insert(of, store.plan(&one.id)?);
            }
        }
        let mut shared = Vec::new();
        for (of, plan) in &plans {
            for row in plan.every().iter().filter(|row| !row.dropped()) {
                for share in row.shares.iter().flatten() {
                    let other = share.with(of);
                    if of == task || other.task == *task {
                        let one = Subtask {
                            task: of.clone(),
                            row: row.id().to_owned(),
                        };
                        shared.push((one, other, share.what.clone()));
                    }
                }
            }
        }
        let mut bonds = Bonds::default();
        for (one, other, what) in shared {
            let gone =
                if other.task != *task && closed.named(other.task.as_str()).is_some() {
                    // What that task's plan holds stays with its members.
                    false
                } else {
                    // The other row may be of a task that ended.
                    let plan = match plans.get(&other.task) {
                        Some(plan) => Arc::clone(plan),
                        None => store.plan(other.task.as_str())?,
                    };
                    let there = plan.of_id(&other.row).next();
                    if there.is_some_and(Row::dropped) {
                        continue;
                    }
                    there.is_none()
                };
            for (here, with) in [(&one, &other), (&other, &one)] {
                if here.task == *task {
                    let bond = Bond {
                        with: with.clone(),
                        what: what.clone(),
                        gone,
                    };
                    bonds.add(here.row.clone(), bond);
                }
            }
        }
        Ok(bonds)
    }

    /// The bonds of each row of `task`, one of `tasks`, that the write `planned` added or changed, a line each.
    pub fn bonds_told(
        &self,
        tasks: &[Arc<Task>],
        task: &TaskId,
        planned: &Planned,
    ) -> Result<Vec<String>, CompanyError> {
        if planned.file != HandFile::Plan {
            return Ok(Vec::new());
        }
        let bonds = self.bonds_among(tasks, task)?;
        let (before, after) = (
            Plan::from(planned.before.as_str()),
            Plan::from(planned.after.as_str()),
        );
        let changed = after
            .every()
            .iter()
            .filter(|row| !before.every().iter().any(|old| old.line == row.line));
        let told = changed.flat_map(|row| {
            let bonds = bonds.of(row.id()).iter();
            bonds.map(move |bond| format!("{task}/{} {bond}", row.id()))
        });
        Ok(told.collect())
    }
}

impl Company<'_> {
    /// Why the plan `rewrite` of `task` is not written over `held` for what its `shares` cells say: one that it adds or changes
    /// does not read, names a row that no plan has, one of a task whose texts stay with its members, or one that works in the
    /// same repository alone. A cell that stood is asked for the rows of this plan, which the write may take away.
    pub(crate) fn unbound(
        &self,
        write: &Write<'_>,
        rewrite: &Rewrite<'_>,
        (task, held): (&Task, &str),
    ) -> Result<Option<Refusal>, CompanyError> {
        if rewrite.file != HandFile::Plan {
            return Ok(None);
        }
        let plan = Arc::new(Plan::from(rewrite.text));
        let held = Plan::from(held);
        let closed = self.build.closed_tasks()?;
        let mut faults = Vec::new();
        for row in plan.every().iter().filter(|row| row.open()) {
            let stood = held.every().iter().any(|old| old.line == row.line);
            let shares = match &row.shares {
                Ok(shares) => shares,
                Err(_) if stood => continue,
                Err(fault) => {
                    faults.push(format!("- {}: {fault}", row.id()));
                    continue;
                }
            };
            for share in shares {
                let other = share.with(rewrite.task_id);
                let own = other.task == *rewrite.task_id;
                if own && other.row == row.id() {
                    let itself = Unbound::Itself;
                    faults.push(format!("- {} shares with {other}, {itself}", row.id()));
                    continue;
                }
                if stood && !own {
                    continue;
                }
                if !own && closed.named(other.task.as_str()).is_some() {
                    let closed = Unbound::Closed;
                    faults.push(format!("- {} shares with {other}, {closed}", row.id()));
                    continue;
                }
                let there = match own {
                    true => Arc::clone(&plan),
                    false => self.store.as_ref().plan(other.task.as_str())?,
                };
                let found = there.of_id(&other.row).next();
                let fault = match found {
                    None => Some(Unbound::Nowhere),
                    Some(found) => {
                        let read;
                        let of = match own {
                            true => task,
                            false => {
                                read = write.load(other.task.as_str())?;
                                &read
                            }
                        };
                        let ends = [
                            End { task, row },
                            End {
                                task: of,
                                row: found,
                            },
                        ];
                        ends[0].only_with(&ends[1]).map(Unbound::Together)
                    }
                };
                if let Some(fault) = fault {
                    faults.push(format!("- {} shares with {other}, {fault}", row.id()));
                }
            }
        }
        Ok((!faults.is_empty()).then(|| {
            Refusal::new(format!(
                "a row's `shares` cell cannot stand as written.\n{}",
                faults.join("\n")
            ))
        }))
    }
}

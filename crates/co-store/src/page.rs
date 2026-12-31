//! `co task show`: one task on one screen.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use crate::{
    Judged,
    Mover,
    Plan,
    Row,
    RowState,
    Unjudged,
};
use co_core::{
    Body,
    EveryLine as _,
};

use crate::{
    called::{
        self,
        called,
    },
    index::Index,
    order::{
        OrderError,
        Orders,
    },
    raised::TaskQuestions,
    roster::{
        Directory,
        DirectoryError,
    },
    spec::{
        Building,
        Spec,
    },
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Task,
        TaskFile,
        Tasks as _,
    },
};
use co_github::{
    AsTold,
    Carried,
};

/// How many ended rows stand there with what was said at their end.
const ENDED_SHOWN: usize = 5;

/// A task's step and title, its members by role, how many of its PRs are open and whose move each of those waits on,
/// its open blockers and how much work its subtasks are. Then the open ones, the rows of its plan,
/// as `co order` orders them, each with its owner and its points, the last ended ones with what was said at their end,
/// and the features of its `spec.md` that no row builds.
pub struct Page(String);

/// How much work a task's subtasks are: its open rows and the done ones, each with the sum of their points. A dropped
/// row counts in neither.
struct Work {
    open: Sum,
    done: Sum,
}

/// Rows, with the sum of their points.
struct Sum {
    rows: usize,
    points: u32,
    /// How many of the rows say no points.
    unpointed: usize,
}

impl Work {
    fn of(plan: &Plan) -> Work {
        let mut done = plan.rows();
        done.retain(|row| RowState::ended(row) == Some(RowState::Done));
        Work {
            open: Sum::from(&plan.open_rows()[..]),
            done: Sum::from(&done[..]),
        }
    }
}

impl From<&[Row]> for Sum {
    fn from(rows: &[Row]) -> Sum {
        let points = rows.iter().filter_map(|row| row.points);
        Sum {
            rows: rows.len(),
            points: points.map(|one| u32::from(u8::from(one))).sum(),
            unpointed: rows.iter().filter(|row| row.points.is_none()).count(),
        }
    }
}

impl fmt::Display for Work {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("subtasks")?;
        for (sum, state) in [(&self.open, "open"), (&self.done, "done")] {
            let Sum {
                rows,
                points,
                unpointed,
            } = sum;
            write!(f, ", {rows} {state} with {points} points")?;
            if *unpointed > 0 {
                write!(f, ", {unpointed} of them without points")?;
            }
        }
        Ok(())
    }
}

/// How far the open rows of a task are, in words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowStages {
    /// How many rows are at each stage.
    pub sum: String,
    /// How old this is, in words, where that is worth a word.
    pub old: Option<String>,
    /// Why some rows are missing.
    pub untold: Option<String>,
    /// Each row that somebody told of, by its id: its stage, what comes next and its requests.
    pub rows: BTreeMap<String, String>,
}

/// Why a task has no page.
#[derive(Debug, thiserror::Error)]
pub enum PageError {
    /// Its members have no names.
    #[error(transparent)]
    Directory(#[from] DirectoryError),
    /// Its plan does not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The order of its subtasks does not read.
    #[error(transparent)]
    Order(#[from] OrderError),
}

/// What the daemon tells of a task beside its files; the page says what is not known.
#[derive(Clone, Copy, Default)]
pub struct Told<'t> {
    /// The questions asked in it.
    pub questions: Option<&'t TaskQuestions>,
    /// How far its open rows are.
    pub stages: Option<&'t RowStages>,
    /// Whose move its open requests wait for.
    pub judged: Option<&'t Judged<'t>>,
}

impl Page {
    /// The page of `task` in `store`, using the tasks kept in `index`, with what is `told` of it.
    pub fn of(
        store: &ReadStore,
        index: &Index,
        task: &Task,
        told: Told<'_>,
    ) -> Result<Page, PageError> {
        let Told {
            questions,
            stages,
            judged,
        } = told;
        let roster = store.roster().map_err(DirectoryError::from)?;
        let directory = Directory::of(index.tasks(), &roster);
        let plan = store.plan(&task.id)?;
        let orders = Orders::of(store)?;
        let mut page = format!("{}  {}  {}\n", task.id, task.step(), task.title);
        if let Some(telling) = task.telling {
            page += &format!("in a chat: {telling}\n");
        }
        let mut roles: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (member, role) in &task.members {
            roles
                .entry(role)
                .or_default()
                .insert(directory.label(member));
        }
        page += "members\n";
        for (role, names) in roles {
            // The member that opened the task has its role's key for a name.
            let names: Vec<String> = names
                .into_iter()
                .map(|name| called(name).to_string())
                .collect();
            page += &format!("  {}: {}\n", called(role), names.join(", "));
        }
        page += &format!(
            "pull requests, {} open of {}\n",
            task.unsettled().count(),
            task.prs.len()
        );
        let unread = Carried::default();
        let by_thread = Judged {
            movers: &Unjudged,
            carried: &unread,
            now: store.now().into(),
        };
        let Judged {
            movers,
            carried,
            now,
        } = *judged.unwrap_or(&by_thread);
        let mut carry = AsTold(carried.as_ref());
        let mut turns = task.turns(&mut carry).by(carried);
        for pr in task.unsettled_prs() {
            let Ok(turn) = turns.turn(pr);
            if let Some(turn) = turn {
                let mover = movers.of(pr, &turn, now);
                page += &format!(
                    "  {pr}  waiting on {}, since {}\n",
                    Mover::told(mover.as_ref()),
                    turn.since
                );
            }
        }
        if judged.is_none() && task.unsettled_prs().next().is_some() {
            page += "whom each waits on is told by its thread alone: the daemon did not tell\n";
        }
        if questions.is_none() {
            page += "whether a question holds it is not known: the daemon did not tell\n";
        }
        let none = TaskQuestions::default();
        let blockers = questions.unwrap_or(&none).holding(task);
        if !blockers.is_empty() {
            page += "open blockers\n";
        }
        for blocker in blockers {
            page += &format!(
                "  {} to {}: {}\n",
                blocker.id,
                called(&blocker.to),
                blocker.what().unwrap_or_default().every_line().join(" ")
            );
        }
        page += &format!("{}\n", Work::of(&plan));
        page += &match stages {
            Some(RowStages {
                sum, untold: None, ..
            }) if sum.is_empty() => String::new(),
            Some(RowStages {
                sum, old, untold, ..
            }) => {
                let old = old
                    .as_ref()
                    .map(|old| format!(", {old}"))
                    .unwrap_or_default();
                let untold = untold
                    .as_ref()
                    .map(|why| format!("; of some it is not known: {why}"));
                format!(
                    "how far they are{old}: {sum}{}\n",
                    untold.unwrap_or_default()
                )
            }
            None => {
                "how far they are is not told yet: ask again in a minute\n".to_owned()
            }
        };
        let mut rows = plan.open_rows();
        rows.sort_by(|one, other| orders.by_row(task, one, other));
        for row in rows {
            let points = row
                .points
                .map(|points| format!("  points {points}"))
                .unwrap_or_default();
            page += &format!(
                "  {}  {}{points}\n",
                Row::cut(&row.label),
                called::row(&row.owner)
            );
            if let Some(stage) = stages.and_then(|stages| stages.rows.get(row.id())) {
                page += &format!("    {stage}\n");
            }
        }
        let mut named = BTreeSet::new();
        let ended = task
            .events
            .iter()
            .rev()
            .filter_map(|event| match &event.body {
                Body::Finished(end) if end.seen.is_some() || !end.parts.is_empty() => {
                    Some(end)
                }
                _ => None,
            })
            .filter(|end| named.insert(end.row.as_str()));
        let mut ended = ended.take(ENDED_SHOWN).peekable();
        if ended.peek().is_some() {
            page += "the last that ended, each with what was seen of it live or what it leaves, and how each sentence stood\n";
        }
        for end in ended {
            let seen = end.seen.clone().or_else(|| task.look_tells(&end.row));
            let seen = seen.unwrap_or_else(|| match end.results.as_slice() {
                [] => "changes no program".to_owned(),
                results => format!("ended with {}", results.join(", ")),
            });
            let look = task.ended_look(Row::id_of(&end.row));
            page += &format!("  {}: {seen}\n", end.row);
            for part in &end.parts {
                let stands = part
                    .row
                    .as_ref()
                    .map_or("done".to_owned(), |row| format!("in {row}"));
                let live = look.map_or(String::new(), |look| look.of_part(&part.says));
                page += &format!("    {stands}: {}{live}\n", Row::cut(&part.says));
            }
        }
        let own = task.id.as_str();
        let spec: Result<Spec, _> = store.text(own, TaskFile::Spec)?.parse();
        let unread = spec.is_err();
        let spec = spec.unwrap_or_default();
        let features = spec.features().len();
        if features > 0 {
            let missing = Building::unbuilt(
                own,
                &spec,
                || Ok(index.shared()),
                |id| store.plan(id),
            )?;
            page += &format!(
                "features that no row builds, {} of {features}\n",
                missing.len()
            );
            if !missing.is_empty() {
                page += &format!("  {}\n", missing.join(", "));
            }
        } else if unread {
            page += "features that no row builds are not known: spec.md does not read\n";
        }
        Ok(Page(page))
    }
}

impl fmt::Display for Page {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

//! A member's next moves on open tasks, the asks it owes an answer, the closed tasks it owes a lessons row on and its
//! move PRs red at their head: what `co next` prints, each task read as the owner watch reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use co_core::{Build, ConfigError, MergeTable, MergedBy, Plan, PullRequestRef, Row, TaskId};
use co_github::{ByPr, GitHub};
use co_ledger::lessons::Table;
use co_messages::queue::Item;
use co_store::roster::{Roster, RosterError};
use co_store::store::{Snapshot, Store, StoreError};
use co_store::task::{Carries, MergeState, Merger, Merges, Moves, Step, Task, Tasks as _, Who};
use thiserror::Error;

/// A task's plan, whose open rows its team leads close or move on at execution.
const PLAN: &str = "plan.md";
/// A task's lessons, a row each member writes at learning.
const LESSONS: &str = "lessons.md";

/// A move a member owes on an open task, on one of its PRs or on the task itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    /// The task's id.
    pub task: String,
    /// The PR's link; empty for a move on the task itself.
    pub pr: String,
    /// Why it is the member's: each reason the owner watch gives, joined by `; `.
    pub why: String,
}

/// What GitHub did not tell of a PR, so `co next` cannot say whether it waits on the member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    /// Its merge state, which says whether its merge or its author moves next.
    Merge,
    /// How CI stands at its head.
    Ci,
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Unknown::Merge => "GitHub did not tell its merge state, so its move may be another's",
            Unknown::Ci => "GitHub did not tell how CI stands at its head",
        })
    }
}

/// A PR of an open task whose state GitHub did not tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    /// The task's id.
    pub task: String,
    /// The PR's link.
    pub pr: String,
    /// What GitHub did not tell.
    pub unknown: Unknown,
}

/// A member's next moves, the asks waiting on it, the lessons rows it owes, its move PRs red at their head, and the PRs
/// GitHub did not tell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Next {
    /// The moves, task by task in id order, each in the order the owner watch lists them.
    pub moves: Vec<Move>,
    /// The asks it owes an answer, as its queue holds them: each an [`Item::Ask`].
    pub asks: Vec<Item>,
    /// The closed tasks it owes a lessons row on, as its queue holds them.
    pub lessons: Vec<TaskId>,
    /// The links of its move PRs whose CI at their head failed on a check that ran.
    pub red: Vec<String>,
    /// The PRs whose move or CI GitHub did not tell.
    pub unread: Vec<Unread>,
}

/// Why `co next` has nothing to print.
#[derive(Debug, Error)]
pub enum NextError {
    /// The store did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The staff's roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The build's roles, which say who owes lessons, did not read.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// The session is no member.
    #[error("session {0} is neither on the staff nor a member of an open task, so nothing waits on it")]
    Stranger(String),
}

/// What `co next` reads besides the member's queue: the company's store, its build, how each repo merges, and GitHub,
/// none for a store whose PRs GitHub does not hold.
pub struct Reads<'r> {
    /// The company's store.
    pub store: &'r Store,
    /// The build, whose roles say who owes lessons.
    pub build: &'r Build,
    /// Who merges each repo's PRs.
    pub merge: &'r MergeTable,
    /// GitHub.
    pub github: Option<&'r dyn GitHub>,
}

impl Next {
    /// What waits on `member`, a session: its moves on each open task, as the owner watch reads them, with `carry`
    /// counting the verdicts a merge of main carried; the asks and owed lessons rows of its `queue`; and its
    /// move PRs whose CI at their head failed on a check that ran. A PR GitHub did not tell of is unread, never passed
    /// or nobody's move.
    pub fn of(member: &str, reads: &Reads<'_>, carry: &mut dyn Carries, queue: Vec<Item>) -> Result<Next, NextError> {
        let around = Around {
            roster: Roster::of(reads.store)?,
            snapshot: reads.store.snapshot()?,
            build: reads.build,
        };
        let listing = around.snapshot.tasks()?;
        let open: Vec<&Task> = listing.tasks.iter().filter(|task| task.open()).collect();
        let joined = |task: &&Task| task.members.contains_key(member);
        if around.roster.by_session(member).is_none() && !open.iter().any(joined) {
            return Err(NextError::Stranger(member.to_owned()));
        }
        let merging = Merging::read(reads, &open, carry);
        let mut next = Next::default();
        for item in queue {
            match item {
                Item::Ask { .. } => next.asks.push(item),
                Item::Lessons { task } => next.lessons.push(task),
                Item::Unread { .. } => {}
            }
        }
        let staffing = around.roster.staffing();
        for task in &open {
            let (owe, rows) = (around.owe(task)?, around.rows(task)?);
            let moves = Moves {
                staffing: &staffing,
                owe: &owe,
                rows: &rows,
                merges: &merging,
            };
            let owners = task.turns(carry).next_owners(&moves);
            let on = owners.on.get(member).into_iter().flatten();
            next.moves.extend(on.map(|(pr, why)| Move {
                task: task.id.clone(),
                pr: pr.clone(),
                why: why.clone(),
            }));
            if joined(task) {
                next.unread.extend(merging.unread(task));
            }
        }
        if let Some(github) = reads.github {
            next.read_ci(github);
        }
        Ok(next)
    }

    /// Reads CI at the head of each PR a move is on, in one batch: red where a check that ran failed, unread where
    /// GitHub did not tell.
    fn read_ci(&mut self, github: &dyn GitHub) {
        let mut on: BTreeMap<&str, &str> = BTreeMap::new();
        for one in self.moves.iter().filter(|one| !one.pr.is_empty()) {
            on.entry(one.pr.as_str()).or_insert(one.task.as_str());
        }
        let refs: Vec<PullRequestRef> = on.keys().filter_map(|url| url.parse().ok()).collect();
        let ci = if refs.is_empty() {
            ByPr::new()
        } else {
            match github.checks(&refs) {
                Ok(ci) => ci,
                Err(error) => {
                    tracing::warn!(%error, "co_watch::next::Next::read_ci: GitHub did not tell CI at the move PRs' heads");
                    ByPr::new()
                }
            }
        };
        let (mut red, mut unread) = (Vec::new(), Vec::new());
        for (url, task) in on {
            match url.parse().ok().and_then(|pr: PullRequestRef| ci.get(&pr)) {
                Some(ci) if ci.red() => red.push(url.to_owned()),
                Some(_) => {}
                None => unread.push(Unread {
                    task: task.to_owned(),
                    pr: url.to_owned(),
                    unknown: Unknown::Ci,
                }),
            }
        }
        self.red = red;
        self.unread.extend(unread);
    }
}

/// `co next`: one line a move, ask, owed lessons row, red PR or unread PR; a line saying so when there is none.
impl fmt::Display for Next {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let none = self.moves.is_empty() && self.asks.is_empty() && self.lessons.is_empty();
        if none && self.red.is_empty() && self.unread.is_empty() {
            return writeln!(f, "nothing waits on you");
        }
        for m in &self.moves {
            let on = if m.pr.is_empty() {
                String::new()
            } else {
                format!(" {}", m.pr)
            };
            let prefix = format!("{}: ", m.pr);
            let why: Vec<&str> = m
                .why
                .split("; ")
                .map(|w| w.strip_prefix(prefix.as_str()).unwrap_or(w))
                .collect();
            writeln!(f, "move: {}{on}: {}", m.task, why.join("; "))?;
        }
        for ask in &self.asks {
            if let Item::Ask { id, from, .. } = ask {
                writeln!(f, "ask: {id} from {}, unanswered", from.0)?;
            }
        }
        for task in &self.lessons {
            writeln!(
                f,
                "lessons: {task}: write yours (co lessons {task} --body-file -, rows or none)"
            )?;
        }
        for url in &self.red {
            writeln!(f, "CI red: {url}")?;
        }
        for unread in &self.unread {
            writeln!(f, "unread: {} {}: {}", unread.task, unread.pr, unread.unknown)?;
        }
        Ok(())
    }
}

/// What a task's owners are read against besides its events: the staff's roster, the store as committed, and the
/// build.
struct Around<'s> {
    roster: Roster,
    snapshot: Snapshot<'s>,
    build: &'s Build,
}

impl Around<'_> {
    /// The members of a task at learning with no lessons row yet; none at any other step.
    fn owe(&self, task: &Task) -> Result<Vec<String>, NextError> {
        if task.step() != Step::Learning {
            return Ok(Vec::new());
        }
        let exempt: Vec<&str> = self.roster.owe_none(task, self.build)?.into_iter().collect();
        let table = Table::from(self.snapshot.text(&task.id, LESSONS)?.as_str());
        Ok(table
            .owing(task, &exempt)
            .into_iter()
            .map(|owing| owing.session.to_owned())
            .collect())
    }

    /// The open rows of a task's plan at execution; none at any other step.
    fn rows(&self, task: &Task) -> Result<Vec<Row>, NextError> {
        if task.step() != Step::Execution {
            return Ok(Vec::new());
        }
        Ok(Plan::from(self.snapshot.text(&task.id, PLAN)?.as_str()).open_rows())
    }
}

/// What GitHub and the merge table tell the owner watch: the merge state of each PR at its merge turn, read in one
/// batch; who merges it, by its repo; and whether the PR a hold waits on is still open.
struct Merging<'r> {
    table: &'r MergeTable,
    states: ByPr<MergeState>,
    /// The PRs at their merge turn whose merge state GitHub did not tell.
    untold: BTreeSet<String>,
    /// Every PR an open task links and has not settled.
    open: BTreeSet<String>,
}

impl<'r> Merging<'r> {
    /// The merge states of `open`'s PRs at their merge turn, as `reads.github` tells them; none without GitHub.
    fn read(reads: &Reads<'r>, open: &[&Task], carry: &mut dyn Carries) -> Merging<'r> {
        let mut merging = Merging {
            table: reads.merge,
            states: ByPr::new(),
            untold: BTreeSet::new(),
            open: BTreeSet::new(),
        };
        let mut at_merge = Vec::new();
        for task in open {
            let mut turns = task.turns(carry);
            for url in task.prs.keys().filter(|url| !task.settled.contains_key(*url)) {
                merging.open.insert(url.clone());
                if turns.turn(url).is_some_and(|turn| turn.who == Who::Merge) {
                    at_merge.push(url.clone());
                }
            }
        }
        let Some(github) = reads.github else {
            return merging;
        };
        let refs: Vec<PullRequestRef> = at_merge.iter().filter_map(|url| url.parse().ok()).collect();
        if !refs.is_empty() {
            match github.merge_states(&refs) {
                Ok(states) => merging.states = states,
                Err(error) => {
                    tracing::warn!(%error, "co_watch::next::Merging::read: GitHub did not tell the merge states");
                }
            }
        }
        merging.methods(github);
        let untold = at_merge.into_iter().filter(|url| merging.state(url).is_none());
        merging.untold = untold.collect();
        merging
    }

    /// Reads the merge methods of each repo with a PR GitHub cannot rebase, which counts as such only where the repo
    /// merges by rebase alone, as the gate's merge method does: elsewhere a merge commit or a squash lands it, and so
    /// it does where the methods do not read.
    fn methods(&mut self, github: &dyn GitHub) {
        let mut alone: BTreeMap<String, bool> = BTreeMap::new();
        for (pr, state) in self.states.iter_mut().filter(|(_, state)| !state.rebaseable) {
            let repo = pr.repo.as_str();
            let rebase_alone = *alone.entry(repo.to_owned()).or_insert_with(|| {
                github
                    .merge_methods(repo)
                    .inspect_err(|error| {
                        tracing::warn!(%error, %repo, "co_watch::next::Merging::methods: the merge methods did not read");
                    })
                    .is_ok_and(|methods| methods.rebase && !methods.merge)
            });
            state.rebaseable = !rebase_alone;
        }
    }

    /// The PRs of `task` at their merge turn whose merge state GitHub did not tell.
    fn unread(&self, task: &Task) -> Vec<Unread> {
        task.prs
            .keys()
            .filter(|url| self.untold.contains(*url))
            .map(|url| Unread {
                task: task.id.clone(),
                pr: url.clone(),
                unknown: Unknown::Merge,
            })
            .collect()
    }
}

impl Merges for Merging<'_> {
    /// The owner where a repo's PRs merge by the owner alone; else the manager, who merges a company repo's PRs on
    /// their authors' merge lines. A link that names no PR is the owner's, so nobody else is rung for it.
    fn owner(&self, url: &str, _state: Option<&MergeState>) -> Merger {
        match url.parse::<PullRequestRef>() {
            Ok(pr) if self.table.merger_of(&pr.repo) == MergedBy::Owner => Merger::Owner,
            Ok(_) => Merger::Manager,
            Err(error) => {
                tracing::warn!(%error, %url, "co_watch::next::Merging::owner: the link names no PR");
                Merger::Owner
            }
        }
    }

    fn state(&self, url: &str) -> Option<MergeState> {
        self.states.get(&url.parse::<PullRequestRef>().ok()?).cloned()
    }

    fn pending(&self, until: &str) -> bool {
        self.open.contains(until)
    }
}

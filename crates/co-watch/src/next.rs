//! A member's next moves on open tasks, the asks it owes an answer, the closed tasks it owes its answer on and its
//! move PRs red at their head: what `co next` prints, each task read as the owner watch reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use co_core::daemon::Route;
use co_core::{MergeTable, MergedBy, Plan, PullRequestRef, Refusal, Repo, Row, TaskId};
use co_github::{ByPr, GitHub, KeptCarry};
use co_messages::answer::{Answer, Asking};
use co_messages::queue::{Item, OpenRoute};
use co_store::roster::{Roster, RosterError};
use co_store::store::{Snapshot, Store, StoreError};
use co_store::task::{Carries, MergeState, Merger, Merges, Moves, Step, Task, TaskFile, Tasks as _};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// `watch.next`: what waits on the caller.
pub struct NextRoute;

impl Route for NextRoute {
    const NAME: &'static str = "watch.next";
    type Ask = ();
    type Answer = Next;
    const WRITES: bool = false;
}

/// The daemon's answer to [`NextRoute`]: its store folded at each ask, with the daemon's one carry.
pub struct Nexts {
    /// The store.
    pub store: Arc<Store>,
    /// Who merges each repo's PRs.
    pub merge: MergeTable,
    /// Where the merge states and CI of the caller's PRs are read.
    pub github: Arc<dyn GitHub + Send + Sync>,
    /// What the daemon has read of GitHub to tell which earlier verdicts count.
    pub carry: Arc<KeptCarry>,
    /// The caller's open items.
    pub items: Arc<dyn Answer<OpenRoute>>,
}

impl Answer<NextRoute> for Nexts {
    fn answer(&self, asking: &Asking, (): ()) -> Result<Next, Refusal> {
        let items = self.items.answer(asking, ())?;
        let reads = Reads {
            store: &self.store,
            merge: &self.merge,
            github: Some(&*self.github),
        };
        self.carry
            .lend(|carry| Next::of(asking.session.as_str(), &reads, carry, items))
            .map_err(|error| Refusal::new(error.to_string()))
    }
}

/// A move a member owes on an open task, on one of its PRs or on the task itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    /// The task's id.
    pub task: String,
    /// The PR's link; empty for a move on the task itself.
    pub pr: String,
    /// Why it is the member's: each reason the owner watch gives, joined by `; `.
    pub why: String,
}

/// What GitHub did not tell of a PR, so `co next` cannot say whether it waits on the member.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unknown {
    /// Its merge state, which says whether its merge or its author moves next.
    Merge,
    /// How CI stands at its head.
    Ci,
    /// Which earlier verdicts count at its head, which says whose move it is.
    Carry,
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Unknown::Merge => "GitHub did not tell its merge state, so its move may be another's",
            Unknown::Ci => "GitHub did not tell how CI stands at its head",
            Unknown::Carry => "GitHub did not tell which earlier verdicts count, so whose move it is is not known",
        })
    }
}

/// A PR of an open task whose state GitHub did not tell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unread {
    /// The task's id.
    pub task: String,
    /// The PR's link.
    pub pr: String,
    /// What GitHub did not tell.
    pub unknown: Unknown,
}

/// A member's next moves, the asks waiting on it, the answers it owes on what it
/// learned, its move PRs red at their head, and the PRs
/// GitHub did not tell.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Next {
    /// The moves, task by task in id order, each in the order the owner watch lists them.
    pub moves: Vec<Move>,
    /// The asks it owes an answer, as its queue holds them: each an [`Item::Ask`].
    pub asks: Vec<Item>,
    /// The closed tasks it has not said yet what it learned on, as its queue holds them.
    pub learned: Vec<TaskId>,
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
    /// The session is no member.
    #[error("session {0} is neither on the staff nor a member of an open task, so nothing waits on it")]
    Stranger(String),
}

/// What `co next` reads besides the member's queue: the company's store, how each repo merges, and GitHub,
/// none for a store whose PRs GitHub does not hold.
pub struct Reads<'r> {
    /// The company's store.
    pub store: &'r Store,
    /// Who merges each repo's PRs.
    pub merge: &'r MergeTable,
    /// GitHub.
    pub github: Option<&'r dyn GitHub>,
}

impl Next {
    /// What waits on `member`, a session: its moves on each open task, as the owner watch reads them, with `carry`
    /// counting the verdicts a merge of main carried; the asks and owed answers of its `queue`; and its
    /// move PRs whose CI at their head failed on a check that ran. A PR GitHub did not tell of is unread, never passed
    /// or nobody's move.
    pub fn of<C: Carries + ?Sized>(
        member: &str,
        reads: &Reads<'_>,
        carry: &mut C,
        queue: Vec<Item>,
    ) -> Result<Next, NextError> {
        let around = Around {
            roster: Roster::of(reads.store)?,
            snapshot: reads.store.snapshot()?,
        };
        let listing = around.snapshot.tasks()?;
        let open: Vec<&Task> = listing.tasks.iter().filter(|task| task.open()).collect();
        let joined = |task: &&Task| task.members.contains_key(member);
        if around.roster.by_session(member).is_none() && !open.iter().any(joined) {
            return Err(NextError::Stranger(member.to_owned()));
        }
        carry.expect(&open.iter().flat_map(|task| task.unsettled()).collect::<Vec<_>>());
        let merging = Merging::read(reads, &open, carry);
        let mut next = Next::default();
        for item in queue {
            match item {
                Item::Ask { .. } => next.asks.push(item),
                Item::Learned { task } => next.learned.push(task),
                Item::Unread { .. } => {}
            }
        }
        let staffing = around.roster.staffing();
        for task in &open {
            let rows = around.rows(task)?;
            let moves = Moves {
                staffing: &staffing,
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
                next.unread.extend(owners.unread.iter().map(|pr| Unread {
                    task: task.id.clone(),
                    pr: pr.clone(),
                    unknown: Unknown::Carry,
                }));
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

/// `co next`: one line a move, ask, owed answer, red PR or unread PR; a line saying so when there is none.
impl fmt::Display for Next {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let none = self.moves.is_empty() && self.asks.is_empty() && self.learned.is_empty();
        if none && self.red.is_empty() && self.unread.is_empty() {
            return writeln!(f, "nothing waits on you; the watcher wakes you when something does");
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
                writeln!(f, "ask: {id} from {from}, unanswered")?;
            }
        }
        for task in &self.learned {
            writeln!(
                f,
                "learned: {task}: say what you learned (co memory learned {task} <N-… or nothing>)"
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
}

impl Around<'_> {
    /// The open rows of a task's plan at execution; none at any other step.
    fn rows(&self, task: &Task) -> Result<Vec<Row>, NextError> {
        if task.step() != Step::Execution {
            return Ok(Vec::new());
        }
        Ok(Plan::from(self.snapshot.text(&task.id, TaskFile::Plan)?.as_str()).open_rows())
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
    /// The merge states of `open`'s PRs at their merge turn, as `reads.github` tells them; none without GitHub. A PR
    /// whose turn the carry cannot tell is not at it: its task's owners tell it unread.
    fn read<C: Carries + ?Sized>(reads: &Reads<'r>, open: &[&Task], carry: &mut C) -> Merging<'r> {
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
                if turns.complete(url).unwrap_or(false) {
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
        let mut alone: BTreeMap<Repo, bool> = BTreeMap::new();
        for (pr, state) in self.states.iter_mut().filter(|(_, state)| !state.rebaseable) {
            let repo = &pr.repo;
            let rebase_alone = *alone.entry(repo.clone()).or_insert_with(|| {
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

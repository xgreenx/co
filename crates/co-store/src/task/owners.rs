//! Whose move an open task waits on, from its events, its plan rows and what the gate and GitHub say of its PRs.

use std::collections::BTreeSet;

use co_core::company::{OWNER, OWNER_WORD};
use co_core::{MANAGER, PrState, Row, TEAM_LEAD};
use co_github::{MergeStatus, ReviewDecision};
use indexmap::{IndexMap, IndexSet};

use super::{Carries, MergeState, Step, Turn, Turns, Who};

/// Whose move an open task waits on: each member that owns it, with why. With none, `held` says why the task rests: its
/// step, a blocker to the owner, or PRs that wait on the owner's merge or an outside author; empty while nobody owns a
/// move the task still needs. `on` splits each owner's moves by subject: the PR a move is on, or "" for a move on the
/// task as a whole, with its reason.
#[derive(Clone, Debug, Default)]
pub struct Owners {
    /// Each owner, with every reason it owns a move, in the order found.
    pub by: IndexMap<String, String>,
    /// Why the task rests, when nobody owns a move.
    pub held: String,
    /// Each owner's reasons by the PR the move is on, "" for the task as a whole.
    pub on: IndexMap<String, IndexMap<String, String>>,
    /// The PRs whose turn is not known, as GitHub did not tell which earlier verdicts count.
    pub unread: Vec<String>,
}

/// A move some members own: why, and the PR it is on, "" for the task as a whole.
struct Found {
    members: Vec<String>,
    why: String,
    pr: String,
}

impl Found {
    fn new(members: &[&str], why: impl Into<String>, pr: &str) -> Found {
        Found {
            members: members.iter().map(|m| (*m).to_owned()).collect(),
            why: why.into(),
            pr: pr.to_owned(),
        }
    }
}

impl Owners {
    fn held(why: impl Into<String>) -> Owners {
        Owners {
            held: why.into(),
            ..Owners::default()
        }
    }

    /// Each move `found` names, by its members; a move whose members are all gone falls to `managers`, who staff it
    /// again.
    fn of(found: impl IntoIterator<Item = Found>, managers: &[&str]) -> Owners {
        let mut on: IndexMap<String, IndexMap<String, Vec<String>>> = IndexMap::new();
        for Found { members, why, pr } in found {
            let members = if members.is_empty() {
                managers.iter().map(|m| (*m).to_owned()).collect()
            } else {
                members
            };
            for member in members {
                on.entry(member)
                    .or_default()
                    .entry(pr.clone())
                    .or_default()
                    .push(why.clone());
            }
        }
        let join = |whys: &mut dyn Iterator<Item = &String>| {
            let whys: IndexSet<&str> = whys.map(String::as_str).collect();
            whys.into_iter().collect::<Vec<_>>().join("; ")
        };
        Owners {
            by: on
                .iter()
                .map(|(member, subjects)| (member.clone(), join(&mut subjects.values().flatten())))
                .collect(),
            held: String::new(),
            on: on
                .iter()
                .map(|(member, subjects)| {
                    let subjects = subjects.iter().map(|(pr, whys)| (pr.clone(), join(&mut whys.iter())));
                    (member.clone(), subjects.collect())
                })
                .collect(),
            unread: Vec::new(),
        }
    }
}

/// Who merges a PR at its merge turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Merger {
    /// The owner alone: no grant, window or rule lets a member.
    Owner,
    /// The manager, under the owner's window.
    Manager,
    /// The PR's team lead.
    TeamLead,
}

/// What the gate and GitHub tell a task's owners: who merges an approved PR, its merge state, and whether the time a
/// PR is held until is still pending.
pub trait Merges {
    /// Who merges `url` at its merge turn, in GitHub's merge `state`.
    fn owner(&self, url: &str, state: Option<&MergeState>) -> Merger;

    /// GitHub's merge state of `url`; none where GitHub did not answer.
    fn state(&self, url: &str) -> Option<MergeState>;

    /// Whether `until`, a PR a hold waits on, has not settled while an open task links it.
    fn pending(&self, until: &str) -> bool;
}

/// The members a task's moves skip: the fired, who own nothing. [`Roster::staffing`](crate::roster::Roster::staffing)
/// reads them from the roster.
#[derive(Clone, Debug)]
pub struct Staffing<'m> {
    /// The fired members.
    pub gone: &'m BTreeSet<String>,
}

/// What a task's owners are read against besides its events.
#[derive(Clone, Copy)]
pub struct Moves<'m> {
    /// Who is around.
    pub staffing: &'m Staffing<'m>,
    /// The task's open plan rows, at execution.
    pub rows: &'m [Row],
    /// What the gate and GitHub say of its PRs.
    pub merges: &'m dyn Merges,
}

/// What keeps GitHub's merge button from working on an approved PR.
enum Stop {
    /// It rests, as "waits on …".
    Rests(String),
    /// Its author's move, as an instruction.
    Authors(String),
}

impl<'t, C: Carries + ?Sized> Turns<'t, '_, C> {
    /// Whose move the task waits on, from its events alone. An open blocker to the owner holds it; another open blocker
    /// is its addressee's. Otherwise by step: intake and triage are the managers', or at triage the members whose route
    /// agreement is missing; discovery, planning and knowledge the team leads'; execution each open PR's turn, else
    /// with no open PR the team leads', naming each open plan row; learning the managers'. Clarification rests but
    /// for its open PRs' turns, done rests, and so does a PR only the owner merges,
    /// except a covered one whose manager approve naming the covers is missing, which is the managers' move. A PR rests
    /// too while it is held until a time that has not settled, while it is the open PR whose head is its base, or, once
    /// reviewed or approved, on an outside author. A PR whose GitHub merge state conflicts, is behind or asks for
    /// changes is its author's. Fired members own nothing: a move only they held falls to the managers, and a team
    /// lead's move falls to the managers when the task has none.
    pub fn next_owners(&mut self, moves: &Moves<'_>) -> Owners {
        let task = self.task;
        let gone = moves.staffing.gone;
        if !task.open() {
            return Owners::held("done");
        }
        let blockers = task.open_blockers();
        let to_owner: Vec<&str> = blockers
            .iter()
            .filter(|b| b.to == OWNER_WORD)
            .map(|b| b.id.as_str())
            .collect();
        if !to_owner.is_empty() {
            return Owners::held(format!("blocker {} to {OWNER}", to_owner.join(", ")));
        }
        let managers = task.holding(&[MANAGER], gone);
        if !blockers.is_empty() {
            let found = blockers.iter().map(|b| {
                let holders = task.holding(&[b.to.as_str()], gone);
                Found::new(&holders, format!("answer blocker {}", b.id), "")
            });
            return Owners::of(found, &managers);
        }
        let leads = task.holding(&[TEAM_LEAD], gone);
        let leads = if leads.is_empty() { managers.clone() } else { leads };
        match task.step() {
            // The questions hold the task's own move; an open PR's turn still goes on.
            Step::Clarification => self.pr_owners(
                &managers,
                moves,
                Owners::held(format!("clarification: its questions wait on {OWNER}")),
            ),
            Step::Triage if !task.route_pending().is_empty() => {
                let pending = task.route_pending();
                let roles: IndexSet<&str> = pending.iter().flatten().map(String::as_str).collect();
                let roles: Vec<&str> = roles.into_iter().collect();
                Owners::of(
                    [Found::new(&task.holding(&roles, gone), "agree the route", "")],
                    &managers,
                )
            }
            Step::Triage if task.route.is_some() => {
                Owners::of([Found::new(&managers, "move triage on", "")], &managers)
            }
            Step::Intake | Step::Triage => Owners::of([Found::new(&managers, "route it", "")], &managers),
            Step::Execution => {
                let idle = if !moves.rows.is_empty() {
                    let rows: Vec<String> = moves.rows.iter().map(Row::to_string).collect();
                    let why = format!("close or move on plan rows {}", rows.join("; "));
                    Owners::of([Found::new(&leads, why, "")], &managers)
                } else if task.standing {
                    Owners::held("standing: waits on the next alert")
                } else {
                    Owners::of([Found::new(&leads, "name the next PR or step on", "")], &managers)
                };
                self.pr_owners(&managers, moves, idle)
            }
            Step::Learning => Owners::of([Found::new(&managers, "close it", "")], &managers),
            step => Owners::of([Found::new(&leads, format!("move {step} on"), "")], &managers),
        }
    }

    /// Each open PR's turn; `idle` when no PR is open.
    fn pr_owners(&mut self, managers: &[&'t str], moves: &Moves<'_>, idle: Owners) -> Owners {
        let task = self.task;
        let gone = moves.staffing.gone;
        let (mut found, mut held, mut unread) = (Vec::new(), Vec::new(), Vec::new());
        for url in task.prs.keys().filter(|url| !task.settled.contains_key(*url)) {
            match self.pr_moves(url, managers, moves) {
                Ok((moved, rests)) => {
                    found.extend(moved);
                    held.extend(rests);
                }
                Err(error) => {
                    tracing::warn!(%error, "co_store::task::Turns::pr_owners: whose move the PR is is not known");
                    held.push(format!("{url}: GitHub did not tell which earlier verdicts count"));
                    unread.push(url.clone());
                }
            }
        }
        for one in &mut found {
            one.members.retain(|m| !m.is_empty() && !gone.contains(m));
        }
        let owners = match (found.is_empty(), held.is_empty()) {
            (true, false) => Owners::held(held.join("; ")),
            (true, true) => idle,
            (false, _) => Owners::of(found, managers),
        };
        Owners { unread, ..owners }
    }

    /// The moves an open PR's turn gives, and why it rests where it gives none.
    fn pr_moves(
        &mut self,
        url: &str,
        managers: &[&'t str],
        moves: &Moves<'_>,
    ) -> Result<(Vec<Found>, Vec<String>), C::Error> {
        let task = self.task;
        let (mut found, mut held) = (Vec::new(), Vec::new());
        let Some(turn) = self.turn(url)? else {
            return Ok((found, held));
        };
        let sha = turn.sha.as_deref().unwrap_or_default();
        let developer: Vec<&str> = task.developer(url, moves.staffing.gone).into_iter().collect();
        let notify: Vec<&str> = turn.notify.iter().map(String::as_str).collect();
        let outside = task.outside.contains_key(url);
        match turn.who {
            Who::Author if outside && !task.thread(url).is_empty() => {
                held.push(format!("{url} waits on its outside author"));
            }
            Who::Author => found.push(Found::new(&developer, format!("{url}: its author"), url)),
            Who::Merge if outside => held.push(format!("{url} waits on its outside author's merge")),
            Who::Merge => {
                if let Some(until) = task.holds.get(url).filter(|until| moves.merges.pending(until)) {
                    held.push(format!("{url} waits on {until}"));
                    return Ok((found, held));
                }
                let state = moves.merges.state(url);
                match Self::merge_stop(url, state.as_ref()) {
                    Some(Stop::Rests(rest)) => held.push(format!("{url} {rest}")),
                    Some(Stop::Authors(fix)) => found.push(Found::new(&developer, format!("{url}: {fix}"), url)),
                    None => match moves.merges.owner(url, state.as_ref()) {
                        Merger::Owner if self.cover_waits_on_manager(url, sha)? => {
                            let why = format!(
                                "{url}: your approve with `--checks covers:P-…`, naming the decision the other \
                                 covering approves name, or {OWNER} merges it"
                            );
                            found.push(Found::new(managers, why, url));
                        }
                        Merger::Owner => held.push(format!("{url} waits on {OWNER}'s merge")),
                        Merger::Manager => {
                            found.push(Found::new(
                                managers,
                                format!("{url}: your merge, under {OWNER}'s window"),
                                url,
                            ));
                        }
                        Merger::TeamLead => found.push(Found::new(&notify, format!("{url}: your merge"), url)),
                    },
                }
            }
            _ if !turn.decide.is_empty() => {
                // The turn wakes the team lead to decide and each objector it approved over, who answers it.
                let objecting = self.objectors(url, Some(sha), None)?;
                let (standing, deciding): (Vec<&str>, Vec<&str>) = notify
                    .iter()
                    .partition(|m| objecting.iter().any(|(member, _)| member == *m));
                let why = format!(
                    "{url}: decide the round on the {} changes: keep it with `changes`, or approve again to hand it \
                     back to its objector",
                    turn.decide.join(", ")
                );
                found.push(Found::new(&deciding, why, url));
                if !standing.is_empty() {
                    found.push(Found::new(&standing, format!("{url}: your verdict"), url));
                }
            }
            _ if matches!(notify.as_slice(), [only] if task.prs.get(url).is_some_and(|author| author == only)) => {
                let positions = Turn::positions(&turn.missing);
                let asked = if positions.is_empty() {
                    "its reviewers"
                } else {
                    &positions
                };
                let why = format!("{url}: ask {asked} for a verdict");
                found.push(Found::new(&notify, why, url));
            }
            _ if !turn.missing.is_empty() => {
                let named = Turn::positions(&turn.missing);
                found.push(Found::new(
                    &notify,
                    format!("{url}: your verdict ({named} missing)"),
                    url,
                ));
            }
            _ => found.push(Found::new(&notify, format!("{url}: your verdict"), url)),
        }
        Ok((found, held))
    }

    /// What keeps GitHub's merge button from working on an approved PR, when its author or nobody can act on it; none
    /// for the merge owner's move, or for [`Merges::owner`] to judge an approval GitHub still needs. A draft is its
    /// author's to mark ready, whoever merges it; a held one rests before this is
    /// asked. A PR whose base is another open
    /// PR's head waits on that PR: merged now, it would land in that PR's branch. GitHub reports BEHIND only where a
    /// branch rule requires an up-to-date branch, the one case a PR merges main. `rebaseable` is false only
    /// for a PR GitHub cannot rebase in a repo that merges by rebase alone, and counts once GitHub has computed the
    /// state: while it reads UNKNOWN, `canBeRebased` is false too.
    fn merge_stop(url: &str, state: Option<&MergeState>) -> Option<Stop> {
        let state = state?;
        let settled = match state.state {
            PrState::Merged => Some("merged"),
            PrState::Closed => Some("closed"),
            PrState::Open => None,
        };
        Some(if let Some(settled) = settled {
            // GitHub settles it before co's next sync records it: without this a merged PR rings "your merge".
            Stop::Rests(format!("waits on co's sync: GitHub reports it {settled}"))
        } else if state.status == MergeStatus::Draft {
            Stop::Authors(format!("mark it ready (gh pr ready {url})"))
        } else if let Some(base) = &state.stacked_on {
            Stop::Rests(format!("waits on {base}, its base, to merge first"))
        } else if matches!(state.status, MergeStatus::Dirty | MergeStatus::Behind) {
            Stop::Authors("merge main".to_owned())
        } else if !state.rebaseable && state.status != MergeStatus::Unknown {
            Stop::Authors("open it again from main with its own commits: GitHub cannot rebase it".to_owned())
        } else if state.decision == Some(ReviewDecision::ChangesRequested) {
            Stop::Authors("answer the changes requested on GitHub".to_owned())
        } else {
            return None;
        })
    }
}

//! Whose move an open task waits on, from its events, its plan rows and what the gate and GitHub say of its PRs.

use co_core::{
    At,
    ChangeName,
    MANAGER,
    NamesChange as _,
    PrState,
    PullRequestRef,
    REVIEWER,
    TEAM_LEAD,
    company::{
        OWNER,
        OWNER_WORD,
    },
};
use co_github::{
    Blocked,
    MergeStatus,
};
use indexmap::{
    IndexMap,
    IndexSet,
};

use super::{
    Carries,
    MergeState,
    Step,
    Turn,
    Turns,
};
use crate::{
    Mover,
    Row,
    called::called,
    raised::TaskQuestions,
    roster::Absent,
};

/// Whose move an open task waits on: each member that owns it, with why. With none, `held` says why the task rests: its
/// step, a blocker to the owner, or PRs that wait on the owner's merge or an outside author; empty while nobody owns a
/// move the task still needs. `on` splits each owner's moves by the change a move is on, none for a move on the task
/// as a whole, with its reasons.
#[derive(Clone, Debug, Default)]
pub struct Owners {
    /// Each owner, with every reason it owns a move, in the order found.
    pub by: IndexMap<String, String>,
    /// Why the task rests, when nobody owns a move.
    pub held: String,
    /// Each owner's reasons by the change the move is on, none for the task as a whole.
    pub on: IndexMap<String, IndexMap<Option<ChangeName>, IndexSet<String>>>,
    /// The PRs whose turn is not known, as GitHub did not tell which earlier verdicts count.
    pub unread: Vec<PullRequestRef>,
}

/// A move some members own: why, and the change it is on, none for the task as a whole.
struct Found {
    members: Vec<String>,
    why: String,
    on: Option<ChangeName>,
}

impl Found {
    fn new(members: &[&str], why: impl Into<String>, on: Option<&ChangeName>) -> Found {
        Found {
            members: members.iter().map(|m| (*m).to_owned()).collect(),
            why: why.into(),
            on: on.cloned(),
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
        let mut on: IndexMap<String, IndexMap<Option<ChangeName>, IndexSet<String>>> =
            IndexMap::new();
        for Found {
            members,
            why,
            on: change,
        } in found
        {
            let members = if members.is_empty() {
                managers.iter().map(|m| (*m).to_owned()).collect()
            } else {
                members
            };
            for member in members {
                on.entry(member)
                    .or_default()
                    .entry(change.clone())
                    .or_default()
                    .insert(why.clone());
            }
        }
        let told = |subjects: &IndexMap<Option<ChangeName>, IndexSet<String>>| {
            let whys = subjects
                .iter()
                .flat_map(|(on, whys)| whys.iter().map(move |why| (on, why)));
            let whys: IndexSet<String> = whys
                .map(|(on, why)| match on {
                    Some(change) => format!("{change}: {why}"),
                    None => why.clone(),
                })
                .collect();
            whys.into_iter().collect::<Vec<_>>().join("; ")
        };
        Owners {
            by: on
                .iter()
                .map(|(member, subjects)| (member.clone(), told(subjects)))
                .collect(),
            held: String::new(),
            on,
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

/// What the gate and GitHub tell a task's owners: who merges an approved PR, and its merge state.
pub trait Merges {
    /// Who merges `pr` at its merge turn, in GitHub's merge `state`; none where GitHub did not list its files.
    fn owner(&self, pr: &PullRequestRef, state: Option<&MergeState>) -> Option<Merger>;

    /// GitHub's merge state of `pr`; none where GitHub did not answer.
    fn state(&self, pr: &PullRequestRef) -> Option<MergeState>;

    /// Whose move `pr` waits for, where that was judged and nothing changed since: then nothing else tells it.
    fn mover(&self, _pr: &PullRequestRef) -> Option<Mover> {
        None
    }
}

/// What a task's owners are read against besides its events.
#[derive(Clone, Copy)]
pub struct Moves<'m> {
    /// Who owns nothing.
    pub gone: &'m Absent,
    /// The task's open plan rows, at execution.
    pub rows: &'m [Row],
    /// What the gate and GitHub say of its PRs.
    pub merges: &'m dyn Merges,
    /// The questions asked in it.
    pub questions: &'m TaskQuestions,
    /// The time.
    pub now: At,
}

/// What keeps GitHub's merge button from working on an approved PR.
enum Stop {
    /// It rests, as "waits on …".
    Rests(String),
    /// Its author's move, as an instruction.
    Authors(String),
}

impl Stop {
    /// Who moves on what `blocked` says of a PR that stands as `state`; none where that is judged elsewhere: a missing approval by the merge owner, asked
    /// changes by [`MergeState::asks_changes`], and checks at the merge.
    fn of(blocked: Blocked, state: &MergeState) -> Option<Stop> {
        Some(match blocked {
            Blocked::Draft => Stop::Authors(
                "on hold or unfinished: read its last comment first".to_owned(),
            ),
            Blocked::After(first) => {
                Stop::Rests(format!("waits on {first}, its base, to merge first"))
            }
            Blocked::OtherBase => {
                Stop::Authors(format!("set its base to {}", state.default_branch))
            }
            Blocked::Conflicts | Blocked::Behind => {
                Stop::Authors(format!("merge {}", state.base))
            }
            Blocked::NeedsApproval
            | Blocked::ChangesRequested
            | Blocked::CiRed
            | Blocked::RequiredCheck => return None,
        })
    }
}

impl<'t, C: Carries + ?Sized> Turns<'t, '_, C> {
    /// Whose move the task waits on, from its events alone. An open blocker or blocking question to the owner holds it;
    /// another is its addressee's. Otherwise by step: intake and triage are the managers', or at triage the members whose route
    /// agreement is missing; discovery, planning and knowledge the team leads'; execution each open PR's turn, else
    /// with no open PR the team leads', naming each open plan row; learning the managers'. Clarification rests but
    /// for its open PRs' turns, done rests, and so does a PR only the owner merges. A PR rests
    /// too while its base is another open PR's head, or, once
    /// reviewed or approved, on an outside author. A PR whose GitHub merge state conflicts, is behind or asks for
    /// changes is its author's. Members who were fired or are off own nothing: a move only they held falls to the
    /// managers, and a team lead's move falls to the managers when the task has none.
    pub fn next_owners(&mut self, moves: &Moves<'_>) -> Owners {
        let task = self.task;
        let gone = moves.gone;
        if !task.open() {
            return Owners::held("done");
        }
        let blockers = moves.questions.holding(task);
        let to_owner: Vec<String> = blockers
            .iter()
            .filter(|b| b.to == OWNER_WORD)
            .map(|b| b.id.named())
            .collect();
        if !to_owner.is_empty() {
            return Owners::held(format!("{} to {OWNER}", to_owner.join(", ")));
        }
        let managers = task.holding(&[MANAGER], gone);
        if !blockers.is_empty() {
            let found = blockers.iter().map(|b| {
                let holders = task.holding(&[b.to.as_str()], gone);
                Found::new(&holders, format!("answer {}", b.id.named()), None)
            });
            return Owners::of(found, &managers);
        }
        let leads = task.holding(&[TEAM_LEAD], gone);
        let leads = if leads.is_empty() {
            managers.clone()
        } else {
            leads
        };
        match task.step() {
            // The questions hold the task's own move; an open PR's turn still goes on.
            Step::Clarification => self.pr_owners(
                &managers,
                moves,
                Owners::held(format!("clarification: its questions wait on {OWNER}")),
            ),
            Step::Triage if !task.route_pending().is_empty() => {
                let pending = task.route_pending();
                let roles: IndexSet<&str> =
                    pending.iter().flatten().map(String::as_str).collect();
                let roles: Vec<&str> = roles.into_iter().collect();
                Owners::of(
                    [Found::new(
                        &task.holding(&roles, gone),
                        "agree the route",
                        None,
                    )],
                    &managers,
                )
            }
            Step::Triage if task.route.is_some() => {
                Owners::of([Found::new(&managers, "move triage on", None)], &managers)
            }
            Step::Intake | Step::Triage => {
                Owners::of([Found::new(&managers, "route it", None)], &managers)
            }
            Step::Execution => {
                let idle = if !moves.rows.is_empty() {
                    let rows: Vec<String> =
                        moves.rows.iter().map(Row::to_string).collect();
                    let why = format!("close or move on plan rows {}", rows.join("; "));
                    Owners::of([Found::new(&leads, why, None)], &managers)
                } else if task.standing {
                    Owners::held("standing: waits on the next alert")
                } else {
                    Owners::of(
                        [Found::new(&leads, "name the next PR or step on", None)],
                        &managers,
                    )
                };
                self.pr_owners(&managers, moves, idle)
            }
            Step::Learning => {
                Owners::of([Found::new(&managers, "close it", None)], &managers)
            }
            step => Owners::of(
                [Found::new(&leads, format!("move {step} on"), None)],
                &managers,
            ),
        }
    }

    /// Each open change's turn, a PR's by its link; `idle` when none is open.
    fn pr_owners(
        &mut self,
        managers: &[&'t str],
        moves: &Moves<'_>,
        idle: Owners,
    ) -> Owners {
        let task = self.task;
        let gone = moves.gone;
        let (mut found, mut held, mut unread) = (Vec::new(), Vec::new(), Vec::new());
        for change in task.unsettled() {
            let shown = task.shown_by(change).cloned().map(ChangeName::from);
            let change = shown.as_ref().unwrap_or(change);
            match self.pr_moves(change, managers, moves) {
                Ok((moved, rests)) => {
                    found.extend(moved);
                    held.extend(rests);
                }
                Err(error) => {
                    // Each ask for the moves comes by here: whoever asks tells of what is `unread`.
                    tracing::debug!(%error, %change, "co_store::task::Turns::pr_owners: whose move the change is is not known");
                    held.push(format!(
                        "{change}: GitHub did not tell which earlier verdicts count"
                    ));
                    unread.extend(change.pull_request().cloned());
                }
            }
        }
        for one in &mut found {
            one.members.retain(|m| !m.is_empty() && !gone.has(m));
        }
        let owners = match (found.is_empty(), held.is_empty()) {
            (true, false) => Owners::held(held.join("; ")),
            (true, true) => idle,
            (false, _) => Owners::of(found, managers),
        };
        Owners { unread, ..owners }
    }

    /// The move on `pr` that `mover` names, or why it rests; none where its reviewers have it, since the thread that gave
    /// `turn` tells who of them is asked, and for what.
    fn judged_move(
        &mut self,
        pr: &ChangeName,
        mover: &Mover,
        turn: &Turn,
        thread: Option<&Mover>,
        (developer, managers): (&[&str], &[&str]),
    ) -> Result<Option<Result<Found, String>>, C::Error> {
        let one = |members: &[&str], why: String| Ok(Found::new(members, why, Some(pr)));
        Ok(Some(match mover {
            Mover::Author(_) if self.task.outside.contains_key(pr) => {
                Err(format!("{pr} waits on its outside author"))
            }
            Mover::Author(does) => one(developer, does.to_string()),
            Mover::Merger => {
                let leads = self.led_by(pr, turn.sha.as_ref())?;
                one(&leads, "your merge, by hand".to_owned())
            }
            Mover::Manager => one(managers, "your merge".to_owned()),
            Mover::Owner => Err(format!("{pr} waits on {OWNER}'s merge")),
            Mover::Holder => Err(format!("{pr} is held")),
            Mover::Nobody(comes) => Err(format!("{pr} {comes}")),
            Mover::Reviewers(_) | Mover::Lead if thread.is_some_and(Mover::reviews) => {
                return Ok(None);
            }
            Mover::Lead => {
                let leads = self.led_by(pr, turn.sha.as_ref())?;
                one(&leads, "decide the round of reviews".to_owned())
            }
            Mover::Reviewers(groups) => {
                let why = match groups.is_empty() {
                    true => "your verdict".to_owned(),
                    false => {
                        format!("your verdict ({} missing)", Turn::positions(groups))
                    }
                };
                one(&self.task.reviewers(pr, groups), why)
            }
        }))
    }

    /// The moves an open change's turn gives, and why it rests where it gives none.
    fn pr_moves(
        &mut self,
        pr: &ChangeName,
        managers: &[&'t str],
        moves: &Moves<'_>,
    ) -> Result<(Vec<Found>, Vec<String>), C::Error> {
        let task = self.task;
        let (mut found, mut held) = (Vec::new(), Vec::new());
        let Some(turn) = self.turn(pr)? else {
            return Ok((found, held));
        };
        let thread = turn.mover(moves.now);
        let sha = turn.sha.as_ref();
        let developer: Vec<&str> = task.developer(pr, moves.gone).into_iter().collect();
        let notify: Vec<&str> = turn.notify.iter().map(String::as_str).collect();
        let outside = task.outside.contains_key(pr);
        let judged = pr.pull_request().and_then(|link| moves.merges.mover(link));
        let judged = match judged {
            Some(mover) => self.judged_move(
                pr,
                &mover,
                &turn,
                thread.as_ref(),
                (&developer, managers),
            )?,
            None => None,
        };
        match judged {
            Some(Ok(one)) => {
                found.push(one);
                return Ok((found, held));
            }
            Some(Err(rests)) => {
                held.push(rests);
                return Ok((found, held));
            }
            None => {}
        }
        match thread {
            Some(Mover::Author(_))
                if outside && !task.thread(&pr.subject()).is_empty() =>
            {
                held.push(format!("{pr} waits on its outside author"));
            }
            Some(Mover::Author(_)) => {
                found.push(Found::new(&developer, "its author", Some(pr)))
            }
            None if outside => {
                held.push(format!("{pr} waits on its outside author's merge"))
            }
            None => {
                let Some(link) = pr.pull_request() else {
                    // GitHub knows nothing of it, so nobody but the lead merges its branch.
                    found.push(Found::new(&notify, "your merge", Some(pr)));
                    return Ok((found, held));
                };
                let state = moves.merges.state(link);
                match Self::merge_stop(state.as_ref()) {
                    Some(Stop::Rests(rest)) => held.push(format!("{pr} {rest}")),
                    Some(Stop::Authors(fix)) => {
                        found.push(Found::new(&developer, fix, Some(pr)))
                    }
                    None => match moves.merges.owner(link, state.as_ref()) {
                        None => {
                            held.push(format!("{pr}: whose merge it is is not read yet"))
                        }
                        Some(Merger::Owner) => {
                            held.push(format!("{pr} waits on {OWNER}'s merge"))
                        }
                        Some(Merger::Manager) => {
                            found.push(Found::new(
                                managers,
                                format!("your merge, under {OWNER}'s window"),
                                Some(pr),
                            ));
                        }
                        Some(Merger::TeamLead) => {
                            found.push(Found::new(&notify, "your merge", Some(pr)))
                        }
                    },
                }
            }
            _ if !turn.decide.is_empty() => {
                // The turn wakes the team lead to decide and each objector it approved over, who answers it.
                let objecting = self.objectors(pr, sha, None)?;
                let (standing, deciding): (Vec<&str>, Vec<&str>) = notify
                    .iter()
                    .partition(|m| objecting.iter().any(|(member, _)| member == *m));
                let decided: Vec<String> = turn
                    .decide
                    .iter()
                    .map(|role| called(role).to_string())
                    .collect();
                let why = format!(
                    "decide the round on the {} changes: keep it with `changes`, or approve again to hand it \
                     back to its objector",
                    decided.join(", ")
                );
                found.push(Found::new(&deciding, why, Some(pr)));
                if !standing.is_empty() {
                    found.push(Found::new(&standing, "your verdict", Some(pr)));
                }
            }
            _ if matches!(notify.as_slice(), [only] if task.prs.get(pr).is_some_and(|author| author == only)) =>
            {
                let positions = Turn::positions(&turn.missing);
                let asked = match positions.is_empty() {
                    true => format!("its {}s", called(REVIEWER)),
                    false => positions,
                };
                let why = format!("ask {asked} for a verdict");
                found.push(Found::new(&notify, why, Some(pr)));
            }
            _ if !turn.missing.is_empty() => {
                let named = Turn::positions(&turn.missing);
                found.push(Found::new(
                    &notify,
                    format!("your verdict ({named} missing)"),
                    Some(pr),
                ));
            }
            _ => found.push(Found::new(&notify, "your verdict", Some(pr))),
        }
        Ok((found, held))
    }

    /// What keeps GitHub's merge button from working on an approved PR, when its author or nobody can act on it; none
    /// for the merge owner's move, or for [`Merges::owner`] to judge an approval GitHub still needs. A draft is its
    /// author's, whoever merges it. A PR whose base is another open PR's head waits on that PR: merged now, it would
    /// land in that PR's branch. GitHub reports BEHIND only where a branch rule requires an up-to-date branch, the one
    /// case a PR merges its base. A PR GitHub cannot rebase is its author's only in a repo that merges by rebase alone, and
    /// once GitHub has computed the state: while it reads UNKNOWN, `canBeRebased` is false too.
    fn merge_stop(state: Option<&MergeState>) -> Option<Stop> {
        let state = state?;
        let settled = match state.state {
            PrState::Merged => Some("merged"),
            PrState::Closed => Some("closed"),
            PrState::Open => None,
        };
        Some(if let Some(settled) = settled {
            // GitHub settles it before co's next sync records it: without this a merged PR rings "your merge".
            Stop::Rests(format!("waits on co's sync: GitHub reports it {settled}"))
        } else if let Some(stop) =
            state.blocks().find_map(|blocked| Stop::of(blocked, state))
        {
            stop
        } else if !state.rebaseable
            && state.methods.rebase_alone()
            && state.status != MergeStatus::Unknown
        {
            Stop::Authors(format!(
                "open it again from {} with its own commits: GitHub cannot rebase it",
                state.base
            ))
        } else if state.asks_changes() {
            Stop::Authors("answer the changes requested on GitHub".to_owned())
        } else {
            return None;
        })
    }
}

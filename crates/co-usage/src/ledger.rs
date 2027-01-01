//! Which tasks a turn serves, and the tokens and time each task took by member and by kind.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fmt,
};

use co_core::{
    MANAGER,
    PullRequestRef,
};
use co_store::{
    board::ListedStep,
    stamp::UtcDay,
    task::Step,
};
use indexmap::IndexMap;
use jiff::{
    SignedDuration,
    Timestamp,
    civil::Date,
};

use crate::{
    document::{
        Active,
        Ask,
        Document,
        MemberSpend,
        StepTime,
        TaskSpend,
        VERSION,
    },
    job::JobSpend,
    tokens::{
        Tokens,
        round4,
    },
    turn::ClosedTurn,
};

/// One session as the tasks know it: the key it shows under, every key `co` filed it under, its role per task, its
/// Claude ids, and its role and name on the standing staff, if it is on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    /// The key it shows under.
    pub key: String,
    /// Its role on each task, in the order first listed.
    pub roles: IndexMap<String, String>,
    /// Its Claude session ids.
    pub claude: BTreeSet<String>,
    /// Every key `co` filed it under.
    pub keys: BTreeSet<String>,
    /// Its role on the standing staff.
    pub standing: Option<String>,
    /// Its name on the standing staff, which names its launcher's folder in another harness.
    pub name: Option<String>,
}

impl Member {
    /// A member with `key` and no role yet.
    fn of(key: &str) -> Member {
        Member {
            key: key.to_owned(),
            keys: BTreeSet::from([key.to_owned()]),
            ..Member::default()
        }
    }

    /// The members of `ask`, merged by Claude id: `co` can file one session under its app id and its Claude id, and the
    /// transcript must count once. The app id names the merged member; its role on a task wins. A standing member is
    /// read too, whether or not a task lists it. `tied` adds each app id's Claude ids from the process records and the
    /// message log.
    pub fn all(ask: &Ask, tied: &BTreeMap<String, BTreeSet<String>>) -> Vec<Member> {
        let mut rows: IndexMap<String, Member> = IndexMap::new();
        for task in &ask.tasks {
            for row in &task.members {
                let member = rows
                    .entry(row.session.clone())
                    .or_insert_with(|| Member::of(&row.session));
                member
                    .roles
                    .entry(task.id.clone())
                    .or_insert_with(|| row.role.clone());
                member.claude.extend(row.claude.iter().cloned());
            }
        }
        for row in ask.staff.iter().flatten() {
            let member = rows
                .entry(row.session.clone())
                .or_insert_with(|| Member::of(&row.session));
            member.standing = Some(row.role.clone());
            member.name = Some(row.name.clone());
        }
        for member in rows.values_mut() {
            let own = member
                .key
                .strip_prefix("local_")
                .unwrap_or(&member.key)
                .to_owned();
            member.claude.insert(own);
        }
        for (host, ids) in tied {
            if let Some(member) = rows.get_mut(host) {
                member.claude.extend(ids.iter().cloned());
            }
        }
        let mut sorted: Vec<Member> = rows.into_values().collect();
        sorted.sort_by_key(|member| !member.key.starts_with("local_"));
        let mut merged: Vec<Member> = Vec::new();
        for member in sorted {
            let Some(into) = merged
                .iter_mut()
                .find(|known| !known.claude.is_disjoint(&member.claude))
            else {
                merged.push(member);
                continue;
            };
            for (task, role) in member.roles {
                into.roles.entry(task).or_insert(role);
            }
            into.claude.extend(member.claude);
            into.keys.extend(member.keys);
            if into.standing.is_none() {
                into.standing = member.standing;
                into.name = member.name;
            }
        }
        for member in &mut merged {
            member.claude.remove("");
        }
        merged
    }

    /// Whether it manages: the manager's turns cover every task.
    fn manages(&self) -> bool {
        self.roles.values().any(|role| role == MANAGER)
    }
}

/// What a turn's refs resolve against: each PR's tasks and every task's id.
pub struct Tasks {
    by_pr: HashMap<String, Vec<String>>,
    known: BTreeSet<String>,
}

impl Tasks {
    /// The tasks of `ask`: each PR's tasks by `owner/repo#n` and by `#n`.
    pub fn of(ask: &Ask) -> Tasks {
        let mut by_pr: HashMap<String, BTreeSet<String>> = HashMap::new();
        for task in &ask.tasks {
            for pr in &task.prs {
                let PullRequestRef { repo, number } = &pr.url;
                for named in [format!("{repo}#{number}"), format!("#{number}")] {
                    by_pr.entry(named).or_default().insert(task.id.clone());
                }
            }
        }
        Tasks {
            by_pr: by_pr
                .into_iter()
                .map(|(pr, tasks)| (pr, tasks.into_iter().collect()))
                .collect(),
            known: ask.tasks.iter().map(|task| task.id.clone()).collect(),
        }
    }

    /// The member's tasks `found` names: by id, else by its PRs. A standing member serves any task it names.
    pub fn resolve(&self, found: &[impl AsRef<str>], member: &Member) -> Vec<String> {
        let mine = |task: &str| {
            if member.standing.is_some() {
                self.known.contains(task)
            } else {
                member.roles.contains_key(task)
            }
        };
        let tasks: Vec<String> = found
            .iter()
            .map(AsRef::as_ref)
            .filter(|found| mine(found))
            .map(str::to_owned)
            .collect();
        if !tasks.is_empty() {
            return tasks;
        }
        found
            .iter()
            .flat_map(|found| self.by_pr.get(found.as_ref()).into_iter().flatten())
            .filter(|task| mine(task))
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// The tasks a turn serves. A member session works one task at a time: a turn naming none continues the last; the
    /// manager's turns cover every task, so one naming none is tied to none. A standing member serves the task a
    /// request names, by its prompt, the messages its inbox read printed or a hook carried to it, or its verdict, until
    /// the next request; an id its tools only read about names nothing.
    pub fn focus(
        &self,
        turn: &ClosedTurn,
        member: &Member,
        current: &[String],
    ) -> Vec<String> {
        let named = self.resolve(turn.named(), member);
        if member.standing.is_some() {
            return match (&turn.asked, named.is_empty()) {
                (_, false) => named,
                (None, true) => current.to_vec(),
                (Some(asked), true) => self.resolve(asked, member),
            };
        }
        let named = if named.is_empty() {
            self.resolve(&turn.used, member)
        } else {
            named
        };
        if !named.is_empty() {
            named
        } else if member.manages() {
            Vec::new()
        } else {
            current.to_vec()
        }
    }
}

/// A task's tokens as they add up.
#[derive(Default)]
struct Spent {
    total: Tokens,
    kinds: IndexMap<String, Tokens>,
    members: IndexMap<String, MemberSpend>,
    agents: u64,
}

/// What tokens went to on a task whose members list the member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// Work on the task.
    Work,
    /// A turn a notice woke that only looked.
    Waiting,
    /// A subagent launched to review.
    Review,
}

impl fmt::Display for Use {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Use::Work => "work",
            Use::Waiting => "waiting",
            Use::Review => "review",
        })
    }
}

/// A turn's or an agent's tokens, as the ledger adds them.
#[derive(Clone, Copy, Debug)]
pub struct Charge<'a> {
    /// The tasks it counts for, split evenly; none for the member's untied spend.
    pub tasks: &'a [String],
    /// Who spent them.
    pub member: &'a Member,
    /// What for.
    pub kind: Use,
    /// The tasks it gave a verdict on: there it was a review.
    pub verdicts: &'a [&'a str],
    /// The tokens.
    pub tokens: &'a Tokens,
    /// The UTC day its USD goes to; none for spend with no time, which no day counts.
    pub day: Option<Date>,
    /// Whether a subagent spent them.
    pub agent: bool,
}

/// Tokens by task, by member and by kind, what no task can be named for, what each member's jobs of a model spent, and
/// when each task was worked on. A standing member on a role in `briefed` counts on a task under its role's own kind.
#[derive(Default)]
pub struct Ledger {
    briefed: BTreeSet<String>,
    /// The first UTC day whose turns and agents count; none counts them all.
    since: Option<Date>,
    tasks: IndexMap<String, Spent>,
    untied: IndexMap<String, Tokens>,
    jobs: IndexMap<String, Tokens>,
    spans: HashMap<String, Vec<(Timestamp, Timestamp)>>,
    days: BTreeMap<Date, f64>,
}

impl Ledger {
    /// A ledger counting the roles in `briefed` under their own kind, the turns and agents from the day `since` on.
    pub fn new(briefed: BTreeSet<String>, since: Option<Date>) -> Ledger {
        Ledger {
            briefed,
            since,
            ..Ledger::default()
        }
    }

    /// Notes that `tasks` were worked on from `start` to `end`.
    pub fn span(
        &mut self,
        tasks: &[String],
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    ) {
        let (Some(begun), Some(ended)) = (start, end) else {
            return;
        };
        for task in tasks {
            self.spans
                .entry(task.clone())
                .or_default()
                .push((begun, begun.max(ended)));
        }
    }

    /// Adds a turn's or an agent's tokens to its tasks, split evenly, or to the member's untied spend when it names
    /// none, and its USD to the UTC day it was spent either way.
    pub fn add(&mut self, charge: &Charge<'_>) {
        let Charge {
            tasks,
            member,
            kind,
            verdicts,
            tokens,
            day,
            agent,
        } = *charge;
        if day < self.since {
            return;
        }
        // Only an agent with no timestamped record has no day, and with no request recorded it cost nothing.
        if let Some(day) = day {
            *self.days.entry(day).or_default() += tokens.usd;
        }
        if tasks.is_empty() {
            self.untied
                .entry(member.key.clone())
                .or_default()
                .add(tokens, 1.0);
            return;
        }
        let share = 1.0 / tasks.len() as f64;
        for task in tasks {
            let held = member.roles.get(task);
            let role = held
                .or(member.standing.as_ref())
                .cloned()
                .unwrap_or_default();
            // A standing member on a task that does not list it is there to review, unless its role is on a brief.
            let here = if held.is_none() && self.briefed.contains(&role) {
                role.clone()
            } else if held.is_none() || verdicts.iter().any(|judged| judged == task) {
                Use::Review.to_string()
            } else {
                kind.to_string()
            };
            let spent = self.tasks.entry(task.clone()).or_default();
            spent.total.add(tokens, share);
            spent.kinds.entry(here).or_default().add(tokens, share);
            spent
                .members
                .entry(member.key.clone())
                .or_insert_with(|| MemberSpend {
                    role,
                    tokens: Tokens::default(),
                })
                .tokens
                .add(tokens, share);
            spent.agents += u64::from(agent);
        }
    }

    /// Adds a job of a model that ran for `member`, apart from its own turns, and its USD to the UTC day it ended.
    pub fn job(&mut self, member: &Member, job: &JobSpend) {
        *self.days.entry(job.at.utc_day()).or_default() += job.tokens.usd;
        self.jobs
            .entry(member.key.clone())
            .or_default()
            .add(&job.tokens, 1.0);
    }

    /// The answer's totals: each task's tokens and time in progress up to `now`, each member's untied tokens and jobs',
    /// and USD per day.
    pub fn document(self, ask: &Ask, now: Timestamp) -> Document {
        let steps: HashMap<&str, &[ListedStep]> = ask
            .tasks
            .iter()
            .map(|task| (task.id.as_str(), task.steps.as_slice()))
            .collect();
        let tasks = self
            .tasks
            .into_iter()
            .map(|(task, spent)| {
                let active = Active::of(
                    self.spans.get(&task).map_or(&[][..], Vec::as_slice),
                    steps.get(task.as_str()).copied().unwrap_or_default(),
                    now,
                );
                let spend = TaskSpend {
                    total: spent.total.plain(),
                    kinds: spent
                        .kinds
                        .into_iter()
                        .map(|(kind, tokens)| (kind, tokens.plain()))
                        .collect(),
                    members: spent
                        .members
                        .into_iter()
                        .map(|(key, spend)| {
                            (
                                key,
                                MemberSpend {
                                    role: spend.role,
                                    tokens: spend.tokens.plain(),
                                },
                            )
                        })
                        .collect(),
                    agents: spent.agents,
                    active,
                };
                (task, spend)
            })
            .collect();
        let plain = |by_member: IndexMap<String, Tokens>| -> IndexMap<String, Tokens> {
            by_member
                .into_iter()
                .map(|(member, tokens)| (member, tokens.plain()))
                .collect()
        };
        let days = self
            .days
            .into_iter()
            .map(|(day, usd)| (day.to_string(), round4(usd)))
            .collect();
        Document {
            v: VERSION,
            tasks,
            untied: plain(self.untied),
            jobs: plain(self.jobs),
            days,
            ..Document::default()
        }
    }
}

impl Active {
    /// How long someone worked on a task, members and agents at once counted once, in total and per step: the time from
    /// entering a step to entering the next, the last open until `now` or `done`.
    pub fn of(
        spans: &[(Timestamp, Timestamp)],
        steps: &[ListedStep],
        now: Timestamp,
    ) -> Active {
        let mut sorted = spans.to_vec();
        sorted.sort();
        let mut merged: Vec<(Timestamp, Timestamp)> = Vec::new();
        for (start, end) in sorted {
            match merged.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        let entered: Vec<(Step, Timestamp)> = steps
            .iter()
            .map(|listed| (listed.step, listed.at.into()))
            .collect();
        let mut per_step: IndexMap<Step, SignedDuration> = IndexMap::new();
        for (i, (name, start)) in entered.iter().enumerate() {
            if *name == Step::Done {
                break;
            }
            let end = entered.get(i + 1).map_or(now, |next| next.1);
            let worked = merged.iter().fold(SignedDuration::ZERO, |worked, (a, b)| {
                let (from, to) = ((*start).max(*a), end.min(*b));
                if to > from {
                    worked + to.duration_since(from)
                } else {
                    worked
                }
            });
            let step = per_step.entry(*name).or_insert(SignedDuration::ZERO);
            *step += worked;
        }
        let seconds =
            |worked: SignedDuration| worked.as_secs_f64().round_ties_even() as i64;
        let total = per_step
            .values()
            .fold(SignedDuration::ZERO, |total, worked| total + *worked);
        Active {
            seconds: seconds(total),
            steps: per_step
                .into_iter()
                .map(|(step, worked)| StepTime {
                    step,
                    seconds: seconds(worked),
                })
                .collect(),
        }
    }
}

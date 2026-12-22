//! One fidelity report over a window: each role agent's card load, each PR's counters and the issues agents filed;
//! `--json` for the morning report and the judge, one line for a reader.

use std::collections::{BTreeMap, BTreeSet};

use co_core::{At, SessionRecord};
use co_store::roster::Roster;
use co_store::store::{Store, StoreError};
use co_store::task::Task;
use indexmap::IndexMap;
use jiff::Timestamp;
use serde::Serialize;
use serde_json::ser::PrettyFormatter;

use crate::agents::{Agent, Load, Roles};
use crate::threads::{Post, PrCount};

/// The report's format: 2 reads each agent from the context it had at the window's start, and counts the issues filed
/// in the window.
const VERSION: u32 = 2;

/// What fidelity reads: the task store, its tasks, the role agents' transcripts and each role's title.
#[derive(Clone, Copy)]
pub struct Sources<'a> {
    /// The task store.
    pub store: &'a Store,
    /// Its tasks.
    pub tasks: &'a [Task],
    /// The agents whose transcripts were written to in the window.
    pub agents: &'a [Agent],
    /// Each role's title.
    pub roles: &'a Roles,
}

/// A role agent and how it got its card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AgentLoad {
    /// Its transcript.
    pub path: String,
    /// Its Claude session.
    pub session: String,
    /// Its role.
    pub role: String,
    /// The tasks it works on.
    pub tasks: Vec<String>,
    /// How it got its card.
    pub load: Load,
}

/// The fidelity report since a time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Its format.
    pub v: u32,
    /// The window's start, to the second.
    pub since: At,
    /// Each role agent, in transcript order.
    pub agents: Vec<AgentLoad>,
    /// Each PR posted on in the window, by task, then link order.
    pub prs: Vec<PrCount>,
    /// The issues role agents filed, under the one PR the filer's brief links, else its first task, else "".
    pub issues: IndexMap<String, Vec<String>>,
}

impl Report {
    /// The report since `since` over `agents`. A main session is a role agent when a session record ties it to a
    /// standing member or a task member.
    pub fn of(
        sources: Sources<'_>,
        since: Timestamp,
        records: &[SessionRecord],
        roster: &Roster,
    ) -> Result<Report, StoreError> {
        let Sources {
            store,
            tasks,
            agents,
            roles,
        } = sources;
        let by_id: BTreeMap<&str, &Task> = tasks.iter().map(|task| (task.id.as_str(), task)).collect();
        let start = At::from(since);
        let member = sources.members(roster, records);
        let mut loads = Vec::new();
        let mut issues: IndexMap<String, Vec<String>> = IndexMap::new();
        for agent in agents {
            let mine = if agent.subagent() {
                None
            } else {
                agent.session.as_ref().and_then(|session| member.get(session))
            };
            let named = mine.map_or_else(|| agent.tasks(), |(_, on)| on.clone());
            let Some(role) = agent.role(roles, mine.map(|(role, _)| role.as_str())) else {
                continue;
            };
            let prs = agent.prs();
            let under = match (prs.as_slice(), named.first()) {
                ([pr], _) => pr.clone(),
                (_, Some(task)) => task.clone(),
                (_, None) => String::new(),
            };
            for url in &agent.issues {
                issues.entry(under.clone()).or_default().push(url.clone());
            }
            let pins: BTreeSet<String> = named
                .iter()
                .filter_map(|id| by_id.get(id.as_str())?.pin.clone())
                .filter(|pin| !pin.is_empty())
                .collect();
            loads.push(AgentLoad {
                path: agent.path.display().to_string(),
                session: agent.session.clone().unwrap_or_default(),
                load: agent.load(&role, &pins),
                role,
                tasks: named,
            });
        }
        let mut prs = Vec::new();
        for task in tasks {
            for url in task.prs.keys() {
                let posts = Post::of_thread(store, task, url)?;
                prs.extend(PrCount::of(task, url, &posts, start));
            }
        }
        Ok(Report {
            v: VERSION,
            since: start,
            agents: loads,
            prs,
            issues,
        })
    }

    /// One line: card loads, the PRs past three rounds, change requests blocked on a crafted, costly finding, the
    /// citation rate and issues filed.
    pub fn summary(&self) -> String {
        let count = |load: Load| self.agents.iter().filter(|agent| agent.load == load).count();
        let loaded = count(Load::System) + count(Load::Pinned) + count(Load::Whole);
        let posts: usize = self.prs.iter().map(|pr| pr.posts).sum();
        let citing: usize = self.prs.iter().map(|pr| pr.citing).sum();
        let share = match posts {
            0 => "n/a".to_owned(),
            // Python's round, which takes a half to the even neighbour.
            _ => format!("{}%", (100.0 * citing as f64 / posts as f64).round_ties_even()),
        };
        format!(
            "fidelity since {}Z, each agent from its context then: cards {loaded}/{} role agents ({} part, {} none, {} off-pin); {} PRs, {} past 3 rounds, \
             {} blocked on crafted+costly, rule ids in {share} of {posts} review posts; {} issues filed",
            self.since.to_string().chars().take(16).collect::<String>(),
            self.agents.len(),
            count(Load::Part),
            count(Load::Unread),
            count(Load::Whole),
            self.prs.len(),
            self.prs.iter().filter(|pr| pr.past_bound()).count(),
            self.prs.iter().map(|pr| pr.crafted).sum::<usize>(),
            self.issues.values().map(Vec::len).sum::<usize>(),
        )
    }

    /// The whole report, as Python's `json.dumps(…, ensure_ascii=False, indent=1)` writes it.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        indented(self)
    }
}

/// `value` as Python's `json.dumps(…, ensure_ascii=False, indent=1)` writes it.
pub(crate) fn indented<T: Serialize>(value: &T) -> Result<String, serde_json::Error> {
    let mut out = Vec::new();
    value.serialize(&mut serde_json::Serializer::with_formatter(
        &mut out,
        PrettyFormatter::with_indent(b" "),
    ))?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

impl Sources<'_> {
    /// Each main session a record ties to a member: the member's role (its standing role, else the one it holds on
    /// most tasks, the first held on a tie) and the tasks it is on.
    fn members(&self, roster: &Roster, records: &[SessionRecord]) -> BTreeMap<String, (String, Vec<String>)> {
        let mut held: BTreeMap<&str, IndexMap<&str, usize>> = BTreeMap::new();
        let mut on: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for task in self.tasks {
            for (member, role) in &task.members {
                *held.entry(member).or_default().entry(role).or_default() += 1;
                on.entry(member).or_default().push(task.id.clone());
            }
        }
        let mut found = BTreeMap::new();
        for record in records {
            let (Some(host), Some(claude)) = (&record.host_session_id, &record.session_id) else {
                continue;
            };
            if host.is_empty() || claude.is_empty() {
                continue;
            }
            let standing = roster
                .by_session(host)
                .map(|member| member.role.as_str())
                .filter(|role| !role.is_empty());
            let most = held.get(host.as_str()).and_then(|roles| {
                roles
                    .iter()
                    .fold(None, |best: Option<(&str, usize)>, (role, n)| match best {
                        Some((_, top)) if top >= *n => best,
                        _ => Some((role, *n)),
                    })
                    .map(|(role, _)| role)
            });
            if let Some(role) = standing.or(most) {
                let tasks = on.get(host.as_str()).cloned().unwrap_or_default();
                found.insert(claude.clone(), (role.to_owned(), tasks));
            }
        }
        found
    }
}

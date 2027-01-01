//! Every member's kept turns charged to the tasks of an ask, its logs in the order they last changed, and what each
//! member does now.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    path::Path,
};

use co_core::{
    Presence,
    SessionRecord,
    Sessions,
};
use co_store::stamp::UtcDay;
use indexmap::IndexMap;
use jiff::Timestamp;

use super::{
    Held,
    Inner,
    Places,
    Tally,
};
use crate::{
    document::{
        Ask,
        Document,
        Live,
    },
    job::{
        JobSpend,
        Jobs,
    },
    ledger::{
        Charge,
        Ledger,
        Member,
        Tasks,
        Use,
    },
    live::Launcher,
    log::{
        Cursor,
        Kind,
    },
    reviews::Reviews,
    spend::Counted,
    transcript::AgentRead,
    turn::{
        ClosedTurn,
        Turn,
    },
};

impl Tally {
    /// Attributes every member's kept turns, those from the day it counts from on, to the tasks of `ask`, at `now`.
    pub(crate) fn attribute(
        &self,
        inner: &mut Inner,
        ask: &Ask,
        now: Timestamp,
    ) -> Document {
        let records = self.places.sessions.all();
        let unlisted = inner.unlisted
            + usize::from(inner.mail_unread)
            + usize::from(records.is_err());
        let records = records.unwrap_or_default();
        self.see(inner, &records);
        let inner = &*inner;
        let answering = self.answering(inner, ask, records, now);
        let mut ledger = Ledger::new(self.places.briefed(ask), ask.since);
        let mut live = IndexMap::new();
        let mut merged = IndexMap::new();
        for member in Member::all(ask, &inner.tied(&self.places.stored)) {
            live.insert(
                member.key.clone(),
                Walk::of(&answering, &member).charge(&mut ledger),
            );
            for job in answering.jobs(&self.places.jobs, &member) {
                ledger.job(&member, job);
            }
            for key in &member.keys {
                if *key != member.key {
                    merged.insert(key.clone(), member.key.clone());
                }
            }
        }
        Document {
            live,
            merged,
            pending: inner.pending.len(),
            unlisted,
            ..ledger.document(ask, now)
        }
    }

    /// What one answer for `ask` at `now` reads each member's logs against, with Claude Code's session `records`.
    fn answering<'a>(
        &'a self,
        inner: &'a Inner,
        ask: &'a Ask,
        records: Sessions,
        now: Timestamp,
    ) -> Answering<'a> {
        let staff = ask.staff.iter().flatten();
        let states = staff
            .clone()
            .map(|row| (row.session.as_str(), row.state))
            .collect();
        let spenders = staff
            .filter(|row| {
                Launcher::of(&self.places.harness, &row.name)
                    .spends()
                    .exists()
            })
            .map(|row| row.session.as_str())
            .collect();
        let mut sessions: HashMap<&str, Vec<&Path>> = HashMap::new();
        let mut agents: HashMap<&Path, Vec<(&Path, &AgentRead)>> = HashMap::new();
        for (path, held) in &inner.logs {
            match &held.log.cursor {
                Cursor::Session { .. } => {
                    if let Some(id) = held.session(path, &self.places.stored) {
                        sessions.entry(id).or_default().push(path);
                    }
                }
                // A subagent the first pass has not reached counts nothing yet, not even as an agent.
                Cursor::Agent { offset: 0, .. } if inner.pending.contains(path) => {}
                Cursor::Agent { read, .. } => {
                    if let Some(session) = path.parent().and_then(Path::parent) {
                        agents.entry(session).or_default().push((path, read));
                    }
                }
                Cursor::Wire { .. } | Cursor::Spends { .. } | Cursor::Jobs { .. } => {}
            }
        }
        Answering {
            inner,
            harness: &self.places.harness,
            tasks: Tasks::of(ask),
            reviews: self.verdicts.given().into(),
            history: Counted::read(&self.places.history),
            records,
            states,
            spenders,
            sessions,
            agents,
            now,
        }
    }
}

impl Places {
    /// The roles of `ask`'s standing members on a company brief, which count under their own kind; none when the
    /// build's roles file does not read.
    fn briefed(&self, ask: &Ask) -> BTreeSet<String> {
        let roles: BTreeSet<&str> = ask
            .staff
            .iter()
            .flatten()
            .map(|row| row.role.as_str())
            .collect();
        let mut briefed = BTreeSet::new();
        for role in roles {
            match self.build.briefed(role) {
                Ok(true) => {
                    briefed.insert(role.to_owned());
                }
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(
                        path = %self.build.path().display(),
                        %error,
                        "co usage: no role counts under its own kind"
                    );
                    return BTreeSet::new();
                }
            }
        }
        briefed
    }
}

impl Inner {
    /// Claude ids by the app id they belong to: those its process records showed, and those `co`'s log ties to it. A
    /// transcript goes to the app id most of its sends and reads name, when it outnumbers all others together; a read
    /// counts only for a message one app id read. The id of one that a process record showed stays with that app id alone,
    /// whoever wrote in the transcript before: it would count twice. `stored` holds the transcripts that no chat does.
    fn tied(&self, stored: &Path) -> BTreeMap<String, BTreeSet<String>> {
        let shown: BTreeSet<&String> = self.seen.values().flatten().collect();
        let mut found = self.seen.clone();
        for (path, held) in &self.logs {
            let id = held.session(path, stored).map(str::to_owned);
            let Some(id) = id.filter(|id| !shown.contains(id)) else {
                continue;
            };
            let named: Vec<&str> = held
                .log
                .sent
                .iter()
                .filter_map(|id| self.mail.sender(*id))
                .chain(
                    held.log
                        .read
                        .iter()
                        .filter_map(|id| self.mail.only_reader(*id)),
                )
                .collect();
            let mut counts: HashMap<&str, usize> = HashMap::new();
            for app in &named {
                *counts.entry(app).or_default() += 1;
            }
            let Some((app, count)) = counts.into_iter().max_by_key(|(_, count)| *count)
            else {
                continue;
            };
            if 2 * count > named.len() {
                found.entry(app.to_owned()).or_default().insert(id);
            }
        }
        found
    }
}

/// What one answer reads each member's logs against.
struct Answering<'a> {
    inner: &'a Inner,
    /// The harness launchers' folder.
    harness: &'a Path,
    tasks: Tasks,
    /// The verdicts the members gave.
    reviews: Reviews,
    /// What members in a vendor's CLI spent before their launcher recorded it, by member.
    history: BTreeMap<String, Vec<Counted>>,
    /// Claude Code's session records.
    records: Sessions,
    /// The standing members' states, by app id.
    states: HashMap<&'a str, Presence>,
    /// The standing members whose launcher records their turns, by app id: a message to one asks for its next turn.
    spenders: Vec<&'a str>,
    /// Each Claude id's transcripts.
    sessions: HashMap<&'a str, Vec<&'a Path>>,
    /// Each session's subagents, by the session's folder.
    agents: HashMap<&'a Path, Vec<(&'a Path, &'a AgentRead)>>,
    now: Timestamp,
}

impl<'a> Answering<'a> {
    /// The jobs of a model that ran for `member`, in the logs `jobs` names by each id a session of its own can have.
    fn jobs(&self, jobs: &Jobs, member: &Member) -> impl Iterator<Item = &'a JobSpend> {
        let logs = &self.inner.logs;
        let ids = member.keys.union(&member.claude);
        let ran: Vec<&Held> = ids
            .flat_map(|id| jobs.logs(id))
            .filter_map(|log| logs.get(&log))
            .collect();
        ran.into_iter().flat_map(|held| &held.log.jobs)
    }
}

/// One member's logs walked in the order they last changed, each turn charged as it comes, and where the member was
/// last.
struct Walk<'a> {
    answering: &'a Answering<'a>,
    member: &'a Member,
    /// Its launcher folder in another harness, by its name on the standing staff.
    launcher: Option<Launcher>,
    /// What each agent call was launched for, by its call id.
    launched: HashMap<String, Vec<String>>,
    /// The tasks its last turn worked on.
    current: Vec<String>,
    /// Its last turn's start and end.
    last: Option<(Option<Timestamp>, Option<Timestamp>)>,
    /// Its last turn came from its launcher's record.
    last_spends: bool,
    /// The last instant its counted history covers.
    counted_until: Option<Timestamp>,
}

impl<'a> Walk<'a> {
    /// The walk of `member`'s logs in `answering`.
    fn of(answering: &'a Answering<'a>, member: &'a Member) -> Walk<'a> {
        Walk {
            answering,
            member,
            launcher: member
                .name
                .as_deref()
                .map(|name| Launcher::of(answering.harness, name)),
            launched: HashMap::new(),
            current: Vec::new(),
            last: None,
            last_spends: false,
            counted_until: None,
        }
    }

    /// Charges its counted history, then each of its logs' turns and subagents in the order the logs last changed, to
    /// `ledger`; and what the member does now.
    fn charge(mut self, ledger: &mut Ledger) -> Live {
        self.history(ledger);
        let files = self.files();
        for path in &files {
            self.log(ledger, path);
        }
        let pending = files
            .iter()
            .any(|path| self.answering.inner.pending.contains(*path));
        self.live(pending)
    }

    /// Charges the days its CLI's own store counted.
    fn history(&mut self, ledger: &mut Ledger) {
        let answering = self.answering;
        for row in answering
            .history
            .get(&self.member.key)
            .into_iter()
            .flatten()
        {
            // A row closes its day at `until`, the next midnight for a whole day: its spend is on `day`.
            ledger.add(&Charge {
                tasks: &[],
                member: self.member,
                kind: Use::Work,
                verdicts: &[],
                tokens: &row.tokens(&self.answering.inner.prices),
                day: Some(row.day),
                agent: false,
            });
            self.counted_until = Some(
                self.counted_until
                    .map_or(row.until, |known| known.max(row.until)),
            );
        }
    }

    /// Its transcripts and its launcher's logs, in the order they last changed.
    fn files(&self) -> Vec<&'a Path> {
        let answering = self.answering;
        let launcher = self.launcher.as_ref();
        let mut files: Vec<&Path> = self
            .member
            .claude
            .iter()
            .flat_map(|id| {
                answering
                    .sessions
                    .get(id.as_str())
                    .into_iter()
                    .flatten()
                    .copied()
            })
            .chain(
                answering
                    .inner
                    .logs
                    .iter()
                    .filter(|(path, held)| {
                        matches!(held.log.cursor.kind(), Kind::Wire | Kind::Spends)
                            && launcher.is_some_and(|launcher| launcher.holds(path))
                    })
                    .map(|(path, _)| path.as_path()),
            )
            .collect();
        let changed = |path: &Path| {
            answering
                .inner
                .logs
                .get(path)
                .and_then(|held| held.log.changed)
        };
        files.sort_by(|a, b| changed(a).cmp(&changed(b)).then_with(|| a.cmp(b)));
        files
    }

    /// Charges the turns of the log at `path`, then its subagents.
    fn log(&mut self, ledger: &mut Ledger, path: &Path) {
        let answering = self.answering;
        let Some(held) = answering.inner.logs.get(path) else {
            return;
        };
        if held.log.cursor.kind() == Kind::Spends {
            for spend in &held.log.spends {
                let asked: BTreeSet<String> = spend
                    .asked
                    .iter()
                    .flat_map(|message| {
                        answering.inner.mail.named(message, &answering.spenders)
                    })
                    .collect();
                self.turn(
                    ledger,
                    &Turn::summed(
                        spend.at,
                        asked.into_iter().collect(),
                        spend.tokens.clone(),
                    )
                    .into(),
                    true,
                );
            }
        } else {
            for turn in held.log.every_turn() {
                self.turn(ledger, &turn, false);
            }
        }
        self.subagents(ledger, path);
    }

    /// Charges `turn` to the tasks it works on, from the launcher's record when `spends`.
    fn turn(&mut self, ledger: &mut Ledger, turn: &ClosedTurn, spends: bool) {
        // A turn the history counted is no turn of the launcher's record: the record starts after it.
        if spends
            && let (Some(until), Some(at)) = (self.counted_until, turn.at)
            && at <= until
        {
            return;
        }
        self.current = self.answering.tasks.focus(turn, self.member, &self.current);
        let kind = if turn.notice && !turn.acted {
            Use::Waiting
        } else {
            Use::Work
        };
        for agent in turn.agents() {
            self.launched.insert(agent.clone(), self.current.clone());
        }
        ledger.add(&Charge {
            tasks: &self.current,
            member: self.member,
            kind,
            verdicts: &self
                .answering
                .reviews
                .within(self.member, turn.at, turn.end),
            tokens: &turn.tokens(),
            day: turn.at.map(UtcDay::utc_day),
            agent: false,
        });
        ledger.span(&self.current, turn.at, turn.end);
        self.last = Some((turn.at, turn.end));
        self.last_spends = spends;
    }

    /// Charges the subagents of the session whose transcript is `log`, those it launched first, each to the tasks of
    /// the turn that launched it, else to those its prompt names.
    fn subagents(&mut self, ledger: &mut Ledger, log: &Path) {
        let answering = self.answering;
        let session = log.with_extension("");
        let mut subagents = answering
            .agents
            .get(session.as_path())
            .cloned()
            .unwrap_or_default();
        subagents.sort_by(|a, b| {
            a.1.meta
                .depth
                .cmp(&b.1.meta.depth)
                .then_with(|| a.0.cmp(b.0))
        });
        for (_, agent) in subagents {
            let owners = agent
                .meta
                .tool_use
                .as_ref()
                .and_then(|call| self.launched.get(call))
                .filter(|owners| !owners.is_empty())
                .cloned()
                .unwrap_or_else(|| answering.tasks.resolve(&agent.named(), self.member));
            for nested in &agent.turn.agents {
                self.launched.insert(nested.clone(), owners.clone());
            }
            let at = agent.start.or(self.last.and_then(|(at, _)| at));
            let kind = if agent.review() {
                Use::Review
            } else {
                Use::Work
            };
            ledger.add(&Charge {
                tasks: &owners,
                member: self.member,
                kind,
                verdicts: &answering
                    .reviews
                    .within(self.member, agent.start, agent.end),
                tokens: &agent.turn.total(),
                day: at.map(UtcDay::utc_day),
                agent: true,
            });
            ledger.span(&owners, agent.start, agent.end);
        }
    }

    /// What the member does now, once its logs are walked; `pending` when one of them is not read to its end.
    fn live(self, pending: bool) -> Live {
        let answering = self.answering;
        let member = self.member;
        let agents = member
            .claude
            .iter()
            .flat_map(|id| answering.inner.metas.get(id).into_iter().flatten())
            .filter(|meta| meta.fresh(answering.now))
            .filter_map(|meta| meta.running(&self.launched, &answering.tasks, member))
            .collect();
        let working = answering
            .states
            .get(member.key.as_str())
            .is_some_and(|state| *state == Presence::Working);
        let started = self
            .launcher
            .as_ref()
            .filter(|_| working)
            .and_then(Launcher::turn_start);
        let busy = started.is_some()
            || member.keys.iter().any(|key| {
                answering.records.presence(key, SessionRecord::alive, false)
                    == Presence::Working
            });
        // Since when: a busy session's turn began at its prompt, an idle one's ended at its last record. A harness
        // member's running turn is in no record until it ends, so its start is the launcher's.
        let mut since = started
            .or_else(|| self.last.and_then(|(at, end)| if busy { at } else { end }));
        // agy's turns reach `usage.jsonl` only at their end, so mid-turn its last one names the previous work;
        // Kimi's wire logs the running turn from its prompt on.
        let mut focus = if started.is_some() && self.last_spends {
            Vec::new()
        } else {
            self.current
        };
        // A log not read to its end may hold later turns: what the read part names is not what the member does now.
        if pending {
            focus = Vec::new();
            since = started;
        }
        Live {
            busy,
            focus,
            agents,
            since: since.map(|since| since.to_string()),
        }
    }
}

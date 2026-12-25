//! The reviewers' calls: once a linked request is no draft, each seat its route names gets one open ask with the link,
//! for one member of it. A push before the verdict leaves the ask where it is; one after it calls the same member again
//! at once, whatever the checks say. The ask ends with the verdict, and the watcher takes it back once the request
//! merges, closes, turns draft or is held.

mod board;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::slice;
use std::sync::Arc;
use std::time::Duration;
use std::{fmt, io};

use co_core::{
    At, CompanyRoles, Config, Decision, GateName, Group, MANAGER, PrState, Presence, PullRequestRef, Refusal, Sha,
    ShortSha as _, StaffRow, TEAM_LEAD,
};
use co_github::{Carry, CarryError, FileDiff, GitHub, GitHubError, KeptCarry, Measured};
use co_messages::members::{KeptStaff, Members};
use co_messages::messages::record::Wake;
use co_messages::msg::notices::{NoticeError, WatcherSends};
use co_store::index::Index;
use co_store::raised::TaskQuestions;
use co_store::roster::{Roster, Standing};
use co_store::store::ReadStore;
use co_store::task::{Cast, OwnChecks, Task, TaskFile, Tasks as _, Turn};
use co_store::{OwnerCell, Plan};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use board::{CallBoard, CallNews, CalledSends, CallsRoute, Followed, OpenSeat};

use self::board::Moved;
use crate::duty::{Duty, News, Tell};
use crate::recalls::{Push, Pushes, Reader as PushReader};
use crate::unbegun::Attendance;

/// How often the requests are read with no change of a task and no event, at least.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// How long the call for the lead's verdict waits at one lead that has not begun, while another has fewer.
const TURN: Duration = Duration::from_secs(10 * 60);

/// The shortest sleep: a moment that is past stays so while the passes fail, and they never run without a rest.
const PAUSE: Duration = Duration::from_secs(60);

/// How long after a read that GitHub refused it is asked again.
const AGAIN: Duration = Duration::from_secs(5 * 60);

/// The duty: one pass at each change of a task and each event of a request.
pub struct Calls<G, A> {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The store, whose plans name who works on a request beside its author.
    pub store: Arc<ReadStore>,
    /// Takes an ask back, over the log that holds the members' asks and holds.
    pub sends: WatcherSends,
    /// GitHub, which tells each request's newest commit and its files.
    pub github: Arc<G>,
    /// Which earlier verdicts count at a head, kept by the events that come.
    pub carry: Arc<KeptCarry>,
    /// Which reviews a request needs.
    pub config: Config,
    /// Who is at work, at rest or off.
    pub attendance: A,
    /// What GitHub told of.
    pub news: CallNews,
    /// Where the open seats are shown.
    pub board: CallBoard,
    /// Where it is written whom the files that the approves name would have called.
    pub pushes: Pushes,
    /// What the passes before found.
    pub looked: Looked,
}

/// What a pass leaves for the next one.
#[derive(Debug, Default)]
pub struct Looked {
    /// Each request as GitHub last told it.
    live: HashMap<PullRequestRef, Live>,
    /// The open seats of each request at the commit named, and how many events its task had then: they stay the same
    /// until another event or commit.
    vacant: HashMap<PullRequestRef, (usize, Sha, Vec<Vacant>)>,
    /// When a request whose files did not read is read again, or a call closed without a verdict goes out again.
    next: Option<Timestamp>,
}

/// A request as GitHub told it.
#[derive(Debug, Clone)]
struct Live {
    sha: Sha,
    /// Whether it is open and no draft.
    ready: bool,
    /// The files it changes, both names of a renamed one.
    files: Vec<String>,
    read: Timestamp,
}

/// The calls that are out, by the link of their request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CallsTold(BTreeMap<String, Vec<Call>>);

/// A call that is out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Call {
    /// The positions that fill the seat.
    group: Group,
    /// Whom it asks: a member's session, or the manager's role.
    to: String,
    /// Since when.
    at: At,
    /// What it says.
    text: String,
    /// The newest commit while its ask was open.
    sha: Sha,
    /// Whether it says that nobody can fill the seat.
    nobody: bool,
    /// Since when its ask is closed without a verdict.
    closed: Option<At>,
    /// Which lead had it before and did not begin in [`TURN`]: it moves once.
    #[serde(default)]
    from: Option<String>,
}

impl Call {
    /// Until when its reader may read on, though its ask is closed since `closed`.
    fn until(closed: At) -> Timestamp {
        Timestamp::from(closed) + EVERY
    }

    /// Whether its reader may still read at `now`.
    fn read_on(&self, now: Timestamp) -> bool {
        !self.nobody && self.closed.is_none_or(|closed| now < Call::until(closed))
    }
}

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum CallsError {
    /// The tasks, the roster or who is at work did not read.
    #[error(transparent)]
    Staff(#[from] Refusal),
    /// GitHub did not tell the requests.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// An ask was not taken back.
    #[error(transparent)]
    Taking(#[from] NoticeError),
}

/// A seat that no verdict fills at the newest commit.
#[derive(Debug, Clone)]
struct Vacant {
    group: Group,
    /// Who gave the last verdict for it at an older commit, and when.
    last: Option<(String, At)>,
}

impl Vacant {
    /// Whether a verdict of its own came after `call`, which that ended.
    fn ended(&self, call: &Call) -> bool {
        self.last.as_ref().is_some_and(|(_, at)| *at > call.at)
    }

    fn is_leads(&self) -> bool {
        self.group.iter().any(|role| role == TEAM_LEAD)
    }
}

/// An open request whose reviewers are the duty's to call and that no word holds.
struct Open {
    pr: PullRequestRef,
    task: String,
    title: String,
    /// The plan rows it is for.
    rows: Vec<String>,
    /// The session of the member that linked it.
    author: String,
    /// The session of its task's lead; none where the task has none or the lead wrote it.
    lead: Option<String>,
    /// Whether its author may stand for the reviews every request needs.
    own: bool,
    events: usize,
    /// Its task, where that changed since the last look.
    changed: Option<Task>,
}

impl Open {
    /// Those of `index`, each once, by the task it belongs to.
    fn all(
        (index, roster): (&Index, &Roster),
        config: &Config,
        questions: &TaskQuestions,
        looked: &Looked,
    ) -> Vec<Open> {
        let mut open = Vec::new();
        for task in index.tasks() {
            let events = task.events.len();
            for (pr, author) in task.unsettled_links() {
                let owner = index.task_of(&pr.into()).ok().flatten();
                let ours = owner.is_some_and(|owner| owner.id == task.id)
                    && task.linked_at(pr).is_some_and(|at| config.routing.calls_reviewers(at));
                if !ours || questions.blocks(task, pr) {
                    continue;
                }
                let author = task.member_id(author);
                let links = index.tasks().filter(|task| task.prs.contains_key(pr));
                let same = looked.vacant.get(pr).is_some_and(|(then, ..)| *then == events);
                open.push(Open {
                    pr: pr.clone(),
                    task: task.id.clone(),
                    title: task.title.clone(),
                    rows: task.rows_of(pr).to_vec(),
                    author: author.to_owned(),
                    lead: task
                        .standing_lead(roster)
                        .filter(|lead| *lead != author)
                        .map(str::to_owned),
                    own: OwnChecks::<()>::allowed(&config.approvals.merge, pr, links),
                    events,
                    changed: (!same).then(|| task.clone()),
                });
            }
        }
        open
    }
}

/// A request to call for, with the members it may fall to.
struct Round<'a> {
    open: &'a Open,
    sha: &'a Sha,
    members: &'a Members,
    rows: &'a [StaffRow],
    /// The sessions that work on it beside its author.
    helpers: BTreeSet<String>,
}

/// What decides whom a seat is called for.
struct Choice<'a> {
    vacant: &'a Vacant,
    /// Whom its last call asked, where they may still read.
    reads: Option<&'a str>,
    /// Who holds another seat of the request.
    busy: BTreeSet<String>,
    /// Who got a call in this pass.
    given: &'a BTreeSet<String>,
    leads: &'a LeadCalls,
}

/// How many calls for a lead's verdict each has that it has not answered.
#[derive(Debug, Default)]
struct LeadCalls(HashMap<String, usize>);

impl LeadCalls {
    /// Those of `told` for a seat of `vacant` that no verdict has ended.
    fn of(told: &CallsTold, vacant: &HashMap<PullRequestRef, Vec<Vacant>>, now: Timestamp) -> LeadCalls {
        let mut leads = LeadCalls::default();
        for (pr, seats) in vacant {
            let calls = told.0.get(&pr.to_string()).into_iter().flatten();
            for seat in seats.iter().filter(|seat| seat.is_leads()) {
                let stands = |call: &&Call| call.group == seat.group && !seat.ended(call) && call.read_on(now);
                if let Some(call) = calls.clone().find(stands) {
                    leads.add(&call.to);
                }
            }
        }
        leads
    }

    fn at(&self, lead: &str) -> usize {
        self.0.get(lead).copied().unwrap_or_default()
    }

    fn add(&mut self, lead: &str) {
        *self.0.entry(lead.to_owned()).or_default() += 1;
    }

    /// Whether a call of `from`'s is better with `to`: one that has none, or that has fewer with it too.
    fn evens(&self, from: &str, to: &str) -> bool {
        let to = self.at(to);
        to == 0 || to + 1 < self.at(from)
    }

    /// Counts a call of `from`'s as `to`'s.
    fn shift(&mut self, from: &str, to: &str) {
        if let Some(calls) = self.0.get_mut(from) {
            *calls = calls.saturating_sub(1);
        }
        self.add(to);
    }
}

/// Whom a seat is called for.
struct Reader {
    to: String,
    /// Whether nobody can fill the seat, and `to` is who says what happens with it.
    nobody: bool,
}

/// What a call says.
struct Words<'a> {
    round: &'a Round<'a>,
    vacant: &'a Vacant,
    reader: &'a Reader,
}

impl fmt::Display for Words<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Round { open, sha, members, .. } = self.round;
        let Open {
            pr,
            task,
            title,
            author,
            ..
        } = open;
        let positions = Turn::positions(slice::from_ref(&self.vacant.group));
        let author = members.directory.label(author);
        if self.reader.nobody {
            return write!(
                f,
                "Nobody can review {pr} as {positions}: each of them wrote it, works on it, is off or takes no such \
                 review. Say who does. It is {author}'s, for {task}, \"{title}\"."
            );
        }
        let again = matches!(&self.vacant.last, Some((last, _)) if *last == self.reader.to);
        let (what, since) = match again {
            true => ("your review again, at a commit newer than your verdict", " --since"),
            false => ("your review", ""),
        };
        write!(
            f,
            "{pr} waits for {what}, as {positions}, at `{}`. It is {author}'s, for {task}, \"{title}\".\n`co pr diff \
             {pr}{since}` shows it, and `co verdict {task} {pr} --sha <head> --findings <file>` ends this ask. After a \
             push, read the newest commit: no other call comes before your verdict.",
            sha.short_sha()
        )
    }
}

impl Round<'_> {
    /// What `session` does now; none for one that is no standing member.
    fn state(&self, session: &str) -> Option<Presence> {
        let row = self.rows.iter().find(|row| row.session == session);
        row.map(|row| row.state)
    }

    fn off(&self, session: &str) -> bool {
        self.state(session) == Some(Presence::Off)
    }
    /// The sessions that can fill `vacant`, whether they are free or not: an ask any of them holds is its call.
    fn readers(&self, vacant: &Vacant) -> BTreeSet<String> {
        let sitters = self.members.roster.members().iter().filter(|member| {
            let position = CompanyRoles::position_of(&member.role);
            member.session != self.open.author
                && !self.helpers.contains(&member.session)
                && vacant.group.iter().any(|role| role == position)
        });
        let mut readers: BTreeSet<String> = sitters.map(|member| member.session.clone()).collect();
        if vacant.is_leads() {
            match &self.open.lead {
                Some(lead) => {
                    readers.insert(lead.clone());
                }
                None => readers.extend(self.members.directory.resolve(MANAGER).unwrap_or_default()),
            }
        }
        readers
    }
}

impl<G: GitHub + Send + Sync + 'static, A: Attendance> Calls<G, A> {
    /// Reads from GitHub each of `open` that is new, that an event named, or whose last read is old.
    fn look(&mut self, open: &[Open], now: Timestamp) -> Result<(), GitHubError> {
        let named = self.news.take();
        let looked = &mut self.looked.live;
        looked.retain(|pr, _| open.iter().any(|open| open.pr == *pr));
        looked.retain(|pr, live| !named.requests.contains(pr) && now.duration_since(live.read).unsigned_abs() < EVERY);
        let due: Vec<PullRequestRef> = open
            .iter()
            .map(|open| &open.pr)
            .filter(|pr| !looked.contains_key(*pr))
            .cloned()
            .collect();
        if due.is_empty() {
            return Ok(());
        }
        let mut unread = false;
        for (pr, head) in self.github.heads(&due)? {
            let ready = head.state == PrState::Open && !head.draft;
            let files = match ready.then(|| self.github.whole_files(&pr)).transpose() {
                // A list cut short names no file for sure: the reviews every request needs stand then.
                Ok(files) => files.flatten().unwrap_or_default(),
                Err(error) => {
                    // The others are called all the same; the next pass reads this one again.
                    tracing::warn!(%error, %pr, "co_watch::calls: its files did not read");
                    unread = true;
                    continue;
                }
            };
            let live = Live {
                sha: head.sha,
                ready,
                files: files.iter().flat_map(FileDiff::paths).map(str::to_owned).collect(),
                read: now,
            };
            looked.insert(pr, live);
        }
        if unread {
            self.wake(now + AGAIN);
        }
        Ok(())
    }

    /// Has the next pass come at `then` at the latest: no event tells of it.
    fn wake(&mut self, then: Timestamp) {
        self.looked.next = Some(self.looked.next.map_or(then, |next| next.min(then)));
    }

    /// The open seats of `task`'s request `open` at `live`'s commit: each group its route names there that no verdict
    /// fills, but for one whose changes its author has to answer.
    fn vacant(&self, open: &Open, task: &Task, live: &Live, carry: &mut Carry<'_>) -> Result<Vec<Vacant>, CarryError> {
        let pr = &open.pr;
        let tags: Vec<Group> = task.tagged_groups(pr).into_iter().cloned().collect();
        let mut groups = self.config.required(&pr.repo, &live.files, GateName::Merge, &tags);
        if open.own {
            let tags: Vec<&Group> = tags.iter().collect();
            let every = self.config.whatever_it_changes(&pr.repo, &live.files, &tags);
            groups.retain(|group| !every.contains(&group));
        }
        // A request's merge takes no manager's verdict.
        groups.retain(|group| *group != [MANAGER]);
        let reviews = task.turns(carry).reviews(pr, Some(&live.sha))?;
        let cast = Cast(reviews.into_values().collect());
        let answered = |group: &Group| {
            cast.0
                .iter()
                .any(|v| v.decision == Decision::Changes && v.role.is_in(group))
        };
        let thread = task.thread(&pr.into());
        let last = |group: &Group| {
            let mut given = thread.iter().rev().filter(|entry| {
                entry.counted().is_some_and(|verdict| verdict.role.is_in(group))
                    && task.member_id(&entry.event.session) != open.author
            });
            given
                .next()
                .map(|entry| (task.member_id(&entry.event.session).to_owned(), entry.event.at))
        };
        let unmet = cast.unmet(&groups, &[]).into_iter().filter(|group| !answered(group));
        Ok(unmet
            .map(|group| Vacant {
                last: last(&group),
                group,
            })
            .collect())
    }

    /// Writes whom the files that the approves of `task`'s request `open` name call at `live`'s commit; nothing where
    /// nobody judged it before. A failure is told to the log alone: the calls go out all the same.
    fn written(&self, open: &Open, task: &Task, live: &Live, carry: &mut Carry<'_>) {
        let pr = &open.pr;
        let base = carry.tip(pr);
        let looks = task.turns(&mut Measured(carry)).looks(pr, &live.sha, None);
        let push = match (base, looks) {
            (_, Ok(looks)) if looks.is_empty() => return,
            (Ok(base), Ok(looks)) => Push {
                at: live.read.into(),
                pr: pr.clone(),
                task: open.task.clone(),
                head: live.sha.clone(),
                base,
                enforced: self.config.routing.second_look.enforce_reviews,
                readers: looks
                    .iter()
                    .map(|look| PushReader::of(look, task.reviewer(look.member, look.verdict)))
                    .collect(),
            },
            (Err(error), _) => {
                tracing::warn!(%error, %pr, "co_watch::calls: whom the named files call was not read");
                return;
            }
            (_, Err(error)) => {
                tracing::warn!(%error, %pr, "co_watch::calls: whom the named files call was not read");
                return;
            }
        };
        if let Err(error) = self.pushes.add(&push) {
            tracing::warn!(%error, %pr, "co_watch::calls: whom the named files call was not written");
        }
    }

    /// The open seats of each of `open`, which GitHub told as ready, and the requests of which that is not known.
    fn vacancies(&mut self, open: &[Open]) -> (HashMap<PullRequestRef, Vec<Vacant>>, BTreeSet<String>) {
        let reads = Arc::clone(&self.carry);
        let mut carry = reads.carry();
        let (mut vacant, mut kept, mut unknown) = (HashMap::new(), HashMap::new(), BTreeSet::new());
        for one in open {
            let Some(live) = self.looked.live.get(&one.pr) else {
                // GitHub does not show it: whoever was called stays so.
                unknown.insert(one.pr.to_string());
                continue;
            };
            if !live.ready {
                continue;
            }
            let before = self.looked.vacant.get(&one.pr);
            let same = before.filter(|(events, sha, _)| *events == one.events && *sha == live.sha);
            let pushed = before.is_none_or(|(_, sha, _)| *sha != live.sha);
            let mut judged = |task: &Task| {
                if pushed {
                    self.written(one, task, live, &mut carry);
                }
                self.vacant(one, task, live, &mut carry)
            };
            let seats = match (same, &one.changed) {
                (Some((.., seats)), _) => Ok(seats.clone()),
                (None, Some(task)) => judged(task),
                (None, None) => {
                    // Its commit moved and its task did not.
                    let read = self
                        .staff
                        .read(|index, _| index.task_of(&(&one.pr).into()).ok().flatten().cloned());
                    match read {
                        Ok(Some(task)) => judged(&task),
                        Ok(None) | Err(_) => {
                            unknown.insert(one.pr.to_string());
                            continue;
                        }
                    }
                }
            };
            match seats {
                Ok(seats) => {
                    kept.insert(one.pr.clone(), (one.events, live.sha.clone(), seats.clone()));
                    vacant.insert(one.pr.clone(), seats);
                }
                Err(error) => {
                    tracing::warn!(%error, pr = %one.pr, "co_watch::calls: its open seats are not known");
                    unknown.insert(one.pr.to_string());
                }
            }
        }
        self.looked.vacant = kept;
        (vacant, unknown)
    }

    /// The sessions of the members that the rows of `open` name beside its author.
    fn helpers(&self, open: &Open, roster: &Roster) -> BTreeSet<String> {
        if open.rows.is_empty() {
            return BTreeSet::new();
        }
        let plan = match self.store.text(&open.task, TaskFile::Plan) {
            Ok(plan) => Plan::from(plan.as_str()),
            Err(error) => {
                tracing::warn!(task = %open.task, %error, "co_watch::calls: a plan did not read");
                return BTreeSet::new();
            }
        };
        let rows = open.rows.iter().filter_map(|id| plan.unfinished_row(id));
        let mut helpers = BTreeSet::new();
        for row in rows {
            let names: Vec<&str> = match OwnerCell::try_from(row.owner.as_str()) {
                Ok(OwnerCell::Only(names)) => names,
                Ok(OwnerCell::Took { by, was }) => match OwnerCell::try_from(was) {
                    Ok(OwnerCell::Only(names)) => names.into_iter().chain([by]).collect(),
                    _ => vec![by],
                },
                _ => Vec::new(),
            };
            let sessions = names.into_iter().filter_map(|name| roster.member(name));
            helpers.extend(sessions.map(|member| member.session.clone()));
        }
        helpers
    }

    /// The team leads at work or at rest that may judge the request of `round`, whichever task it is of.
    fn leads(&self, round: &Round<'_>) -> Vec<String> {
        let seating = round.members.roster.seating(&self.sends.limits);
        seating
            .takers(&round.open.pr, &vec![TEAM_LEAD.to_owned()])
            .filter(|session| *session != round.open.author && !round.helpers.contains(*session))
            .filter(|session| round.state(session).is_some_and(|state| state != Presence::Off))
            .map(str::to_owned)
            .collect()
    }

    /// Which lead a lead's seat is called for: who reads it or judged it before; else the one with the fewest calls,
    /// the task's own among equals. With none that can, the task's own, or the manager.
    fn lead(&self, round: &Round<'_>, choice: &Choice<'_>) -> String {
        let able = self.leads(round);
        let judged = choice.vacant.last.as_ref().map(|(before, _)| before.as_str());
        let before = [choice.reads, judged]
            .into_iter()
            .flatten()
            .find(|before| able.iter().any(|lead| lead == before));
        if let Some(before) = before {
            return before.to_owned();
        }
        let own = round.open.lead.as_deref();
        able.into_iter()
            .min_by_key(|lead| (choice.leads.at(lead), own != Some(lead)))
            .unwrap_or_else(|| own.unwrap_or(MANAGER).to_owned())
    }

    /// The lead that `call` for `vacant` moves to, where its own has not begun in [`TURN`]: see [`LeadCalls::evens`].
    fn next_lead(
        &mut self,
        call: &Call,
        (round, vacant): (&Round<'_>, &Vacant),
        leads: &LeadCalls,
        now: Timestamp,
    ) -> Option<String> {
        if !vacant.is_leads() || call.nobody || call.closed.is_some() || call.from.is_some() {
            return None;
        }
        let due = Timestamp::from(call.at) + TURN;
        if now < due {
            self.wake(due);
            return None;
        }
        let others = self.leads(round).into_iter().filter(|lead| *lead != call.to);
        others
            .min_by_key(|lead| leads.at(lead))
            .filter(|lead| leads.evens(&call.to, lead))
    }

    /// Whom `vacant` is called for: a lead for a lead's seat ([`Calls::lead`]); who judged the request in that seat before; else the
    /// least loaded member at rest, and with nobody at rest the least loaded one. `busy` hold another seat of the
    /// request, and `given` were called in this pass.
    fn reader(&self, round: &Round<'_>, choice: &Choice<'_>) -> Reader {
        let Choice {
            vacant,
            reads,
            busy,
            given,
            ..
        } = choice;
        let reader = |to: &str, nobody: bool| Reader {
            to: to.to_owned(),
            nobody,
        };
        if vacant.is_leads() {
            return reader(&self.lead(round, choice), false);
        }
        let lead = round.open.lead.as_deref().unwrap_or(MANAGER);
        let seating = round.members.roster.seating(&self.sends.limits);
        let able: Vec<&str> = seating
            .takers(&round.open.pr, &vacant.group)
            .filter(|session| *session != round.open.author && !round.helpers.contains(*session))
            .filter(|session| !busy.contains(*session))
            .filter(|session| round.state(session).is_some_and(|state| state != Presence::Off))
            .collect();
        let judged = vacant.last.as_ref().map(|(before, _)| before.as_str());
        if let Some(before) = [*reads, judged]
            .into_iter()
            .flatten()
            .find(|before| able.contains(before))
        {
            return reader(before, false);
        }
        let now = self.sends.clock.now().into();
        let rests = |session: &&str| {
            let free = self.sends.room.read(|mailroom| mailroom.inbox(session).load(now) == 0);
            free && !given.contains(*session)
                && round
                    .state(session)
                    .is_some_and(|state| !matches!(state, Presence::Working | Presence::Stuck))
        };
        let resting: Vec<&str> = able.iter().copied().filter(rests).collect();
        let others = || {
            able.iter()
                .copied()
                .filter(|session| !given.contains(*session))
                .collect()
        };
        let pools = [resting, others(), able.clone()];
        let pool = pools
            .into_iter()
            .find(|pool: &Vec<&str>| !pool.is_empty())
            .unwrap_or_default();
        let one = self.sends.room.read(|mailroom| mailroom.dispatch(&pool, &[], now));
        one.map_or_else(|| reader(lead, true), |one| reader(one, false))
    }

    /// The open ask that calls for `vacant` already: it says what the last call did, or what one would say now. No
    /// other counts, though it names the request: a question about it asks for no review.
    fn asked(&self, round: &Round<'_>, vacant: &Vacant, last: Option<&Call>) -> Option<Call> {
        let last = last.filter(|call| !call.nobody);
        let from = last.and_then(|call| call.from.as_ref());
        let last = last.map(|call| call.text.as_str());
        let mut readers = round.readers(vacant).into_iter().filter(|member| !round.off(member));
        readers.find_map(|to| {
            let reader = Reader { to, nobody: false };
            let words = Words {
                round,
                vacant,
                reader: &reader,
            }
            .to_string();
            let (at, text) = self.sends.room.read(|mailroom| {
                let inbox = mailroom.inbox(&reader.to);
                let sent = inbox.told(&[last.unwrap_or(&words), &words])?;
                Some((sent.at, sent.text.clone()))
            })?;
            Some(Call {
                group: vacant.group.clone(),
                to: reader.to,
                at,
                text,
                sha: round.sha.clone(),
                nobody: false,
                closed: None,
                from: from.cloned(),
            })
        })
    }

    /// `call` where it still keeps `vacant` from a new one, though no ask of it is open: for [`EVERY`] or until a
    /// push, while its reader can fill the seat, so that who said "taken" reads on unasked.
    fn kept(&mut self, call: &Call, round: &Round<'_>, vacant: &Vacant, now: Timestamp) -> Option<Call> {
        let sits = call.to == MANAGER || round.readers(vacant).contains(&call.to);
        if !sits || round.off(&call.to) || call.sha != *round.sha {
            return None;
        }
        let closed = call.closed.unwrap_or_else(|| now.into());
        let until = Call::until(closed);
        (now < until).then(|| {
            self.wake(until);
            Call {
                closed: Some(closed),
                ..call.clone()
            }
        })
    }
}

impl<G: GitHub + Send + Sync + 'static, A: Attendance> Duty for Calls<G, A> {
    const NAME: &'static str = "calls";
    type Told = CallsTold;
    type Error = CallsError;

    fn every(&self, now: Timestamp) -> Duration {
        self.looked.next.map_or(EVERY, |next| {
            Duration::try_from(next.duration_since(now)).map_or(PAUSE, |left| left.clamp(PAUSE, EVERY))
        })
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(Moved::of(self.news.clone()))))
    }

    fn pass(&mut self, told: &mut CallsTold, now: Timestamp) -> Result<Vec<Tell>, CallsError> {
        // The log may still open, and the staff answers meanwhile: neither is read inside the other.
        let ids = self.staff.read(|index, _| index.ids())?;
        let questions = self.sends.room.read(|mailroom| mailroom.questions().of(&ids));
        let members = self.staff.members()?;
        let mut open = self
            .staff
            .read(|index, roster| Open::all((index, roster), &self.config, &questions, &self.looked))?;
        open.retain(|open| {
            let holds = self.sends.room.held(&members.directory, slice::from_ref(&open.pr));
            holds.is_empty()
        });
        self.looked.next = None;
        self.look(&open, now)?;
        let (vacant, unknown) = self.vacancies(&open);

        let stop = members.roster.hold.clone().map_or(Standing::Going, Standing::Held);
        let mut rows = None;
        let (mut calls, mut shown, mut tells) = (BTreeMap::new(), BTreeMap::new(), Vec::new());
        let mut given = BTreeSet::new();
        let mut leads = LeadCalls::of(told, &vacant, now);
        // What the asks say that stay out.
        let mut stand = BTreeSet::new();
        for one in &open {
            let url = one.pr.to_string();
            let before = told.0.get(&url).cloned().unwrap_or_default();
            // A stop of the work sends no call and takes none back: its end lets them go.
            let stopped = stop.holds_request(&one.task, &one.rows);
            if stopped || unknown.contains(&url) {
                stand.extend(before.iter().map(|call| call.text.clone()));
                calls.insert(url, before);
                shown.extend(self.board.seats(&one.pr).map(|seats| (one.pr.clone(), seats)));
                continue;
            }
            let Some(seats) = vacant.get(&one.pr).filter(|seats| !seats.is_empty()) else {
                continue;
            };
            let Some(sha) = self.looked.live.get(&one.pr).map(|live| live.sha.clone()) else {
                continue;
            };
            let rows = match &mut rows {
                Some(rows) => rows,
                none => none.insert(self.attendance.rows()?),
            };
            let round = Round {
                open: one,
                sha: &sha,
                members: &members,
                rows,
                helpers: self.helpers(one, &members.roster),
            };
            let mut out: Vec<Call> = Vec::new();
            let mut seen = Vec::new();
            for seat in seats {
                let mut last = before.iter().filter(|call| call.group == seat.group);
                let last = last.find(|call| !seat.ended(call));
                let choice = Choice {
                    vacant: seat,
                    reads: last.filter(|call| call.read_on(now)).map(|call| call.to.as_str()),
                    busy: out.iter().map(|call| call.to.clone()).collect(),
                    given: &given,
                    leads: &leads,
                };
                let mut reader = self.reader(&round, &choice);
                // An ask that moved to another member keeps its words, and its call goes with it.
                let call = self.asked(&round, seat, last).or_else(|| match last? {
                    // The word that nobody can fill the seat stays until somebody can.
                    last if last.nobody => reader.nobody.then(|| last.clone()),
                    last => self.kept(last, &round, seat, now),
                });
                let next = call
                    .as_ref()
                    .and_then(|call| self.next_lead(call, (&round, seat), &leads, now));
                let (call, from) = match (call, next) {
                    (Some(call), Some(next)) => {
                        leads.shift(&call.to, &next);
                        reader.to = next;
                        (None, Some(call.to))
                    }
                    (call, _) => (call, None),
                };
                let call = match call {
                    Some(call) => {
                        stand.insert(call.text.clone());
                        call
                    }
                    None => {
                        let text = Words {
                            round: &round,
                            vacant: seat,
                            reader: &reader,
                        }
                        .to_string();
                        tells.push(Tell::owed(&reader.to, &text, Wake::Now));
                        given.insert(reader.to.clone());
                        if seat.is_leads() && from.is_none() {
                            leads.add(&reader.to);
                        }
                        Call {
                            group: seat.group.clone(),
                            to: reader.to,
                            at: now.into(),
                            text,
                            sha: sha.clone(),
                            nobody: reader.nobody,
                            closed: None,
                            from,
                        }
                    }
                };
                seen.push(OpenSeat {
                    group: seat.group.clone(),
                    readers: round.readers(seat),
                    name: members.directory.label(&call.to).to_owned(),
                    since: call.at,
                    text: call.text.clone(),
                });
                out.push(call);
            }
            shown.insert(
                one.pr.clone(),
                Followed {
                    author: one.author.clone(),
                    seats: seen,
                },
            );
            calls.insert(url, out);
        }
        for call in told.0.values().flatten().filter(|call| !stand.contains(&call.text)) {
            self.sends.take_back(&call.text)?;
        }
        told.0 = calls;
        self.board.show(shown);
        Ok(tells)
    }
}

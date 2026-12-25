//! The reviewers' calls: once a linked request is no draft, each seat its route names gets one open ask with the link,
//! for one member of it. A push before the verdict leaves the ask where it is; one after it calls the same member again
//! once the checks pass there. The ask ends with the verdict, and the watcher takes it back once the request merges,
//! closes, turns draft or is held.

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
use co_github::{Carry, CarryError, FileDiff, GitHub, GitHubError, Known, RequiredChecks};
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

pub use board::{CallBoard, CallNews, CalledSends, CallsRoute, Followed, OpenSeat, SeatCall};

use self::board::Moved;
use crate::duty::{Duty, News, Tell};
use crate::unbegun::Attendance;

/// How often the requests are read with no change of a task and no event, at least.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// The shortest sleep: a moment that is past stays so while the passes fail, and they never run without a rest.
const PAUSE: Duration = Duration::from_secs(60);

/// How long after a read that GitHub refused, or answered with an old commit, it is asked again.
const AGAIN: Duration = Duration::from_secs(5 * 60);

/// The duty: one pass at each change of a task and each event of a request.
pub struct Calls<G, A> {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The store, whose plans name who works on a request beside its author.
    pub store: Arc<ReadStore>,
    /// Takes an ask back, over the log that holds the members' asks and holds.
    pub sends: WatcherSends,
    /// GitHub, which tells each request's newest commit, its files and its checks.
    pub github: Arc<G>,
    /// The commits' parents, by which a merge of the base carries a verdict.
    pub known: Known,
    /// Which reviews a request needs.
    pub config: Config,
    /// Who is at work, at rest or off.
    pub attendance: A,
    /// What GitHub told of.
    pub news: CallNews,
    /// Where the open seats are shown.
    pub board: CallBoard,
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
    /// When a head's wait for its first check ends.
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
    /// Whether nothing keeps a second read of its head: the checks passed or none runs. None while that is not read.
    passed: Option<bool>,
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
        looked.retain(|pr, live| {
            !named.requests.contains(pr)
                && !named.commits.contains(&(pr.repo.clone(), live.sha.clone()))
                && now.duration_since(live.read).unsigned_abs() < EVERY
        });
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
                passed: None,
                read: now,
            };
            looked.insert(pr, live);
        }
        if unread {
            self.again(now);
        }
        Ok(())
    }

    /// Has the next pass come [`AGAIN`] after `now` at the latest: no event tells that GitHub answers again.
    fn again(&mut self, now: Timestamp) {
        let then = now + AGAIN;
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

    /// The open seats of each of `open`, which GitHub told as ready, and the requests of which that is not known.
    fn vacancies(&mut self, open: &[Open]) -> (HashMap<PullRequestRef, Vec<Vacant>>, BTreeSet<String>) {
        let mut carry = Carry::new(&*self.github, self.known.clone(), Carry::monotonic());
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
            let seats = match (same, &one.changed) {
                (Some((.., seats)), _) => Ok(seats.clone()),
                (None, Some(task)) => self.vacant(one, task, live, &mut carry),
                (None, None) => {
                    // Its commit moved and its task did not.
                    let read = self
                        .staff
                        .read(|index, _| index.task_of(&(&one.pr).into()).ok().flatten().cloned());
                    match read {
                        Ok(Some(task)) => self.vacant(one, &task, live, &mut carry),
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

    /// Whether nothing at `pr`'s newest commit keeps a second read: its checks passed, or it runs none.
    fn passed(&mut self, pr: &PullRequestRef, now: Timestamp) -> bool {
        let known = self.looked.live.get(pr).and_then(|live| live.passed);
        if let Some(passed) = known {
            return passed;
        }
        let read = match self.github.checks(slice::from_ref(pr)) {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!(%error, %pr, "co_watch::calls: its checks did not read");
                self.again(now);
                return false;
            }
        };
        let Some((ci, live)) = read.get(pr).zip(self.looked.live.get_mut(pr)) else {
            return false;
        };
        if ci.head != live.sha {
            // One of the two answers is old.
            self.again(now);
            return false;
        }
        if let Some(settles) = ci.settles().map(Timestamp::from).filter(|settles| *settles > now) {
            // No event tells that a head stays without checks: the next pass reads it again.
            self.looked.next = Some(self.looked.next.map_or(settles, |next| next.min(settles)));
            return false;
        }
        let passed = match ci.required_checks() {
            RequiredChecks::Passed => true,
            RequiredChecks::Absent(_) => ci.running.is_empty(),
            RequiredChecks::Failed(_) | RequiredChecks::Untested(_) | RequiredChecks::Running(_) => false,
        };
        live.passed = Some(passed);
        passed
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

    /// Whom `vacant` is called for: the lead for its own seat; who judged the request in that seat before; else the
    /// least loaded member at rest, and with nobody at rest the least loaded one. `busy` hold another seat of the
    /// request, and `given` were called in this pass.
    fn reader(&self, round: &Round<'_>, vacant: &Vacant, busy: &BTreeSet<String>, given: &BTreeSet<String>) -> Reader {
        let reader = |to: &str, nobody: bool| Reader {
            to: to.to_owned(),
            nobody,
        };
        let lead = round.open.lead.as_deref().unwrap_or(MANAGER);
        if vacant.is_leads() {
            return reader(lead, false);
        }
        let seating = round.members.roster.seating(&self.sends.limits);
        let able: Vec<&str> = seating
            .takers(&round.open.pr, &vacant.group)
            .filter(|session| *session != round.open.author && !round.helpers.contains(*session))
            .filter(|session| !busy.contains(*session))
            .filter(|session| round.state(session).is_some_and(|state| state != Presence::Off))
            .collect();
        if let Some((before, _)) = vacant
            .last
            .as_ref()
            .filter(|(before, _)| able.contains(&before.as_str()))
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

    /// The ask that stands for `vacant` already: the one that `calls` name for it, else one they name for no other
    /// seat. A lead can hold the word about a seat that nobody can fill beside the call for their own.
    fn asked(&self, round: &Round<'_>, vacant: &Vacant, calls: &[&Call]) -> Option<Call> {
        let named = |text: &str, own: bool| {
            let mut seats = calls.iter().filter(|call| (call.group == vacant.group) == own);
            seats.any(|call| call.text == text)
        };
        self.sends.room.read(|mailroom| {
            let mut readers = round.readers(vacant).into_iter().filter(|member| !round.off(member));
            readers.find_map(|member| {
                let inbox = mailroom.inbox(&member);
                let asks = || inbox.reviews_asked(&round.open.pr, &round.open.author);
                let sent = asks()
                    .find(|sent| named(&sent.text, true))
                    .or_else(|| asks().find(|sent| !named(&sent.text, false)))?;
                Some(Call {
                    group: vacant.group.clone(),
                    to: member,
                    at: sent.at,
                    text: sent.text.clone(),
                })
            })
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
                let stands = before
                    .iter()
                    .find(|call| call.group == seat.group && !seat.ended(call) && !round.off(&call.to));
                // An ask that moved to another member keeps its words, and its call goes with it.
                let calls: Vec<&Call> = before.iter().chain(&out).collect();
                let call = self.asked(&round, seat, &calls).or_else(|| stands.cloned());
                let call = match call {
                    Some(call) => {
                        stand.insert(call.text.clone());
                        Some(call)
                    }
                    None if seat.last.is_some() && !self.passed(&one.pr, now) => None,
                    None => {
                        let busy = out.iter().map(|call| call.to.clone()).collect();
                        let reader = self.reader(&round, seat, &busy, &given);
                        let text = Words {
                            round: &round,
                            vacant: seat,
                            reader: &reader,
                        }
                        .to_string();
                        tells.push(Tell::owed(&reader.to, &text, Wake::Now));
                        given.insert(reader.to.clone());
                        Some(Call {
                            group: seat.group.clone(),
                            to: reader.to,
                            at: now.into(),
                            text,
                        })
                    }
                };
                seen.push(OpenSeat {
                    group: seat.group.clone(),
                    readers: round.readers(seat),
                    call: call.as_ref().map_or(SeatCall::Waits, |call| SeatCall::Called {
                        name: members.directory.label(&call.to).to_owned(),
                        since: call.at,
                    }),
                });
                out.extend(call);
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

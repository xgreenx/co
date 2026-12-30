//! The open pull requests that no longer merge into their base. GitHub sends no event of a new conflict, so git alone
//! tries each merge at a push to a base and at each event of a request. The request's author hears once of a new
//! conflict: the files, and what brought it. One that is gone is told to nobody, and one of a request that an open
//! block of its task links only once the block has ended, or while the owner's list has a button that merges it: the
//! press may be what ends the block, and it needs the conflict mended. Where a repository's settings say so, the author
//! hears before that of each ready request that theirs will conflict with.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io,
    mem,
    ops::Not,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    MANAGER,
    PrState,
    PullRequestRef,
    Refuses,
    Repo,
    Sha,
    Whole as _,
    WrittenOut,
    company::OWNER,
};
use co_github::{
    Act,
    Answers,
    GitHub,
    GitHubError,
    Head,
    MainRow,
    Merging,
    Mirror,
    Mirrors,
    Refs,
    Unread,
};
use co_messages::{
    members::Staff as _,
    messages::{
        record::Wake,
        room::{
            Mending,
            Room,
        },
    },
};
use co_store::{
    called::called,
    index::Index,
    raised::TaskQuestions,
    roster::Absent,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    broughtby::BroughtBy as _,
    duty::{
        Duty,
        News,
        PassError,
        Tell,
        To,
        news::{
            Bell,
            BellNews,
        },
    },
    event::GitHubEvent,
    hook::Kind,
    onduty::OnDuty,
    prs::Hears,
};

mod ahead;
pub mod given;

pub use ahead::Met;
use ahead::{
    Ahead,
    Meetings,
};

/// How long after a look at every request the next one is due, for an event that was lost.
pub(crate) const WHOLE: SignedDuration = SignedDuration::from_hours(6);
/// How long after a repository did not read it is tried again; twice as long each time that ran out and the same ones
/// still do not.
const AGAIN: Duration = Duration::from_secs(300);
/// How long until the blocks are read again while one keeps a conflict back.
const BLOCKED: Duration = Duration::from_secs(60 * 60);
/// The most files a message names.
const NAMED: usize = 10;
/// The most commits of a base tried for the one that brought a conflict.
const TRIED: usize = 200;

/// What the duty has to look at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Due {
    /// The bases that moved.
    bases: BTreeSet<(Repo, String)>,
    /// The requests something happened to.
    requests: BTreeSet<PullRequestRef>,
}

impl Due {
    fn is_empty(&self) -> bool {
        self.bases.is_empty() && self.requests.is_empty()
    }

    fn add(&mut self, other: Due) {
        self.bases.extend(other.bases);
        self.requests.extend(other.requests);
    }
}

/// What the listener and the duty share.
#[derive(Default)]
struct Shared {
    /// The bases of the requests followed, as the last look left them.
    watched: BTreeSet<(Repo, String)>,
    due: Due,
}

/// What tells the duty of a push to a base it watches and of an event of a pull request.
pub struct ConflictNews {
    shared: Arc<Mutex<Shared>>,
    bell: Bell,
}

/// What [`ConflictNews`] heard and the duty has not looked at yet.
#[derive(Clone)]
pub struct ConflictsHeard {
    shared: Arc<Mutex<Shared>>,
    rung: BellNews,
}

impl ConflictNews {
    /// What hears, and what the duty takes from it.
    pub fn of() -> (ConflictNews, ConflictsHeard) {
        let shared = Arc::new(Mutex::default());
        let (bell, rung) = Bell::hung();
        let news = ConflictNews {
            shared: Arc::clone(&shared),
            bell,
        };
        let heard = ConflictsHeard { shared, rung };
        (news, heard)
    }
}

impl Hears for ConflictNews {
    fn hear(&self, event: &GitHubEvent) {
        let mut shared = self.shared.lock().whole();
        match (event.kind, event.request(), &event.branch) {
            (Kind::Push, _, Some(branch)) => {
                let base = (event.repo.clone(), branch.clone());
                if !shared.watched.contains(&base) {
                    return;
                }
                shared.due.bases.insert(base);
            }
            (Kind::PullRequest, Some(request), _) => {
                shared.due.requests.insert(request);
            }
            _ => return,
        }
        drop(shared);
        self.bell.ring();
    }
}

/// What the duty keeps of each request it follows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConflictsTold(pub BTreeMap<PullRequestRef, Request>);

/// An open request as it was looked at last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The branch it merges into.
    pub base: String,
    /// Its own branch; none until GitHub is asked anew of a request that an older version kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Its head, as GitHub names it.
    pub head: Sha,
    /// Whether it is a draft.
    pub draft: bool,
    /// The last commit of the base it was seen to merge into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clean: Option<Sha>,
    /// The merge that `clean` and `conflict` tell of; none before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried: Option<Tried>,
    /// The conflict it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict: Option<Conflict>,
    /// What merging it with each ready request that goes before it gave.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meets: BTreeMap<PullRequestRef, Met>,
}

/// Two commits whose merge was tried. The same two always give the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tried {
    /// The commit of the base.
    pub base: Sha,
    /// The head.
    pub head: Sha,
}

/// A conflict of a request with its base.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    /// The first files both sides changed otherwise.
    pub files: Vec<String>,
    /// How many more there are.
    pub more: usize,
    /// What brought it; none where git does not say.
    pub cause: Option<Cause>,
    /// When it was seen first.
    pub since: Timestamp,
    /// Whether its author has only the notice a draft's author gets.
    pub noticed: bool,
    /// Whether its author is to hear of it once the block that keeps it back has ended, told before the block or not.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub untold: bool,
}

/// What brought a conflict.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cause {
    /// The request's own push.
    Push,
    /// This commit on the base.
    Landed {
        /// The commit.
        commit: Sha,
        /// The pull request it came with; none where it was pushed without one, or GitHub did not say.
        pr: Option<PullRequestRef>,
        /// Whether it is a squash of what the request's branch holds already.
        #[serde(default, skip_serializing_if = "Not::not")]
        held: bool,
    },
}

impl ConflictsTold {
    /// The conflict of the request `pr`.
    pub fn of(&self, pr: &PullRequestRef) -> Option<&Conflict> {
        self.0.get(pr)?.conflict.as_ref()
    }

    /// Whether a block keeps any conflict back.
    fn untold(&self) -> bool {
        let mut conflicts = self
            .0
            .values()
            .filter_map(|request| request.conflict.as_ref());
        conflicts.any(|conflict| conflict.untold)
    }
}

impl Conflict {
    /// The first of `files`, one line each whatever a name holds, and how many more there are.
    fn files(files: &[String]) -> (Vec<String>, usize) {
        let shown = files.iter().take(NAMED);
        let line =
            |file: &String| WrittenOut(&file.replace(char::is_control, "?")).to_string();
        (shown.map(line).collect(), files.len().saturating_sub(NAMED))
    }
}

/// The message to a request's author of its new conflict.
struct Told<'r> {
    pr: &'r PullRequestRef,
    task: &'r str,
    base: &'r str,
    draft: bool,
    conflict: &'r Conflict,
    /// The item of the owner's list whose button merges it.
    item: Option<u32>,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told { pr, task, base, .. } = self;
        write!(f, "{task}: {pr} conflicts with `{base}`")?;
        match &self.conflict.cause {
            Some(Cause::Push) => write!(f, " since your last push")?,
            Some(Cause::Landed { pr: Some(by), .. }) => write!(f, " since {by} merged")?,
            Some(Cause::Landed {
                commit, pr: None, ..
            }) => {
                write!(f, " since https://github.com/{}/commit/{commit}", pr.repo)?;
            }
            None => {}
        }
        match &self.conflict.cause {
            Some(Cause::Landed {
                commit, held: true, ..
            }) => write!(
                f,
                ". Your branch holds what that brought, so these take `{base}` in without solving it again:\n`git fetch origin \
                 && git merge {commit}~1 && git merge -s ours {commit} && git merge origin/{base}`\nWhere one of the merges \
                 stops all the same, solve that one and go on with the next. Now in conflict:"
            )?,
            _ => write!(f, ". Take `{base}` in and solve:")?,
        }
        for file in &self.conflict.files {
            write!(f, "\n- {file}")?;
        }
        if self.conflict.more > 0 {
            write!(f, "\n- and {} more", self.conflict.more)?;
        }
        if self.draft {
            write!(f, "\nGitHub runs no `pull_request` check on it until then.")?;
        }
        if let Some(n) = self.item {
            write!(
                f,
                "\nItem {n} of {OWNER}'s list merges one head alone. Once the approvals stand at your new one, ask the \
                 {} to put it there anew.",
                called(MANAGER)
            )?;
        }
        Ok(())
    }
}

/// Why a merge was not tried.
#[derive(Debug, Error)]
pub enum Untried {
    /// Nobody follows the pull request's conflicts.
    #[error("the conflicts of {0} are not followed")]
    NotFollowed(PullRequestRef),
    /// The copy lacks the request's head or its base.
    #[error("the copy holds no head or no base of {0}")]
    NotHeld(PullRequestRef),
    /// The head fetched is another than GitHub names.
    #[error("GitHub names the head {named}, and the one fetched is {fetched}")]
    Moved {
        /// The one GitHub names.
        named: Sha,
        /// The one fetched.
        fetched: Sha,
    },
    /// GitHub or a copy of the repository did not answer.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

impl Refuses for Untried {}

/// Whom a request of an open task belongs to.
struct Owned {
    task: String,
    /// The member who linked it, else the task's lead.
    to: String,
    /// Who linked it, there or not.
    author: String,
    /// Whether an open block of the task links it.
    blocked: bool,
    /// Whether it went with its rows to whoever is free: the member who takes it hears of its conflict then.
    let_go: bool,
}

impl Owned {
    /// The open requests of `index`'s open tasks that a member linked, none that was opened outside the company.
    fn all(
        index: &Index,
        gone: &Absent,
        questions: &TaskQuestions,
    ) -> BTreeMap<PullRequestRef, Owned> {
        let mut owned = BTreeMap::new();
        for task in index.open() {
            let linked = task
                .unsettled_prs()
                .filter_map(|pr| Some((pr, task.self_reviewer(pr)?)));
            for (pr, author) in linked {
                let blocked = questions.blocks(task, pr);
                owned.entry(pr.clone()).or_insert_with(|| Owned {
                    task: task.id.clone(),
                    author: author.to_owned(),
                    blocked,
                    let_go: task.is_let_go(pr),
                    to: task.developer(pr, gone).unwrap_or(MANAGER).to_owned(),
                });
            }
        }
        owned
    }
}

/// The duty that follows the conflicts of the open requests.
pub struct Conflicts<G> {
    /// Where the requests' heads and bases are read.
    pub github: Arc<G>,
    staff: OnDuty,
    mirrors: Mirrors,
    heard: ConflictsHeard,
    /// What hears of each conflict there is, for the buttons.
    room: Arc<Room>,
    /// What the last pass left, and when a pass last looked at every request; none before the first. A record that
    /// is not the one it left means its messages did not go out.
    left: Option<(ConflictsTold, Timestamp)>,
    /// What the last pass could not look at; none where all read.
    again: Option<Again>,
    /// The requests GitHub says are not ours to follow, not asked about again before something happens to them.
    aside: BTreeSet<PullRequestRef>,
}

impl<G: GitHub> Conflicts<G> {
    /// The duty over the requests `staff`'s tasks link, tried in `mirrors`, with what `heard` holds; `room` hears of the
    /// conflicts.
    pub fn of(
        github: Arc<G>,
        staff: OnDuty,
        mirrors: Mirrors,
        heard: ConflictsHeard,
        room: Arc<Room>,
    ) -> Conflicts<G> {
        Conflicts {
            github,
            staff,
            mirrors,
            heard,
            room,
            left: None,
            again: None,
            aside: BTreeSet::new(),
        }
    }

    /// Reads what GitHub says of each of `asked` into `told`: one that is closed, or whose head another's push can move,
    /// leaves it. One that is not read stands as it was told before; it answers those.
    fn read(
        &mut self,
        asked: Vec<PullRequestRef>,
        told: &mut ConflictsTold,
    ) -> Result<Unread, GitHubError> {
        if asked.is_empty() {
            return Ok(Unread::default());
        }
        let (mut heads, unread) =
            Answers::past_limit(self.github.heads(&asked), &asked)?.apart();
        if !unread.is_empty() {
            tracing::warn!(%unread, "co_watch::conflicts: they are asked about again");
        }
        for pr in asked.into_iter().filter(|pr| unread.why(pr).is_none()) {
            let read = heads.remove(&pr).filter(Self::ours);
            let Some(read) = read else {
                told.0.remove(&pr);
                self.aside.insert(pr);
                continue;
            };
            self.aside.remove(&pr);
            let before = told.0.remove(&pr).filter(|before| before.base == read.base);
            let (clean, tried, conflict, meets) = before
                .map_or_else(Default::default, |before| {
                    (before.clean, before.tried, before.conflict, before.meets)
                });
            let request = Request {
                base: read.base,
                branch: Some(read.branch),
                head: read.sha,
                draft: read.draft,
                clean,
                tried,
                conflict,
                meets,
            };
            told.0.insert(pr, request);
        }
        Ok(unread)
    }

    /// The repositories whose authors hear of a conflict before it comes; none where the settings do not read.
    fn told_ahead(&self) -> BTreeSet<Repo> {
        MainRow::told_ahead(&self.staff.settings.now().build).unwrap_or_else(|error| {
            tracing::warn!(%error, "co daemon: nobody hears of a conflict before it comes");
            BTreeSet::new()
        })
    }

    /// The requests of `repo` that newly conflict with ready ones, but for the `untried`, those that a block holds and those
    /// that nobody has since they were let go; none where git does not try them.
    fn meetings(
        &self,
        repo: &Repo,
        untried: &BTreeSet<PullRequestRef>,
        owned: &BTreeMap<PullRequestRef, Owned>,
        told: &mut ConflictsTold,
    ) -> Meetings {
        let waiting = owned.iter().filter(|(_, one)| one.blocked || one.let_go);
        let aside = waiting.map(|(pr, _)| pr).chain(untried).cloned().collect();
        let met = told.meet(repo, &self.mirrors.of(repo), &aside);
        met.unwrap_or_else(|error| {
            tracing::warn!(%error, %repo, "co daemon: the requests of a repository were not tried with each other");
            Meetings::new()
        })
    }

    /// Whether a request is open, was opened by the company, and stands on a branch only the repository's people push
    /// to.
    fn ours(head: &Head) -> bool {
        head.state == PrState::Open && head.author.looked_after() && !head.fork
    }

    /// Tries the merge of each of `due`, requests of `repo`, all in one git and none whose two commits were tried
    /// already. `due` keeps those not tried. Answers those with a conflict to tell of now.
    fn look(
        &self,
        repo: &Repo,
        due: &mut BTreeSet<PullRequestRef>,
        told: &mut ConflictsTold,
        now: Timestamp,
    ) -> Result<Vec<PullRequestRef>, GitHubError> {
        let mirror = self.mirrors.of(repo);
        let held = told.0.iter().filter(|(pr, _)| pr.repo == *repo);
        let (requests, bases) = held
            .map(|(pr, held)| (pr.number, held.base.clone()))
            .unzip();
        let gone = mirror.fetch(&bases, &requests)?;
        // GitHub gives a request whose base is deleted another one, so it is asked anew where each of them stands.
        let held = told.0.iter().filter(|(pr, _)| pr.repo == *repo);
        let moved = held.filter(|(_, held)| gone.contains(&held.base));
        due.extend(moved.map(|(pr, _)| pr.clone()));
        let refs = mirror.refs()?;
        let untried = |pr: &PullRequestRef, error: Untried| {
            tracing::warn!(%error, %pr, "co daemon: a request's merge was not tried");
        };
        let mut tell = Vec::new();
        let mut open = Vec::new();
        due.retain(|pr| {
            let Some(request) = told.0.get_mut(pr) else {
                return false;
            };
            if gone.contains(&request.base) {
                return true;
            }
            match request.stands(&refs, pr) {
                Ok(merge) if request.tried.as_ref() == Some(&merge) => {
                    if request.readied() {
                        tell.push(pr.clone());
                    }
                }
                Ok(merge) => open.push((pr.clone(), merge)),
                Err(error) => {
                    untried(pr, error);
                    return true;
                }
            }
            false
        });
        let pairs: Vec<(&Sha, &Sha)> = open
            .iter()
            .map(|(_, merge)| (&merge.base, &merge.head))
            .collect();
        let merges = match mirror.merges(&pairs) {
            Ok(merges) => merges,
            // The drafts found ready above are told all the same.
            Err(error) => {
                tracing::warn!(%error, %repo, "co daemon: the merges of a repository's requests were not tried");
                due.extend(open.into_iter().map(|(pr, _)| pr));
                return Ok(tell);
            }
        };
        for ((pr, merge), merging) in open.into_iter().zip(merges) {
            let request = told.0.get_mut(&pr);
            match (request, merging) {
                (Some(request), Ok(merging)) => {
                    if request.look(&mirror, merge, merging, now) {
                        tell.push(pr);
                    }
                }
                (None, _) => {}
                (_, Err(error)) => {
                    untried(&pr, error.into());
                    due.insert(pr);
                }
            }
        }
        self.name(repo, &tell, told);
        Ok(tell)
    }

    /// Names the request behind each commit of `repo` that brought a conflict to `tell`. Without GitHub's answer the commit
    /// itself is told.
    fn name(&self, repo: &Repo, tell: &[PullRequestRef], told: &mut ConflictsTold) {
        let unnamed = |request: &Request| match &request.conflict.as_ref()?.cause {
            Some(Cause::Landed {
                commit, pr: None, ..
            }) => Some(commit.clone()),
            _ => None,
        };
        let commits: BTreeSet<Sha> = tell
            .iter()
            .filter_map(|pr| unnamed(told.0.get(pr)?))
            .collect();
        if commits.is_empty() {
            return;
        }
        let by = match self.github.brought_by(repo, commits.into_iter().collect()) {
            Ok(by) => by,
            Err(error) => {
                tracing::warn!(%error, %repo, "co daemon: the requests that brought conflicts are not known");
                return;
            }
        };
        for one in tell {
            let request = told.0.get_mut(one);
            let conflict = request.and_then(|request| request.conflict.as_mut());
            if let Some(Cause::Landed { commit, pr, .. }) =
                conflict.and_then(|conflict| conflict.cause.as_mut())
                && pr.is_none()
            {
                *pr = by.get(commit).cloned();
            }
        }
    }

    /// One pass over `due`, or over every request where `whole`; what did not read is put back into `due`.
    fn round(
        &mut self,
        due: &mut Due,
        whole: bool,
        told: &mut ConflictsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        // The log may still open, and the staff answers meanwhile: neither is read inside the other.
        let ids = self.staff.read(|index, _, _| index.ids())?;
        let questions = self.room.read(|mailroom| mailroom.questions().of(&ids));
        let owned = self.staff.read(|index, roster, limits| {
            Owned::all(index, &roster.gone(limits), &questions)
        })?;
        let directory = self.staff.staff.reach()?.directory;
        told.0.retain(|pr, _| owned.contains_key(pr));
        if whole {
            self.aside.clear();
        }
        self.aside.retain(|pr| owned.contains_key(pr));
        let asked = owned.keys().filter(|pr| {
            whole
                || due.requests.contains(*pr)
                || !told.0.contains_key(*pr) && !self.aside.contains(*pr)
        });
        let asked: Vec<PullRequestRef> = asked.cloned().collect();
        let unread = self.read(asked.clone(), told)?;
        self.heard.shared.lock().whole().watched = told
            .0
            .iter()
            .map(|(pr, one)| (pr.repo.clone(), one.base.clone()))
            .collect();
        let mut looked: BTreeMap<Repo, BTreeSet<PullRequestRef>> = BTreeMap::new();
        for (pr, request) in &told.0 {
            if asked.contains(pr)
                || due.bases.contains(&(pr.repo.clone(), request.base.clone()))
            {
                looked
                    .entry(pr.repo.clone())
                    .or_default()
                    .insert(pr.clone());
            }
        }
        *due = Due::default();
        let mut found = BTreeSet::new();
        let mut meetings = Meetings::new();
        let ahead = self.told_ahead();
        for (repo, mut requests) in looked {
            match self.look(&repo, &mut requests, told, now) {
                Ok(conflicts) => found.extend(conflicts),
                Err(error) => {
                    tracing::warn!(%error, %repo, "co daemon: the requests of a repository were not tried");
                }
            }
            if ahead.contains(&repo) {
                meetings.extend(self.meetings(&repo, &requests, &owned, told));
            }
            due.requests.extend(requests);
        }
        let button = |pr: &PullRequestRef| {
            self.room.read(|mailroom| {
                let mut items = mailroom.items_on(pr);
                let item =
                    items.find(|item| matches!(item.button, Some(Act::Merge { .. })))?;
                Some(item.n)
            })
        };
        let mut tells = Vec::new();
        for (pr, request) in told
            .0
            .iter_mut()
            .filter(|(pr, _)| !due.requests.contains(*pr))
        {
            let Some(conflict) = &mut request.conflict else {
                continue;
            };
            let news = conflict.untold || found.contains(pr);
            conflict.untold = owned.get(pr).is_some_and(|owned| {
                owned.let_go || owned.blocked && button(pr).is_none()
            });
            if news && !conflict.untold {
                tells.push(pr.clone());
            }
        }
        // The conflict of one that was not tried may be another head's.
        let tried = told.0.iter().filter(|(pr, _)| !due.requests.contains(*pr));
        let mended = tried.filter_map(|(pr, request)| {
            request.conflict.as_ref()?;
            let mending = Mending {
                head: request.head.clone(),
                by: directory.label(&owned.get(pr)?.to).to_owned(),
            };
            Some((pr.clone(), mending))
        });
        self.room.conflicts(mended.collect());
        // Only now: what git told of one that GitHub did not is kept and told above.
        due.requests.extend(unread.prs().cloned());
        let tell = |pr: PullRequestRef| {
            let (owned, request) = (owned.get(&pr)?, told.0.get(&pr)?);
            let text = Told {
                pr: &pr,
                task: &owned.task,
                base: &request.base,
                draft: request.draft,
                conflict: request.conflict.as_ref()?,
                item: button(&pr),
            }
            .to_string();
            let to = To::piece(owned.to.as_str(), [pr]);
            Some(match request.draft {
                true => Tell::notice(to, text, Wake::Ride),
                false => Tell::act(to, text, Wake::Now),
            })
        };
        let mut all: Vec<Tell> = tells.into_iter().filter_map(tell).collect();
        for (pr, ready) in &meetings {
            let (Some(own), Some(request)) = (owned.get(pr), told.0.get(pr)) else {
                continue;
            };
            let meets = ready.iter().filter_map(|ready| {
                let other = owned.get(ready)?;
                let met = request.meets.get(ready)?;
                (other.author != own.author)
                    .then(|| (ready, directory.label(&other.author), met))
            });
            let meets: Vec<_> = meets.collect();
            if meets.is_empty() {
                continue;
            }
            let approvals = &self.staff.settings.now().config.approvals;
            let is_on_top = request.draft && approvals.merge.stacks(&pr.repo);
            let first = meets.first().filter(|(.., met)| is_on_top && met.stands);
            let text = Ahead {
                pr,
                task: &own.task,
                base: &request.base,
                draft: request.draft,
                on_top: first
                    .and_then(|(ready, ..)| told.0.get(*ready)?.branch.as_deref()),
                meets,
            };
            let to = To::piece(own.to.as_str(), [pr.clone()]);
            all.push(Tell::notice(to, text.to_string(), Wake::Ride));
        }
        Ok(all)
    }
}

impl Request {
    /// The merge that says whether it has a conflict now, by `refs` of the copy that holds it as `pr`.
    fn stands(&self, refs: &Refs, pr: &PullRequestRef) -> Result<Tried, Untried> {
        let (Some(base), Some(fetched)) = (refs.base(&self.base), refs.head(pr.number))
        else {
            return Err(Untried::NotHeld(pr.clone()));
        };
        if *fetched != self.head {
            return Err(Untried::Moved {
                named: self.head.clone(),
                fetched: fetched.clone(),
            });
        }
        Ok(Tried {
            base: base.clone(),
            head: fetched.clone(),
        })
    }

    /// Takes it as told in full where its author has only the notice of a draft and it is a draft no longer; whether it was so.
    fn readied(&mut self) -> bool {
        let Some(conflict) = &mut self.conflict else {
            return false;
        };
        let ready = conflict.noticed && !self.draft;
        conflict.noticed &= !ready;
        ready
    }

    /// Keeps what `tried` gave in `mirror`, and answers whether its author has to hear of a conflict: a new one, or one
    /// of a draft that is a draft no longer.
    fn look(
        &mut self,
        mirror: &Mirror<'_>,
        tried: Tried,
        merging: Merging,
        now: Timestamp,
    ) -> bool {
        let base = tried.base.clone();
        self.tried = Some(tried);
        let files = match merging {
            Merging::Clean(_) => {
                self.clean = Some(base);
                self.conflict = None;
                return false;
            }
            Merging::Conflicts { files, .. } => files,
        };
        let (files, more) = Conflict::files(&files);
        if let Some(conflict) = &mut self.conflict {
            (conflict.files, conflict.more) = (files, more);
            return self.readied();
        }
        let cause = self.cause(mirror, &base).unwrap_or_else(|error| {
            tracing::warn!(%error, head = %self.head, "co daemon: what brought a conflict is not known");
            None
        });
        self.conflict = Some(Conflict {
            files,
            more,
            cause,
            since: now,
            noticed: self.draft,
            untold: false,
        });
        true
    }

    /// What brought its conflict with `base`: its own push where the base it last merged into conflicts too, else the
    /// first commit on the base's own line since then that does. One never seen without a conflict is followed from
    /// where its head left the base.
    fn cause(
        &self,
        mirror: &Mirror<'_>,
        base: &Sha,
    ) -> Result<Option<Cause>, GitHubError> {
        let conflicts = |at: &Sha| {
            Ok::<_, GitHubError>(matches!(
                mirror.merge(at, &self.head)?,
                Merging::Conflicts { .. }
            ))
        };
        let since = match &self.clean {
            Some(clean) if conflicts(clean)? => return Ok(Some(Cause::Push)),
            Some(clean) => clean.clone(),
            None => match mirror.fork(base, &self.head)? {
                Some(fork) => fork,
                None => return Ok(None),
            },
        };
        for commit in mirror.landings(&since, base)?.into_iter().take(TRIED) {
            if conflicts(&commit)? {
                let held = mirror.holds_squash(&commit, &self.head)?;
                return Ok(Some(Cause::Landed {
                    commit,
                    pr: None,
                    held,
                }));
            }
        }
        Ok(None)
    }
}

/// What did not read, and when it is tried again.
struct Again {
    due: Due,
    /// When it was tried last.
    since: Timestamp,
    /// How long after that it is tried again.
    wait: Duration,
}

impl Again {
    /// After one more try, at `now`, in which the same did not read. A try that an event brought on before the wait ran
    /// out makes no wait longer.
    fn failed(self, now: Timestamp) -> Again {
        let waited = Duration::try_from(now.duration_since(self.since))
            .is_ok_and(|past| past >= self.wait);
        let longest = Duration::try_from(WHOLE).unwrap_or(AGAIN);
        Again {
            since: now,
            wait: if waited {
                (self.wait * 2).min(longest)
            } else {
                self.wait
            },
            ..self
        }
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Conflicts<G> {
    const NAME: &'static str = "conflicts";
    const EVERY: Duration = WHOLE.unsigned_abs();
    const PAUSE: Duration = AGAIN;

    type Told = ConflictsTold;
    type Error = PassError;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        let whole = self.left.as_ref().map(|(_, whole)| *whole + WHOLE);
        let again = self.again.as_ref().map(|again| now + again.wait);
        let blocked = self
            .left
            .as_ref()
            .filter(|(left, _)| left.untold())
            .map(|_| now + BLOCKED);
        whole
            .into_iter()
            .chain(again)
            .chain(blocked)
            .min()
            .or(Some(now + AGAIN))
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.heard.rung.taken())
    }

    fn pass(
        &mut self,
        told: &mut ConflictsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let mut due = mem::take(&mut self.heard.shared.lock().whole().due);
        let last = self
            .left
            .take()
            .filter(|(left, _)| left == told)
            .map(|(_, whole)| whole);
        let whole = last.filter(|last| now.duration_since(*last) < WHOLE);
        let done = self.round(&mut due, whole.is_none(), told, now);
        self.again = match self.again.take() {
            _ if done.is_ok() && due.is_empty() => None,
            Some(before) if before.due == due => Some(before.failed(now)),
            _ => Some(Again {
                due: due.clone(),
                since: now,
                wait: AGAIN,
            }),
        };
        self.heard.shared.lock().whole().due.add(due);
        if done.is_ok() {
            self.left = Some((told.clone(), whole.unwrap_or(now)));
        }
        done
    }
}

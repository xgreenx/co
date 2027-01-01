//! The reviewers' calls: once a linked request is no draft, each seat its route names is open to its role; a design
//! opens those of the roles that write it while it is one. Of its members who are free, or at work while none is
//! free, as many hear of it as `calls_at_once` says, and the next ones where nobody took it within [`Waits::next`]. Of the
//! free ones, who judged the request before hears first, then whoever has the shortest conversation; those at work are
//! drawn at random. Who had the seat and gave no verdict hears last. The first to take it gets one ask with the link. Who gave the last verdict gets that ask after a push
//! without a take, while free. An architect's seat waits first until the question about the design of the request is
//! answered, and its ask says the answer. An ask without a verdict goes back to the role after [`Waits::seat`]. It ends with the
//! verdict, and the watcher takes it back once the request merges, closes, turns draft or is held for a finding; any other
//! hold stops the merge alone. A coworker's request that merged or closed keeps its seats and its asks until its review is over. Where a request is to
//! merge by a decision of the owner that does not name it, an architect and a security auditor are called too, to say
//! whether the words cover it.

mod board;
mod covers;
mod lonely;
mod shut;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        hash_map::DefaultHasher,
    },
    hash::{
        Hash as _,
        Hasher as _,
    },
    io,
    iter,
    num::NonZeroU8,
    ptr,
    slice,
    sync::Arc,
    time::Duration,
};

use co_core::{
    ARCHITECT,
    At,
    ChangeId,
    ChangeName,
    ChangeOpened,
    CompanyRoles,
    Config,
    Decision,
    Group,
    MANAGER,
    NamesChange as _,
    PrState,
    Presence,
    PullRequestRef,
    Refusal,
    Repo,
    RoleKey,
    Scope,
    Sha,
    ShortSha as _,
    StaffRow,
    TEAM_LEAD,
};
use co_github::{
    Answers,
    ByPr,
    Carry,
    FileDiff,
    GitHub,
    GitHubError,
    Head,
    KeptCarry,
    Measured,
    Unread,
};
use co_ledger::{
    reviews::{
        NeededReview,
        ReviewStands,
    },
    times::Waits,
};
use co_messages::{
    members::{
        KeptStaff,
        Members,
    },
    messages::{
        mailroom::Mailroom,
        record::{
            CALLS,
            Wake,
        },
        room::Part,
    },
    msg::{
        acted::AskedAct,
        notices::WatcherSends,
    },
};
use co_store::{
    action::{
        Act,
        Action,
    },
    assignments::{
        Assignment,
        Assignments,
    },
    exchanges::Exchanges,
    index::Index,
    order::Subtask,
    raised::TaskQuestions,
    roster::{
        Absent,
        Assigned,
        Change,
        Roster,
        SeatOf,
        Why,
    },
    settings::{
        Settings,
        SettingsSet,
    },
    store::{
        Store,
        Write,
    },
    task::{
        Asking,
        Cast,
        Facts,
        KeptFiles,
        LinkedRequest,
        MissingError,
        Of,
        OwnChecks,
        Task,
        Tasks as _,
        Turn,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use covers::{
    Cover,
    Named,
};
use lonely::Lonely;
use shut::Closed;

pub use board::{
    CallBoard,
    CallNews,
    CalledSends,
    CallsRoute,
    Followed,
    HearRoute,
    LeaveRoute,
    NotLeft,
    NotTaken,
    OpenSeat,
    ReadingRoute,
    SeatTakes,
    ServedTakes,
    TakeRoute,
    Taken,
    WaitsForDesign,
};
pub use shut::Shut;

use crate::{
    attendance::Attendance,
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        To,
        news::Bell,
    },
    headchecks::HeadChecks,
    recalls::{
        Push,
        Pushes,
        Reader as PushReader,
    },
    unsaid::KnowsYes,
};

/// How often the requests are read with no change of a task and no event, at least.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// The shortest sleep: a moment that is past stays so while the passes fail, and they never run without a rest.
const PAUSE: Duration = Duration::from_secs(60);

/// How long after a read that GitHub refused it is asked again.
const AGAIN: Duration = Duration::from_secs(5 * 60);

/// Who knows with which rows of other repositories the rows of a request do one thing.
pub trait KnowsSides: Send + Sync {
    /// Each of them with what both share, and its request at the commit that the author of `pr`, of `task`, compared; none
    /// where it has none.
    fn sides(&self, task: &str, pr: &PullRequestRef) -> Vec<String>;

    /// What whoever designs `rows` of `task` has to know: their goal, and what to ask of a design.
    fn brief(&self, task: &str, rows: &[String]) -> String;
}

/// What came of the question about the design of a request's code, which an agent answers before its architect is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Design {
    /// Nobody asks it: the architect is called at once.
    Unasked,
    /// It is to be answered yet.
    Waits,
    /// It ended, with this line for the architect.
    Told(String),
}

/// Who knows what came of the question about the design of a request's code.
pub trait KnowsDesigns: Send + Sync {
    /// It for `pr`, of `task`, whose newest commit is `head`.
    fn design(&self, task: &str, pr: &PullRequestRef, head: &Sha) -> Design;
}

/// Who knows how long the members' conversations are.
pub trait KnowsSizes: Send + Sync {
    /// The tokens that the conversation of each of `members` holds, by its session; none for one that is not known.
    fn sizes(&self, members: &BTreeSet<&str>) -> HashMap<String, u64>;
}

/// Who has nothing in hand, by [`KnowsIdle`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Idle {
    /// The sessions of those whose chats can go on with a review now.
    pub free: BTreeSet<String>,
    /// Whether something keeps another one's chat for a while: a turn, or a person's words.
    pub kept: bool,
}

/// Who knows in whose chat a review is opened with no command of its member: one with nothing in hand, whose chat changes its
/// conversation.
pub trait KnowsIdle: Send + Sync {
    /// Those of `roster`. What follows the chats has the duty look again once a turn that keeps one is over.
    fn idle(&self, roster: &Roster) -> Result<Idle, Refusal>;

    /// Whether `session` is one of them as soon as its turn is over.
    fn ends(&self, roster: &Roster, session: &str) -> Result<bool, Refusal>;
}

/// The duty: one pass at each change of a task and each event of a request.
pub struct Calls<G, A> {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The store, whose plans name who works on a request beside its author, and in whose staff log a seat is given.
    pub store: Arc<Store>,
    /// Takes an ask back, over the log that holds the members' asks and holds.
    pub sends: WatcherSends,
    /// GitHub, which tells each request's newest commit and its files.
    pub github: Arc<G>,
    /// How the checks of a request stand.
    pub checks: Arc<HeadChecks<G>>,
    /// Which earlier verdicts count at a head, kept by the events that come.
    pub carry: Arc<KeptCarry>,
    /// Which reviews a request needs.
    pub settings: Settings,
    /// Who is at work, at rest or off.
    pub attendance: A,
    /// What GitHub told of.
    pub news: CallNews,
    /// Where the open seats are shown.
    pub board: CallBoard,
    /// Where it is written whom the files that the approves name would have called.
    pub pushes: Pushes,
    /// What a request does one thing with, which its reviewers read beside it, and what a design is of.
    pub sides: Arc<dyn KnowsSides>,
    /// What came of the question about the design, which a request's architect is told.
    pub designs: Arc<dyn KnowsDesigns>,
    /// Whether the decision that a request names lets it merge once others say that its words cover it.
    pub yes: Arc<dyn KnowsYes>,
    /// How long the members' conversations are.
    pub sizes: Arc<dyn KnowsSizes>,
    /// In whose chat a review is opened.
    pub idle: Arc<dyn KnowsIdle>,
    /// Rings the exchange, which brings a chat to its review.
    pub exchange: Bell,
    /// The number that the draws among the members at work start from, another one in each process.
    pub seed: u64,
    /// What the passes before found.
    pub looked: Looked,
}

/// What a request calls members for as it stands now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Calling {
    /// The reviews that its route names.
    Reviews,
    /// An architect who writes it: it is a design, and a draft still.
    Design,
    /// Nothing: it is any other draft, or it merged or closed.
    Nothing,
}

/// How the reviews of a request stand at one commit.
#[derive(Clone, Debug)]
struct Reviews {
    /// What they are called for.
    calling: Calling,
    /// Its open seats.
    vacant: Vec<Vacant>,
    /// Its reviews that are in.
    given: Vec<NeededReview>,
    /// Whose changes stand, by name, so that its author has to push.
    changes: Vec<String>,
    /// What it does one thing with.
    sides: Vec<String>,
    /// What the writer of a design has to know; empty for any request but a design that is a draft.
    brief: String,
}

/// What a pass leaves for the next one.
#[derive(Debug, Default)]
pub struct Looked {
    /// Each request as GitHub last told it, and each change that none shows as the store has it.
    live: HashMap<ChangeName, Live>,
    /// How the reviews of each request stand at the commit named, and how many events its task had then: they stay the same
    /// until another event or commit.
    vacant: HashMap<ChangeName, Known>,
    /// The settings they were found by: another set may ask for other reviews.
    by: Option<Arc<SettingsSet>>,
    /// When a request whose files did not read is read again, or a seat that was taken goes back to its role.
    next: Option<Timestamp>,
    /// Those with nothing in hand whom this pass gave no review yet.
    idle: BTreeSet<String>,
    /// Who heard of an open seat in this pass: of another seat somebody else hears first.
    rung: BTreeSet<String>,
    /// The files of each request that is to merge by a decision of the owner, or that may wait for the check of a role, with
    /// the lines it changes.
    files: KeptFiles,
}

/// How the reviews of a request stood.
#[derive(Debug)]
struct Known {
    /// How many events its task had.
    events: usize,
    sha: Sha,
    /// Whom it called to write the design.
    design: Vec<Group>,
    /// The decision that others were to say covers it.
    named: Option<Named>,
    /// Whether a task asked the owner about its merge.
    asks_owner: bool,
    /// The roles that members asked.
    called: BTreeSet<RoleKey>,
    reviews: Reviews,
}

impl Looked {
    /// Whether the open seats of `one`, which calls somebody, are not known at its commit, its task's last event and `set`.
    fn moved(&self, one: &Open, set: &Arc<SettingsSet>) -> bool {
        let Some(live) = self.live.get(&one.change) else {
            return false;
        };
        let calling = live.calling(one);
        if calling == Calling::Nothing {
            return false;
        }
        let known = self.vacant.get(&one.change).filter(|_| self.found_by(set));
        known.is_none_or(|known| {
            known.events != one.events
                || known.sha != live.sha
                || known.reviews.calling != calling
                || known.design != one.design
                || known.named != one.named
                || known.asks_owner != one.asks_owner
                || known.called != one.called
        })
    }

    /// Whether the open seats were found by `set`.
    fn found_by(&self, set: &Arc<SettingsSet>) -> bool {
        self.by.as_ref().is_some_and(|by| Arc::ptr_eq(by, set))
    }
}

/// Whether the author of a request is done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Draft,
    Ready,
    /// It merged or closed.
    Over,
}

impl Stage {
    /// Of a request at `head`; `goes_on` says that its review does so after its end.
    fn of(head: &Head, goes_on: bool) -> Stage {
        match (head.state, head.draft) {
            (PrState::Merged | PrState::Closed, false) if goes_on => Stage::Ready,
            (PrState::Open, true) => Stage::Draft,
            (PrState::Open, false) => Stage::Ready,
            (PrState::Merged | PrState::Closed, _) => Stage::Over,
        }
    }
}

/// How a request or a change stands now.
#[derive(Debug, Clone)]
pub(crate) struct Live {
    sha: Sha,
    /// Whether our App, the owner or a member opened it.
    ours: bool,
    stage: Stage,
    /// The files it changes, both names of a renamed one; none where GitHub's list of them may be cut short, and for a change
    /// that no request shows.
    files: Option<Vec<String>>,
    read: Timestamp,
}

impl Live {
    /// How `opened`, which no request shows, stands: its author opened it for its reviews.
    fn of(opened: &ChangeOpened, now: Timestamp) -> Live {
        Live {
            sha: opened.head.clone(),
            ours: true,
            stage: Stage::Ready,
            files: None,
            read: now,
        }
    }

    /// What `one`, which stands so, calls for.
    fn calling(&self, one: &Open) -> Calling {
        match self.stage {
            Stage::Ready => Calling::Reviews,
            Stage::Draft if !one.design.is_empty() => Calling::Design,
            Stage::Draft | Stage::Over => Calling::Nothing,
        }
    }
}

/// The calls that are out, by the link of their request, or by the number of a change that none shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CallsTold(BTreeMap<String, Vec<Call>>);

impl CallsTold {
    /// The calls on a change of `open` that a request shows by now go on under its link, so who reads it keeps the seat.
    fn follow(&mut self, open: &[Open]) {
        for one in open {
            let (link, number) = (one.change.to_string(), one.number);
            if let Some(number) = number.map(|number| number.to_string())
                && number != link
                && let Some(calls) = self.0.remove(&number)
            {
                self.0.entry(link).or_insert(calls);
            }
        }
    }
}

/// A call that is out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Call {
    /// The positions that fill the seat.
    group: Group,
    /// Who reads: a member's session, or the manager's role; none while the seat is open to its role.
    to: Option<String>,
    /// Since when.
    at: At,
    /// What its ask says; empty while nobody has it.
    text: String,
    /// Whether it says that nobody can fill the seat.
    nobody: bool,
    /// Whether it is for a design that is a draft still, which asks for no review.
    #[serde(default)]
    draft: bool,
    /// Whether its reader asked for as long again.
    #[serde(default)]
    longer: bool,
    /// Who heard that the seat is open.
    #[serde(default)]
    heard: BTreeSet<String>,
    /// Who was told so beside its work, which its turn may end without reading.
    #[serde(default)]
    rode: BTreeSet<String>,
    /// When the last of them heard.
    #[serde(default)]
    asked: Option<At>,
    /// Who had the seat and let the time pass without a verdict.
    #[serde(default)]
    late: BTreeSet<String>,
    /// Who gave the seat back, with the commit at which none of them hears of it again.
    #[serde(default)]
    left: BTreeMap<String, Sha>,
    /// How it stands open at the newest commit; none while somebody has it.
    #[serde(default)]
    lonely: Option<Lonely>,
}

impl Call {
    /// The call as it stands since `at`, when its reader gave the seat back.
    fn given_back(&self, at: At) -> Call {
        Call {
            to: None,
            at,
            text: String::new(),
            longer: false,
            ..self.clone()
        }
    }

    /// What each ask says that is out for it.
    fn asks(&self) -> impl Iterator<Item = &String> {
        let told = self.lonely.as_ref().and_then(|lonely| lonely.told.as_ref());
        iter::once(&self.text).chain(told)
    }
}

/// A seat that no verdict fills at the newest commit.
#[derive(Debug, Clone)]
struct Vacant {
    group: Group,
    last: Option<Judged>,
    /// All who gave a verdict for it, the newest first.
    judges: Vec<String>,
    /// Who read for it the merged request that this one mends.
    knows: Option<String>,
    /// Whose `changes` of an older commit stand for it, with findings another review can judge.
    asking: Vec<String>,
    /// Whose `changes` stand without such findings, which nobody else can end.
    bound: Option<String>,
    /// What it is asked of the decision by which the request is to merge.
    covers: Option<Cover>,
}

/// The last verdict for a seat, given at an older commit.
#[derive(Debug, Clone)]
struct Judged {
    by: String,
    at: At,
}

impl Vacant {
    /// Whether a verdict of its own came after `call`, which that ended.
    fn ended(&self, call: &Call) -> bool {
        self.last.as_ref().is_some_and(|judged| judged.at > call.at)
    }

    fn is_architects(&self) -> bool {
        self.group.iter().any(|role| role == ARCHITECT)
    }

    fn is_leads(&self) -> bool {
        self.group.iter().any(|role| role == TEAM_LEAD)
    }
}

/// An open request or change whose reviewers are the duty's to call and that no word holds.
pub(crate) struct Open {
    /// Its link, or its number where no request shows it.
    change: ChangeName,
    /// Its number, where it has one.
    number: Option<ChangeId>,
    repo: Repo,
    /// How its author opened it last, where no request shows it.
    here: Option<ChangeOpened>,
    task: String,
    title: String,
    /// The plan rows it is for.
    rows: Vec<String>,
    /// The merged request it mends.
    mends: Option<ChangeName>,
    /// The session of the member that linked or opened it.
    author: String,
    /// The members that wrote a part of it, by the logs of all tasks: a row of any may have gone into it.
    wrote: BTreeSet<String>,
    /// The session of its task's lead; none where the task has none or the lead wrote it.
    lead: Option<String>,
    /// The login of the person outside the company who opened it.
    outside: Option<String>,
    /// Who is called to write it while it is a draft, as the design of a row is.
    design: Vec<Group>,
    /// The row that it is the design of; none for any other.
    designs: Option<Subtask>,
    /// The sessions of those who get no part in the design.
    without: BTreeSet<String>,
    /// The decision of the owner by which it is to merge, where others say whether its words cover it.
    named: Option<Named>,
    /// Whether a task that links it asks the owner about each of its merges.
    asks_owner: bool,
    /// The roles whose verdict on it a member asked for, at a review of theirs.
    called: BTreeSet<RoleKey>,
    /// Whether its author may stand for the reviews every request needs.
    own: bool,
    /// Whether a coworker opened it, as its task has it.
    is_coworkers: bool,
    /// Whether it merged or closed and its review goes on: a coworker's.
    goes_on: bool,
    events: usize,
    /// When its last verdict was given, where its task changed since the last look.
    judged: Option<At>,
    /// Its task, where that changed since the last look.
    changed: Option<Arc<Task>>,
}

impl Open {
    /// Each name that an ask may call it by.
    fn names(&self) -> Vec<ChangeName> {
        let number = self.number.map(ChangeName::Number);
        iter::once(self.change.clone()).chain(number).collect()
    }

    /// Whether somebody outside the company opened it, where `is_ours` says that GitHub shows an account of the company there. The
    /// owner's own is a coworker's, and the program's is nobody's.
    fn is_from_outside(&self, is_ours: bool) -> bool {
        self.outside.is_some() && (self.is_coworkers || !is_ours)
    }

    /// Those of `index` that are called for at `now`, each once, by the task it belongs to; and what keeps the seats of the
    /// others closed.
    fn all(
        (index, gone, now): (&Index, &Absent, Timestamp),
        set: &Arc<SettingsSet>,
        questions: &TaskQuestions,
        looked: &Looked,
    ) -> (Vec<Open>, Closed) {
        let (mut open, mut shut) = (Vec::new(), Closed::default());
        for listed in index.to_review() {
            let (task, name, author) = (listed.task, listed.change, listed.author);
            let events = task.events.len();
            let subject = name.subject();
            let link = task.link_of(&subject);
            let change = link.clone().map_or_else(|| name.clone(), ChangeName::from);
            let number = match name {
                ChangeName::Number(number) => Some(*number),
                ChangeName::PullRequest(_) => None,
            };
            let calls = task.calls_reviewers(name, &set.config.routing, now);
            let repo = match task.repo_of(name) {
                _ if listed.is_blocked(questions) => Err(Shut::Blocked),
                _ if !calls => Err(Shut::NotCalled),
                repo => repo.ok_or(Shut::Unread),
            };
            let repo = match repo {
                Ok(repo) => repo,
                Err(why) => {
                    shut.add(&change, number, why);
                    continue;
                }
            };
            let rows = task.rows_of(name, Of::Any);
            let designs = rows.first().and_then(|row| {
                Some(Subtask {
                    task: task.id.parse().ok()?,
                    row: row.clone(),
                })
            });
            let designed = link.as_ref().filter(|pr| !task.design_seats(pr).is_empty());
            let designs = designs.filter(|_| designed.is_some());
            let design: Vec<Group> =
                designs.iter().map(|_| vec![ARCHITECT.to_owned()]).collect();
            let own = link.as_ref().is_some_and(|pr| {
                let links = index.tasks().filter(|task| task.prs.contains_key(pr));
                OwnChecks::<()>::allowed(&set.config.approvals.merge, pr, links)
            });
            let named = link.as_ref().and_then(|pr| Named::of(task, pr));
            let asks_owner = link
                .as_ref()
                .is_some_and(|pr| index.tasks().any(|task| task.asks_owner(pr)));
            let same =
                looked.vacant.get(&change).is_some_and(|known| {
                    known.events == events && known.design == design
                }) && looked.found_by(set);
            let mut one = Open {
                number,
                here: task.unshown(&subject).cloned(),
                repo,
                change,
                task: task.id.clone(),
                title: task.title.clone(),
                rows: rows.to_vec(),
                mends: task.request(name).and_then(LinkedRequest::mends).cloned(),
                author: author.to_owned(),
                outside: task.outside.get(name).cloned(),
                wrote: index
                    .tasks()
                    .flat_map(|task| task.writers(name))
                    .map(str::to_owned)
                    .collect(),
                lead: None,
                designs,
                design,
                without: designed
                    .map(|pr| task.design_without(pr))
                    .unwrap_or_default(),
                named,
                asks_owner,
                called: BTreeSet::new(),
                own,
                is_coworkers: task.is_coworkers(name),
                goes_on: task.goes_on(name).is_some(),
                events,
                judged: (!same).then(|| Open::judged(task, name)).flatten(),
                changed: (!same).then(|| Arc::clone(task)),
            };
            let lead = task.lead(gone);
            one.lead = lead
                .filter(|lead| !one.is_by(lead) && !one.wrote.contains(*lead))
                .map(str::to_owned);
            open.push(one);
        }
        (open, shut)
    }

    /// What its reader does, who is asked `covers`: a review, or a word on the decision alone where one of its role approved
    /// the commit already; or the design itself, while it is a `draft`.
    fn act(&self, draft: bool, covers: Option<Cover>) -> Act {
        match &self.designs {
            Some(row) if draft => Act::Draft {
                row: row.clone(),
                seat: NonZeroU8::MIN,
            },
            _ if covers.is_some_and(|covers| covers.approved) => {
                Act::Cover(self.change.clone())
            }
            _ => Act::Review {
                change: self.change.clone(),
                seat: None,
            },
        }
    }

    /// What its seats are of: the change, and the row that it is the design of.
    fn seats_of(&self) -> impl Iterator<Item = SeatOf> {
        let design = self.designs.clone().map(SeatOf::Design);
        iter::once(SeatOf::Change(self.change.clone())).chain(design)
    }

    /// The command that does `what` with a review of it.
    fn command(&self, what: &str) -> String {
        let kind = match self.here {
            Some(_) => "change",
            None => "pr",
        };
        format!("`co {kind} {what} {}`", self.change)
    }

    /// What shows what it changes, or with `since` what it changed since the reader's last verdict.
    fn shown(&self, since: bool) -> String {
        let change = &self.change;
        let branch = self.here.as_ref().map(|opened| {
            format!("It is branch `{}` of {}: ", opened.branch, opened.repo)
        });
        let since = match since {
            true => " --since",
            false => "",
        };
        format!("{}`co pr diff {change}{since}`", branch.unwrap_or_default())
    }

    /// Whether `session` is the member that wrote it, who reviews none of it. A person outside the company wrote theirs, so
    /// the member that linked it reviews it like any other.
    fn is_by(&self, session: &str) -> bool {
        self.outside.is_none() && self.author == session
    }

    /// When the last verdict on `change` of `task` was given.
    fn judged(task: &Task, change: &ChangeName) -> Option<At> {
        let thread = task.thread(&change.subject());
        let mut entries = thread.iter().rev();
        let last = entries.find(|entry| entry.verdict().is_some())?;
        Some(last.event.at)
    }
}

/// A request to call for, with the members it may fall to.
pub(crate) struct Round<'a> {
    open: &'a Open,
    sha: &'a Sha,
    calling: Calling,
    /// Whether our App or the owner opened it.
    ours: bool,
    members: &'a Members,
    rows: &'a [StaffRow],
    /// What it does one thing with.
    sides: &'a [String],
    /// What the writer of a design has to know.
    brief: &'a str,
    /// What came of the question about its design.
    design: &'a Design,
    /// The sessions that worked on it beside its author.
    helpers: BTreeSet<String>,
    /// The sessions of those whose chats go on with a review in the conversation of that review.
    chats: &'a BTreeSet<String>,
    /// Who has what.
    have: &'a Assignments,
    /// How long each call waits.
    times: &'a Waits,
}

/// Who gets the ask for a seat without a take.
struct Given {
    to: String,
    /// Whether nobody else can fill it: whoever asked for changes without findings that another could judge; or the lead,
    /// or the manager, where no lead can judge. Any other is the last reader, of the merged request it mends where it had
    /// none, while free.
    alone: bool,
}

/// How a seat stands after a pass.
struct Seated {
    call: Call,
    /// What the board shows of it.
    shows: OpenSeat,
    /// Who hears of it.
    tells: Vec<Tell>,
    /// Whose ask is written down without a word to them: what starts their chat comes once the review lies there.
    opens: Option<Opens>,
    /// Who has it now, where the staff log does not say so yet.
    assigned: Option<Assigned>,
}

/// The ask of who gets a review that the daemon opens.
struct Opens {
    to: String,
    action: Action,
    text: String,
    acts: Vec<AskedAct>,
}

/// Who has a seat, as the staff log tells it.
struct Reading {
    call: Call,
    /// The ask of it, where a stop kept that back.
    unsent: bool,
    /// The same with what it is asked now, where that changed since.
    assigned: Option<Assigned>,
}

/// Who can fill a seat.
struct Sitters {
    /// Those who may take it: nobody whose limits keep them from it, and who wrote a part of it only where they read it apart
    /// from the work.
    able: BTreeSet<String>,
    /// Those of them who hear of it now: at rest.
    free: BTreeSet<String>,
    /// Those of them at work.
    working: BTreeSet<String>,
    /// Those of them who wrote a part of it.
    wrote: BTreeSet<String>,
    /// Whether none of them is at work or at rest.
    nobody: bool,
}

/// What the readers of a design do with it.
const TRIED: &str = "\n**It is a design, so read it to prove it wrong:** look for the case in which it breaks, loses or shows what it \
                     must not, and for each point of the owner that it meets otherwise than they said, which goes to the owner first.";

/// What is said of an open seat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Words {
    /// The ask of who gave no verdict for it yet.
    first: String,
    /// The ask of who gave the last one.
    again: String,
    /// The ask of one in whose chat the daemon opens it.
    opened: String,
    /// Whether that one reads only what changed since its verdict; any other reads the whole change.
    since: bool,
    /// What a take prints behind the ask: the message names it alone, so that nobody reads it twice.
    pub(crate) brief: String,
    /// The offer to a member of its role.
    offer: String,
    /// The word that nobody can fill it.
    nobody: String,
    /// What answers the ask; none for a design, which is no write on the request.
    pub(crate) acts: Vec<AskedAct>,
}

impl Words {
    /// The ask of one who gave the last verdict, `again`, or of any other.
    fn ask(&self, again: bool) -> String {
        match again {
            true => self.again.clone(),
            false => self.first.clone(),
        }
    }

    /// What a take prints: the ask `text` and the `brief` behind it.
    pub(crate) fn told(text: String, brief: &str) -> String {
        match brief.is_empty() {
            true => text,
            false => format!("{text}\n\n{brief}"),
        }
    }

    /// How much of the change the ask of the same is for.
    fn reads(&self, again: bool) -> Scope {
        match again && self.since {
            true => Scope::Since,
            false => Scope::Whole,
        }
    }

    /// What is said of `vacant`; `alone` where one member keeps it until its verdict.
    fn of(round: &Round<'_>, vacant: &Vacant, alone: bool) -> Words {
        let Round {
            open,
            sha,
            calling,
            members,
            sides,
            brief,
            design,
            ..
        } = round;
        let Open {
            change: pr, task, ..
        } = open;
        let [take, leave] = ["take", "leave"].map(|what| open.command(what));
        let positions = Turn::positions(slice::from_ref(&vacant.group));
        let whose = round.whose();
        let sha = sha.short_sha();
        let minutes = round.times.seat.0;
        let next = format!(
            "Without a take in {} minutes the next one of that role hears of it.",
            round.times.next.0
        );
        let until = match alone {
            true => String::new(),
            false => format!(
                " In {minutes} minutes without one the seat is open to its role again; {take} keeps it once \
                 for {minutes} more, and {leave} gives it back."
            ),
        };
        if *calling == Calling::Design {
            let rows: Vec<String> = open
                .rows
                .iter()
                .map(|row| format!("{task}/{row}"))
                .collect();
            let rows = rows.join(", ");
            return Words {
                first: format!(
                    "{pr} waits for your design of {rows}, as {positions}. {whose} You alone write it, and three others read it then \
                     to prove it wrong. {take} prints what it is of. It is yours until it is ready; {leave} gives it back."
                ),
                brief: format!(
                    "{brief}\n\n**Write `design.md` on the branch of {pr}:** how it works and why, a line for each point of the owner, \
                     what is stored today and what an older version does with the new form, which code it copies, by path, and \
                     what it leaves open. Where the work splits, `rows.md` beside it lists the rows; without that file the row \
                     goes whole to one developer. What you would do otherwise than the owner said goes to the owner first. Then \
                     `co pr link {task} {pr}`, and mark it ready."
                ),
                offer: format!(
                    "{pr} waits for a design of {rows} by {positions}. {whose}\n{take} makes it yours. {next}"
                ),
                nobody: format!(
                    "Nobody can write the design of {rows} as {positions}, {pr}: each of them was left out, has the row or is \
                     off. Say who does. {whose}"
                ),
                ..Words::default()
            };
        }
        let beside: String = sides
            .iter()
            .map(|side| {
                format!(
                    "\n- **Read beside it, since they do one thing together:** {side}"
                )
            })
            .collect();
        let opened = format!(
            "{pr} is yours to review, as {positions}, at `{sha}`. {whose}{beside}\n`co` opens it in this chat: what {take} prints \
             comes there by itself, and a message starts you. `co verdict {pr} --last` hands the form in, ends this ask and your \
             turn. After a push, read the newest commit: no other call comes before your verdict.{until}"
        );
        let ask = |what: &str, since: bool| {
            let written = match since {
                true => "what changed since your last verdict",
                false => "the change",
            };
            let read = match pr {
                ChangeName::PullRequest(_) => format!(
                    "{take} prints {written} and the form of your review, and `co verdict {pr} --last` hands the form in, ends \
                     this ask and your turn."
                ),
                ChangeName::Number(_) => format!(
                    "{} shows it, and `co verdict {task} {pr} --sha <head> --findings <file> --last` ends this ask \
                     and your turn.",
                    open.shown(since)
                ),
            };
            format!(
                "{pr} waits for {what}, as {positions}, at `{sha}`. {whose}{beside}\n{read} After a push, read the newest \
                 commit: no other call comes before your verdict.{until}"
            )
        };
        let lifts = |besides: Option<&str>| {
            let asking = vacant
                .asking
                .iter()
                .filter(|by| Some(by.as_str()) != besides);
            let asking: Vec<&str> =
                asking.map(|by| members.directory.label(by)).collect();
            match asking.as_slice() {
                [] => String::new(),
                by => format!(
                    " {} asked for changes that still stand: the same command shows the findings, and `lifts` in your \
                     file ends another's.",
                    by.join(" and ")
                ),
            }
        };
        let others = lifts(vacant.last.as_ref().map(|last| last.by.as_str()));
        let old = vacant.last.as_ref().map(|last| {
            format!(
                " The verdict of {} there is of an older commit.",
                members.directory.label(&last.by)
            )
        });
        let old = old.unwrap_or_default();
        let design = match design {
            Design::Told(line) if vacant.is_architects() => format!("\n{line}"),
            Design::Told(_) | Design::Waits | Design::Unasked => String::new(),
        };
        // One who approved the same commit has read all of it.
        let approved = vacant.covers.is_some_and(|covers| covers.approved);
        let old = match approved {
            true => String::new(),
            false => old,
        };
        let what = match approved {
            true => "your word on the decision it is to merge by",
            false => "your review",
        };
        let again = match approved {
            true => what,
            false => "your review again, at a commit newer than your verdict",
        };
        let covers = vacant
            .covers
            .map(|covers| covers.asks())
            .unwrap_or_default();
        let covers = match &open.designs {
            Some(_) => format!("{TRIED}{covers}"),
            None => covers,
        };
        // Only a read of the whole change shows another's findings.
        let since = others.is_empty() && !approved;
        Words {
            first: ask(what, false) + &old + &lifts(None) + &design + &covers,
            again: ask(again, since) + &others + &covers,
            opened: opened + &lifts(None) + &design + &covers,
            since,
            brief: String::new(),
            offer: format!(
                "{pr} waits for a review as {positions}, at `{sha}`. {whose}\n{take} makes it yours. \
                 {next}{old}"
            ),
            nobody: format!(
                "Nobody can review {pr} as {positions}: each of them wrote it, works on it, is off or takes no such review. \
                 Say who does, in a message that waits at the review: `co msg send {pr}#<role> --verdict {pr} --body-file -`. {whose}"
            ),
            acts: vec![AskedAct::Verdict((*pr).clone())],
        }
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

    /// What `session`, a member or the manager's role, does in the seat `vacant`.
    fn action(&self, vacant: &Vacant, session: &str) -> Action {
        let member = self.members.roster.by_session(session);
        let role = member.map_or(session, |member| &member.role);
        let draft = self.calling == Calling::Design;
        Action {
            role: CompanyRoles::position_of(role).into(),
            act: self.open.act(draft, vacant.covers),
        }
    }

    /// Whether the daemon opens what `session` does in the seat `vacant`: a review of a pull request, where its chat changes its
    /// conversation.
    fn is_opened(&self, vacant: &Vacant, session: &str) -> bool {
        self.chats.contains(session)
            && self.members.roster.running.contains_key(session)
            && self.open.change.pull_request().is_some()
            && matches!(self.action(vacant, session).act, Act::Review { .. })
    }

    /// Whom a call of `session` to the seat `vacant` is for.
    fn calls(&self, vacant: &Vacant, session: &str) -> To {
        match self.members.roster.by_session(session) {
            Some(_) => To::called(session, self.action(vacant, session)),
            None => To::from(session),
        }
    }

    /// Whose request it is, for which task, and what it mends.
    fn whose(&self) -> String {
        let Open {
            task,
            title,
            author,
            outside,
            mends,
            ..
        } = self.open;
        let whose = match outside {
            // The program names itself where it links a request of its own, and a stranger may have the same name.
            Some(login) if self.open.is_from_outside(self.ours) => {
                format!("{login}'s, from outside the company")
            }
            _ => format!("{}'s", self.members.directory.label(author)),
        };
        let mut whose = format!("It is {whose}, for {task}, \"{title}\".");
        if let Some(merged) = mends {
            whose += &format!(
                " It mends {merged}: ask for changes where it does more than that."
            );
        }
        if self.open.goes_on {
            whose += " It merged or closed, and its review goes on: what you find is for a next change of its author.";
        }
        whose
    }

    /// Whether `session` wrote it or a part of it, or works on it: of a design also who has the seat in which it was written.
    fn wrote(&self, session: &str) -> bool {
        let designs = self.open.designs.clone().map(SeatOf::Design);
        let has_it = |has: &Assignment| {
            has.session == session && SeatOf::act(&has.action.act) == designs
        };
        self.open.is_by(session)
            || self.helpers.contains(session)
            || designs.is_some() && self.have.iter().any(has_it)
    }

    /// Whether `session` may fill `vacant`, by what it had to do with the request. Who wrote a part of it reads it apart from that
    /// work alone, and nobody reads a design of their own. Of a design those whom its call left out may neither.
    fn may_fill(&self, session: &str, vacant: &Vacant) -> bool {
        if self.open.without.contains(session) {
            return false;
        }
        match self.calling {
            Calling::Design => true,
            Calling::Reviews | Calling::Nothing => {
                !self.wrote(session)
                    || self.open.designs.is_none() && self.reviews_apart(session, vacant)
            }
        }
    }

    /// Whether `session` can give the review that fills `vacant` in a conversation begun for that alone, as who wrote a part of
    /// the request may: its chat runs that one, or goes on in one once it takes the seat.
    fn reviews_apart(&self, session: &str, vacant: &Vacant) -> bool {
        if self.calling == Calling::Reviews && self.chats.contains(session) {
            return true;
        }
        let begun = self.members.roster.begun_for(session);
        let number = self.open.number.map(ChangeName::Number);
        let names = [self.open.change.clone()].into_iter().chain(number);
        begun
            .and_then(|action| action.reviews(&names.collect()))
            .is_some_and(|role| role.is_in(&vacant.group))
    }

    /// The sessions that can fill `vacant`, whether they are free or not: an ask any of them holds is its call.
    fn readers(&self, vacant: &Vacant) -> BTreeSet<String> {
        let sitters = self.members.roster.members().iter().filter(|member| {
            let position = CompanyRoles::position_of(&member.role);
            self.may_fill(&member.session, vacant)
                && vacant.group.iter().any(|role| role == position)
        });
        let mut readers: BTreeSet<String> =
            sitters.map(|member| member.session.clone()).collect();
        if vacant.is_leads() {
            match &self.open.lead {
                Some(lead) => {
                    readers.insert(lead.clone());
                }
                None => readers
                    .extend(self.members.directory.resolve(MANAGER).unwrap_or_default()),
            }
        }
        readers
    }
}

impl<G: GitHub + Send + Sync + 'static, A: Attendance> Calls<G, A> {
    /// Reads from GitHub each of `open` that is new, that an event named, that was judged since its last read, or whose last
    /// read is old.
    fn look(&mut self, open: &[Open], now: Timestamp) {
        let named = self.news.take();
        let looked = &mut self.looked.live;
        looked.retain(|pr, _| open.iter().any(|open| open.change == *pr));
        looked.retain(|pr, live| {
            pr.pull_request()
                .is_some_and(|pr| !named.requests.contains(pr))
                && now.duration_since(live.read).unsigned_abs() < EVERY
        });
        for one in open {
            // The event of a push may come after the verdict on it, or never.
            let read = looked.get(&one.change).map(|live| At::from(live.read));
            if one.judged.zip(read).is_some_and(|(at, read)| at >= read) {
                looked.remove(&one.change);
            }
            // Its end was read before the task heard of it.
            if one.goes_on
                && looked
                    .get(&one.change)
                    .is_some_and(|live| live.stage == Stage::Over)
            {
                looked.remove(&one.change);
            }
            if let Some(opened) = &one.here {
                looked.insert(one.change.clone(), Live::of(opened, now));
            }
        }
        let due: Vec<PullRequestRef> = open
            .iter()
            .filter(|open| !looked.contains_key(&open.change))
            .filter_map(|open| open.change.pull_request())
            .cloned()
            .collect();
        if due.is_empty() {
            return;
        }
        let goes_on: BTreeSet<&PullRequestRef> = open
            .iter()
            .filter(|one| one.goes_on)
            .filter_map(|one| one.change.pull_request())
            .collect();
        let stage =
            |pr: &PullRequestRef, head: &Head| Stage::of(head, goes_on.contains(pr));
        // Where GitHub answers nothing, the store alone still tells what keeps some of them closed.
        let (heads, mut unread) = Answers::of(self.github.heads(&due), &due).apart();
        let asked: Vec<PullRequestRef> = heads
            .iter()
            .filter(|(pr, head)| stage(pr, head) == Stage::Ready)
            .map(|(pr, _)| pr.clone())
            .collect();
        let mut paths = ByPr::new();
        if !asked.is_empty() {
            // Those whose heads were read are called, whatever becomes of the rest.
            let (told, unlisted) =
                Answers::of(self.github.changed_paths(&asked), &asked).apart();
            paths = told;
            unread.extend(unlisted);
        }
        for (pr, head) in heads {
            if unread.why(&pr).is_some() {
                continue;
            }
            let stage = stage(&pr, &head);
            let files = match paths.remove(&pr).flatten() {
                Some(paths) => Ok(Some(paths)),
                None if stage == Stage::Ready => self.alone(&pr),
                None => Ok(None),
            };
            let files = match files {
                Ok(files) => files,
                Err(error) => {
                    unread.extend(Unread::all(slice::from_ref(&pr), error));
                    continue;
                }
            };
            let live = Live {
                sha: head.sha,
                ours: head.author.looked_after(),
                stage,
                files,
                read: now,
            };
            self.looked.live.insert(pr.into(), live);
        }
        if !unread.is_empty() {
            // The others are called all the same; the next pass reads these again.
            tracing::warn!(%unread, "co_watch::calls: how they stand is not known");
            self.wake(now + AGAIN);
        }
    }

    /// Every path `pr` changes, by a question of its own; none where the list may be cut short.
    fn alone(&self, pr: &PullRequestRef) -> Result<Option<Vec<String>>, GitHubError> {
        let files = self.github.whole_files(pr)?;
        Ok(files.as_deref().map(FileDiff::all_paths))
    }

    /// Has the next pass come at `then` at the latest: no event tells of it.
    fn wake(&mut self, then: Timestamp) {
        self.looked.next = Some(self.looked.next.map_or(then, |next| next.min(then)));
    }

    /// How the reviews of `task`'s request `open` stand at `live`'s commit. An open seat is each group its route names there
    /// that no verdict fills, but for one whose changes its author has to answer: with a mend, or at this commit by its
    /// own review.
    fn reviews(
        &self,
        config: &Config,
        (open, live, calling): (&Open, &Live, Calling),
        task: &Task,
        carry: &mut Carry<'_>,
    ) -> Result<Reviews, MissingError> {
        let pr = &open.change;
        let thread = task.thread(&pr.subject());
        let facts = Facts {
            config,
            repo: &open.repo,
            paths: live.files.as_deref(),
            own: open.own,
            is_merged: false,
        };
        let recorded = task.required_at(&pr.subject(), &thread, Some(&live.sha));
        let needed = task.needed((pr, Some(&live.sha)), recorded, Some(facts));
        let mut groups = needed.of_others();
        if calling == Calling::Design {
            groups.clone_from(&open.design);
        }
        let mut turns = task.turns(carry);
        let reviews = turns.reviews(pr, Some(&live.sha))?;
        let objectors = turns.objectors(pr, Some(&live.sha), None)?;
        let objecting: BTreeSet<&str> = objectors
            .into_iter()
            .map(|(voice, _)| voice.member)
            .collect();
        let changes = objecting
            .into_iter()
            .map(|member| task.names.get(member).map_or(member, String::as_str))
            .map(str::to_owned)
            .collect();
        let cast = Cast(reviews.into_values().collect());
        let said = turns.said(pr, Some(&live.sha), iter::empty())?;
        let answered = |group: &Group| {
            cast.0.iter().any(|v| {
                v.decision == Decision::Changes
                    && v.role.is_in(group)
                    && !task.answered_here(pr, v)
            })
        };
        let judged = |group: &Group| -> Vec<Judged> {
            let given = task.gave((pr, group), &thread);
            let given = given.map(|(by, at)| Judged {
                by: by.to_owned(),
                at,
            });
            given.collect()
        };
        let merged = task.request(pr).and_then(LinkedRequest::mends);
        let wrote = merged.and_then(|merged| task.self_reviewer(merged));
        let read = merged.map(|merged| task.thread(&merged.subject()));
        let knows = |group: &Group| {
            let entries = read.iter().flat_map(|thread| thread.iter().rev());
            let of_group = entries.filter(|entry| {
                entry
                    .counted()
                    .is_some_and(|verdict| verdict.role.is_in(group))
            });
            let mut readers = of_group.map(|entry| task.member_id(&entry.event.session));
            readers
                .find(|&reader| !open.is_by(reader) && Some(reader) != wrote)
                .map(str::to_owned)
        };
        let asking = |group: &Group| -> (Vec<String>, Vec<String>) {
            let standing = group
                .iter()
                .flat_map(|role| task.asking(pr, &RoleKey::from(role.as_str())));
            let (typed, bare): (Vec<_>, Vec<_>) =
                standing.partition(|one| !one.verdict.findings.is_empty());
            let names = |asking: Vec<Asking<'_>>| {
                asking
                    .into_iter()
                    .map(|one| one.member.to_owned())
                    .collect()
            };
            (names(typed), names(bare))
        };
        let unmet = cast
            .unmet(&groups, &[])
            .into_iter()
            .filter(|group| !answered(group));
        let seat = |group: Group| {
            let (asking, bare) = asking(&group);
            let judged = judged(&group);
            Vacant {
                judges: judged.iter().map(|one| one.by.clone()).collect(),
                last: judged.into_iter().next(),
                knows: knows(&group),
                asking,
                bound: bare.into_iter().next(),
                covers: None,
                group,
            }
        };
        let mut vacant: Vec<Vacant> = unmet.map(seat).collect();
        if calling == Calling::Reviews {
            let covers = self.covers(config, (open, live), task, &said)?;
            for (role, covers) in covers {
                let group = vec![role.to_owned()];
                if answered(&group) {
                    continue;
                }
                match vacant.iter_mut().find(|seat| seat.group == group) {
                    Some(seat) => seat.covers = Some(covers),
                    None => vacant.push(Vacant {
                        covers: Some(covers),
                        ..seat(group)
                    }),
                }
            }
            for group in self.silent(config, (open, live), &said)? {
                let called = vacant
                    .iter()
                    .any(|seat| group.iter().all(|role| seat.group.contains(role)));
                if !called && !answered(&group) {
                    vacant.push(seat(group));
                }
            }
            // Who reviewed this very commit may be asked again, and needs no seat for that.
            let judged_here = |role: &RoleKey| {
                let mut verdicts = thread.iter().filter_map(|entry| entry.review());
                verdicts
                    .any(|one| one.role == *role && one.sha.as_ref() == Some(&live.sha))
            };
            let called = open.called.iter().filter(|role| !judged_here(role));
            for role in Self::awaited(task, pr).into_iter().chain(called) {
                let group = vec![role.as_str().to_owned()];
                let called = vacant.iter().any(|seat| role.is_in(&seat.group));
                if !called && !answered(&group) {
                    vacant.push(seat(group));
                }
            }
        }
        let filled = groups
            .iter()
            .filter(|group| !vacant.iter().any(|seat| seat.group == **group));
        let given = filled.filter_map(|group| {
            let counts = cast.0.iter().filter(|verdict| verdict.role.meets(group));
            // One that asks for changes stands before an approve of another role of the group.
            let verdict = counts.max_by_key(|one| one.decision == Decision::Changes)?;
            let mut given = thread.iter().rev().filter(|entry| {
                entry.counted().is_some_and(|one| ptr::eq(one, *verdict))
            });
            let entry = given.next()?;
            Some(NeededReview {
                group: group.clone(),
                stands: ReviewStands::Given {
                    by: task.member_id(&entry.event.session).to_owned(),
                    decision: verdict.decision,
                    at: entry.event.at,
                },
            })
        });
        let given = given.collect();
        Ok(Reviews {
            calling,
            vacant,
            given,
            changes,
            sides: pr
                .pull_request()
                .map(|pr| self.sides.sides(&open.task, pr))
                .unwrap_or_default(),
            brief: match calling {
                Calling::Design => self.sides.brief(&open.task, &open.rows),
                Calling::Reviews | Calling::Nothing => String::new(),
            },
        })
    }

    /// The roles of `task` whose `changes` on `pr` stand, whether a path of it needs their review or not: they read what
    /// answers it. A request's merge takes no manager's verdict.
    fn awaited<'t>(task: &'t Task, pr: &ChangeName) -> BTreeSet<&'t RoleKey> {
        let thread = task.thread(&pr.subject());
        let roles: BTreeSet<&RoleKey> = thread
            .iter()
            .filter_map(|entry| Some(&entry.counted()?.role))
            .collect();
        roles
            .into_iter()
            .filter(|role| *role.as_str() != *MANAGER)
            .filter(|role| !task.asking(pr, role).is_empty())
            .collect()
    }

    /// Writes whom the files that the approves of `task`'s request `open` name call at `live`'s commit; nothing where
    /// nobody judged it before. A failure is told to the log alone: the calls go out all the same.
    fn written(&self, open: &Open, task: &Task, live: &Live, carry: &mut Carry<'_>) {
        let Some(pr) = open.change.pull_request() else {
            return;
        };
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
                enforced: self.carry.second_look().enforce_reviews,
                readers: looks
                    .iter()
                    .map(|look| {
                        PushReader::of(
                            look,
                            task.reviewer(look.voice.member, look.verdict),
                        )
                    })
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

    /// How the reviews stand of each of `open` that calls somebody by what GitHub told, and the requests of which that is not known.
    fn stand(
        &mut self,
        open: &[Open],
        set: &Arc<SettingsSet>,
        now: Timestamp,
    ) -> (HashMap<ChangeName, Reviews>, BTreeSet<String>) {
        let mut unread = false;
        let reads = Arc::clone(&self.carry);
        let mut carry = reads.carry();
        let moved = open
            .iter()
            .filter(|one| self.looked.moved(one, set))
            .filter_map(|one| one.change.pull_request());
        carry.expect(&moved.collect::<Vec<_>>());
        let (mut vacant, mut kept, mut unknown) =
            (HashMap::new(), HashMap::new(), BTreeSet::new());
        for one in open {
            let Some(live) = self.looked.live.get(&one.change) else {
                // GitHub does not show it: whoever was called stays so.
                unknown.insert(one.change.to_string());
                continue;
            };
            if live.stage == Stage::Over && one.is_coworkers {
                // Its task has yet to hear of the end, and then tells that the review goes on: its readers keep their seats.
                unknown.insert(one.change.to_string());
                continue;
            }
            let calling = live.calling(one);
            if calling == Calling::Nothing {
                continue;
            }
            let before = self.looked.vacant.get(&one.change);
            let same = before.filter(|_| !self.looked.moved(one, set));
            let pushed = before.is_none_or(|known| known.sha != live.sha);
            let mut judged = |task: &Task| {
                if pushed {
                    self.written(one, task, live, &mut carry);
                }
                self.reviews(&set.config, (one, live, calling), task, &mut carry)
            };
            let reviews = match (same, &one.changed) {
                (Some(known), _) => Ok(known.reviews.clone()),
                (None, Some(task)) => judged(task),
                (None, None) => {
                    // Its commit moved and its task did not.
                    let read = self.staff.read(|index, _| {
                        index.task_of(&one.change.subject()).ok().flatten().cloned()
                    });
                    match read {
                        Ok(Some(task)) => judged(&task),
                        Ok(None) | Err(_) => {
                            unknown.insert(one.change.to_string());
                            continue;
                        }
                    }
                }
            };
            match reviews {
                Ok(reviews) => {
                    let known = Known {
                        events: one.events,
                        sha: live.sha.clone(),
                        design: one.design.clone(),
                        named: one.named,
                        asks_owner: one.asks_owner,
                        called: one.called.clone(),
                        reviews: reviews.clone(),
                    };
                    kept.insert(one.change.clone(), known);
                    vacant.insert(one.change.clone(), reviews);
                }
                Err(error) => {
                    tracing::warn!(%error, pr = %one.change, "co_watch::calls: its open seats are not known");
                    unknown.insert(one.change.to_string());
                    unread = true;
                }
            }
        }
        if unread {
            self.wake(now + AGAIN);
        }
        self.looked.vacant = kept;
        self.looked.by = Some(Arc::clone(set));
        (vacant, unknown)
    }

    /// What came of the question about the design of each of `open` that an architect has yet to read.
    fn designs_of(
        &self,
        open: &[Open],
        vacant: &HashMap<ChangeName, Reviews>,
    ) -> HashMap<ChangeName, Design> {
        let read = open.iter().filter(|one| {
            vacant.get(&one.change).is_some_and(|reviews| {
                reviews.calling == Calling::Reviews
                    && reviews.vacant.iter().any(Vacant::is_architects)
            })
        });
        read.filter_map(|one| {
            let pr = one.change.pull_request()?;
            let head = &self.looked.live.get(&one.change)?.sha;
            let design = match self.board.gave_up(pr) {
                true => Design::Unasked,
                false => self.designs.design(&one.task, pr, head),
            };
            Some((one.change.clone(), design))
        })
        .collect()
    }

    /// The sessions of the members that wrote a part of `open`, or that its rows name, beside its author.
    fn helpers(&self, open: &Open, roster: &Roster) -> BTreeSet<String> {
        let mut helpers = open.wrote.clone();
        if open.rows.is_empty() {
            return helpers;
        }
        let plan = match self.store.reading().plan(&open.task) {
            Ok(plan) => plan,
            Err(error) => {
                tracing::warn!(task = %open.task, %error, "co_watch::calls: a plan did not read");
                return helpers;
            }
        };
        let workers = plan.workers_on(&open.rows, roster);
        helpers.extend(workers.map(|member| member.session.clone()));
        helpers
    }

    /// Who can fill `vacant`; `busy` read another seat of the request.
    fn sitters(
        &self,
        round: &Round<'_>,
        vacant: &Vacant,
        busy: &BTreeSet<String>,
    ) -> Sitters {
        let seating = round
            .members
            .roster
            .seating(&self.sends.settings.now().limits);
        let takers = seating.takers(&round.open.repo, &vacant.group);
        let able: BTreeSet<String> = takers
            .filter(|session| round.may_fill(session, vacant))
            .map(str::to_owned)
            .collect();
        let reviews = round.calling == Calling::Reviews;
        let wrote = able
            .iter()
            .filter(|session| reviews && round.wrote(session));
        let wrote = wrote.cloned().collect();
        let rests = |session: &&String| {
            let state = round.state(session);
            let at_rest = state.is_some_and(|state| {
                !matches!(state, Presence::Working | Presence::Stuck | Presence::Off)
            });
            at_rest && !busy.contains(*session)
        };
        let works = |session: &&String| {
            let state = round.state(session);
            state
                .is_some_and(|state| matches!(state, Presence::Working | Presence::Stuck))
                && !busy.contains(*session)
        };
        let here = |session: &String| {
            round
                .state(session)
                .is_some_and(|state| state != Presence::Off)
        };
        Sitters {
            free: able.iter().filter(rests).cloned().collect(),
            working: able.iter().filter(works).cloned().collect(),
            nobody: !able.iter().any(here),
            able,
            wrote,
        }
    }

    /// Who gets the ask for `vacant` without a take.
    fn given(
        &self,
        round: &Round<'_>,
        vacant: &Vacant,
        sitters: &Sitters,
    ) -> Option<Given> {
        if let Some(by) = &vacant.bound
            && sitters.able.contains(by)
            && !round.off(by)
        {
            let to = by.clone();
            return Some(Given { to, alone: true });
        }
        let last = vacant
            .last
            .as_ref()
            .map(|last| &last.by)
            .or(vacant.knows.as_ref());
        if let Some(to) = last.filter(|to| sitters.free.contains(*to)) {
            let to = to.clone();
            return Some(Given { to, alone: false });
        }
        (vacant.is_leads() && sitters.nobody).then(|| Given {
            to: round
                .open
                .lead
                .clone()
                .unwrap_or_else(|| MANAGER.to_owned()),
            alone: true,
        })
    }

    /// What the open ask of `reader` for the seat `vacant` says; none where no such ask lies with them.
    fn asked(
        &self,
        round: &Round<'_>,
        (vacant, reader): (&Vacant, &str),
    ) -> Option<String> {
        // No verdict ends the call for a design.
        let names = match round.calling {
            Calling::Design => Vec::new(),
            Calling::Reviews | Calling::Nothing => round.open.names(),
        };
        let action = round.action(vacant, reader);
        self.sends.room.read(|mailroom| {
            let sent = mailroom.called(reader, Some(&action), &names)?;
            Some(sent.text.clone())
        })
    }

    /// How the seat `vacant` stands from `now` on, `last` being its call so far. `busy` read another seat of the request.
    fn seat(
        &mut self,
        round: &Round<'_>,
        vacant: &Vacant,
        (last, busy): (Option<&Call>, &BTreeSet<String>),
        now: Timestamp,
    ) -> Seated {
        let (pr, group) = (&round.open.change, &vacant.group);
        let (gave, since) = self.board.left(pr, group).unwrap_or_default();
        let given_back = last
            .filter(|last| last.to.as_ref().is_some_and(|to| gave.contains(to)))
            .zip(since)
            .map(|(last, since)| last.given_back(since));
        let last = given_back.as_ref().or(last);
        let (mut left, pushed): (BTreeMap<_, _>, BTreeMap<_, _>) = last
            .map(|last| last.left.clone())
            .unwrap_or_default()
            .into_iter()
            .partition(|(_, sha)| sha == round.sha);
        left.extend(gave.into_iter().map(|member| (member, round.sha.clone())));
        let sitters = self.sitters(round, vacant, busy);
        let given = self.given(round, vacant, &sitters);
        let alone = given.as_ref().is_some_and(|given| given.alone);
        let words = Words::of(round, vacant, alone);
        let next = SignedDuration::from(round.times.next);
        // Who read it before knows its design, and a seat that was called already stays so.
        let waits = *round.design == Design::Waits
            && last.is_none()
            && vacant.last.is_none()
            && vacant.is_architects();
        let ask =
            |to: &str| words.ask(vacant.last.as_ref().is_some_and(|last| last.by == to));
        let reading = self.reading(round, (vacant, last), &ask);
        let mut late = last.map(|last| last.late.clone()).unwrap_or_default();
        let had = reading.as_ref().and_then(|reading| reading.call.to.clone());
        let passed = had.iter().chain(&late).chain(left.keys());
        let passed: BTreeSet<String> = passed.cloned().collect();
        let (mut tells, mut assigned, mut opens) = (Vec::new(), None, None);
        let mut call = Call {
            group: group.clone(),
            to: None,
            at: now.into(),
            text: String::new(),
            nobody: false,
            draft: round.calling == Calling::Design,
            longer: false,
            heard: BTreeSet::new(),
            rode: BTreeSet::new(),
            asked: None,
            late: BTreeSet::new(),
            left: BTreeMap::new(),
            lonely: None,
        };
        let owed = |to: &str, text: &str| {
            let ask = Tell::owed(round.calls(vacant, to), text, Wake::Now);
            ask.answered_by(&words.acts)
        };
        if let Some(reading) = reading
            .filter(|reading| self.reads_on(round, &reading.call, given.as_ref(), now))
        {
            call = reading.call;
            assigned = reading.assigned;
            if let Some(to) = call.to.as_ref().filter(|_| reading.unsent) {
                tells.push(owed(to, &call.text));
            }
        } else if let Some(to) = given
            .filter(|given| !waits && (given.alone || last.is_none()))
            .map(|given| given.to)
            .or_else(|| {
                let opened = self.opened(round, vacant, &sitters, &passed);
                opened.filter(|_| !waits)
            })
        {
            // Any other open seat is only taken.
            late.extend(had);
            // The pass may have looked for minutes: a conversation that began meanwhile is older than the seat.
            call.at = self.sends.clock.now().into();
            let action = round.action(vacant, &to);
            // Whose chat is kept, or goes to another review, would hear nothing of it.
            if round.is_opened(vacant, &to) && self.looked.idle.remove(&to) {
                call.text.clone_from(&words.opened);
                opens = Some(Opens {
                    to: to.clone(),
                    action: action.clone(),
                    text: call.text.clone(),
                    acts: words.acts.clone(),
                });
            } else {
                call.text = ask(&to);
                tells.push(owed(&to, &call.text));
            }
            assigned = Some(Assigned {
                at: call.at,
                action,
                session: to.clone(),
                group: group.clone(),
            });
            call.to = Some(to);
        } else if sitters.nobody {
            let told = last.filter(|last| last.nobody);
            call.nobody = true;
            call.text = told.map_or(words.nobody.clone(), |told| told.text.clone());
            call.at = told.map_or(call.at, |told| told.at);
            if told.is_none() {
                let lead = round.open.lead.as_deref().unwrap_or(MANAGER);
                tells.push(Tell::owed(lead, &call.text, Wake::Now));
            }
        } else if waits {
            // Its architect may take it, and nobody hears of it before the answer.
            call.at = self.board.waits_since(pr, group).unwrap_or(call.at);
        } else {
            late.extend(had);
            let lonely = last.and_then(|last| last.lonely.as_ref());
            call.lonely = Some(Lonely::at(lonely, round.sha, now));
            if let Some(open) = last.filter(|last| last.to.is_none() && !last.nobody) {
                call.at = open.at;
                let (heard, asked) = self.board.heard(pr, group);
                call.heard = &open.heard | &heard;
                call.rode.clone_from(&open.rode);
                call.asked = open.asked.max(asked);
            }
            call.heard.retain(|member| !pushed.contains_key(member));
            call.heard.extend(left.keys().cloned());
            // Who went off, left or gave it back is not waited for.
            let may_take = call.heard.union(&call.rode).any(|member| {
                sitters.able.contains(member)
                    && !round.off(member)
                    && !left.contains_key(member)
            });
            let waits = call
                .asked
                .is_some_and(|asked| now < Timestamp::from(asked) + next);
            if !(waits && may_take) {
                // A turn can last for hours, and the seat would wait for its end.
                let rides = sitters.free.is_empty();
                let mut next = if rides {
                    let left = &(&sitters.working - &call.heard) - &call.rode;
                    self.drawn(left, pr, &late, now)
                } else {
                    self.in_order(&sitters.free - &call.heard, vacant, &late)
                };
                next.truncate(self.settings.now().config.routing.calls_at_once.get());
                let wake = if rides { Wake::Ride } else { Wake::Now };
                tells.extend(
                    next.iter()
                        .map(|member| round.calls(vacant, member))
                        .map(|to| Tell::notice(to, &words.offer, wake)),
                );
                if !next.is_empty() {
                    call.asked = Some(now.into());
                }
                self.looked.rung.extend(next.iter().cloned());
                match rides {
                    true => call.rode.extend(next),
                    false => call.heard.extend(next),
                }
            }
            if let Some(asked) = call.asked {
                let then = Timestamp::from(asked) + next;
                if now < then {
                    self.wake(then);
                }
            }
        }
        call.late = late;
        call.left = left;
        let shows = OpenSeat {
            group: group.clone(),
            readers: round.readers(vacant),
            able: sitters.able,
            wrote: sitters.wrote,
            name: call
                .to
                .as_deref()
                .map(|to| round.members.directory.label(to).to_owned()),
            to: call.to.clone(),
            since: call.at,
            text: call.text.clone(),
            longer: call.longer,
            alone,
            heard: call.heard.clone(),
            asked: call.asked,
            left: BTreeSet::new(),
            passed,
            late: call.late.clone(),
            last: vacant.last.as_ref().map(|last| last.by.clone()),
            waits: waits && call.to.is_none() && !call.nobody,
            nobody: call.nobody,
            act: Some(round.open.act(call.draft, vacant.covers)),
            words,
        };
        Seated {
            call,
            shows,
            tells,
            opens,
            assigned,
        }
    }

    /// Those with nothing in hand, by `roster`, where one of the reviews of `vacant` has no reader.
    fn idle(
        &mut self,
        vacant: &HashMap<ChangeName, Reviews>,
        roster: &Roster,
        now: Timestamp,
    ) -> BTreeSet<String> {
        let is_open = |(change, reviews): (&ChangeName, &Reviews)| {
            let shown = self.board.seats(change).unwrap_or_default().seats;
            let is_read = |group: &Group| {
                let mut shown = shown.iter();
                shown.any(|seat| seat.group == *group && seat.to.is_some())
            };
            reviews.calling == Calling::Reviews
                && reviews.vacant.iter().any(|seat| !is_read(&seat.group))
        };
        if !vacant.iter().any(is_open) {
            return BTreeSet::new();
        }
        let idle = self.idle.idle(roster).unwrap_or_else(|error| {
            tracing::warn!(%error, "who has nothing in hand does not read: the open reviews are only offered");
            Idle::default()
        });
        if idle.kept {
            // A person's words keep a chat for a time that nothing rings at the end of.
            self.wake(now + PAUSE);
        }
        idle.free
    }

    /// The free member in whose chat the review of the open seat `vacant` is opened, none of those who `passed` it; none where
    /// nobody has nothing in hand.
    fn opened(
        &self,
        round: &Round<'_>,
        vacant: &Vacant,
        sitters: &Sitters,
        passed: &BTreeSet<String>,
    ) -> Option<String> {
        let idle = sitters.free.iter().filter(|member| {
            self.looked.idle.contains(*member)
                && !passed.contains(*member)
                && !round.have.reads(member)
                && round.is_opened(vacant, member)
        });
        let idle = self.in_order(idle.cloned().collect(), vacant, &BTreeSet::new());
        idle.into_iter().next()
    }

    /// `members`, who are at work, in the order in which they hear at `now` of an open seat of `pr`: those who are not
    /// `late`, those who heard of no other in this pass, then as the draw has it.
    fn drawn(
        &self,
        members: BTreeSet<String>,
        pr: &ChangeName,
        late: &BTreeSet<String>,
        now: Timestamp,
    ) -> Vec<String> {
        let mut members: Vec<String> = members.into_iter().collect();
        members.sort_by_cached_key(|member| {
            let mut draw = DefaultHasher::new();
            (self.seed, now, pr, member).hash(&mut draw);
            (
                late.contains(member),
                self.looked.rung.contains(member),
                draw.finish(),
            )
        });
        members
    }

    /// `members`, who are free, in the order in which they hear of the open seat `vacant`: those who are not `late`, those who heard
    /// of no other in this pass, who judged the request before, the last one first, then by how long their
    /// conversations are, one not known last.
    fn in_order(
        &self,
        members: BTreeSet<String>,
        vacant: &Vacant,
        late: &BTreeSet<String>,
    ) -> Vec<String> {
        let mut members: Vec<String> = members.into_iter().collect();
        if members.len() < 2 {
            return members;
        }
        let all: BTreeSet<&str> = members.iter().map(String::as_str).collect();
        let sizes = self.sizes.sizes(&all);
        members.sort_by_cached_key(|member| {
            let judged = vacant.judges.iter().position(|judge| judge == member);
            (
                late.contains(member),
                self.looked.rung.contains(member),
                judged.unwrap_or(usize::MAX),
                sizes.get(member).copied().unwrap_or(u64::MAX),
            )
        });
        members
    }

    /// Who has the seat `vacant` by the staff log, while they can fill it; `last` is its call so far, and `says` what an ask of a
    /// member says.
    fn reading(
        &self,
        round: &Round<'_>,
        (vacant, last): (&Vacant, Option<&Call>),
        says: &dyn Fn(&str) -> String,
    ) -> Option<Reading> {
        let (pr, group) = (&round.open.change, &vacant.group);
        let action = |to: &str| round.action(vacant, to);
        let of = SeatOf::act(&round.open.act(round.calling == Calling::Design, None))?;
        let has = round.have.seat(&of, group)?;
        let to = &has.session;
        let sits = to == MANAGER || round.readers(vacant).contains(to);
        if !sits || round.off(to) {
            return None;
        }
        // One that took it since the last pass stands on the board alone.
        let known = self.board.reads(pr, group, to).or_else(|| {
            let last = last.filter(|last| last.to.as_ref() == Some(to))?;
            Some((last.text.clone(), last.longer))
        });
        let known = known.or_else(|| Some((self.asked(round, (vacant, to))?, false)));
        let unsent = known.is_none();
        let (text, longer) = known.unwrap_or_else(|| (says(to), false));
        let assigned = (action(to) != has.action).then(|| Assigned {
            at: has.took,
            action: action(to),
            session: to.clone(),
            group: group.clone(),
        });
        Some(Reading {
            call: Call {
                group: group.clone(),
                draft: round.calling == Calling::Design,
                longer,
                to: Some(to.clone()),
                at: has.since,
                text,
                nobody: false,
                heard: BTreeSet::new(),
                rode: BTreeSet::new(),
                asked: None,
                late: BTreeSet::new(),
                left: BTreeMap::new(),
                lonely: None,
            },
            unsent,
            assigned,
        })
    }

    /// Whether `call` keeps its reader at `now`: for [`Waits::seat`], also once its ask is closed, so that who said "taken" reads
    /// on. One who alone can fill the seat, as `given` says, keeps it for good.
    fn reads_on(
        &mut self,
        round: &Round<'_>,
        call: &Call,
        given: Option<&Given>,
        now: Timestamp,
    ) -> bool {
        // A design takes as long as it takes: whoever writes it gives it back, or goes off.
        let is_bound = |given: &Given| given.alone && call.to.as_ref() == Some(&given.to);
        if call.draft || given.is_some_and(is_bound) {
            return true;
        }
        let seat = SignedDuration::from(round.times.seat);
        let until = Timestamp::from(call.at) + if call.longer { seat * 2 } else { seat };
        if now < until {
            self.wake(until);
        }
        now < until
    }
}

impl<G: GitHub + Send + Sync + 'static, A: Attendance> Calls<G, A> {
    /// Those of `open` whose reader the logs name no more, though their task said nothing of it as they were read: a verdict came
    /// since, which the next pass counts.
    fn moved(
        &self,
        open: &[Open],
        have: &Assignments,
    ) -> Result<BTreeSet<ChangeName>, Refusal> {
        let ended = |one: &&Open| {
            let seats = self.board.seats(&one.change).unwrap_or_default().seats;
            seats.iter().any(|seat| {
                let of = seat.act.as_ref().and_then(SeatOf::act);
                let has = of.and_then(|of| have.seat(&of, &seat.group));
                seat.to.is_some() && has.is_none()
            })
        };
        let ended: Vec<&Open> = open.iter().filter(ended).collect();
        self.staff.read(|index, _| {
            let moved = ended.into_iter().filter(|one| {
                let task = index.tasks().find(|task| task.id == one.task);
                task.is_none_or(|task| task.events.len() != one.events)
            });
            moved.map(|one| one.change.clone()).collect()
        })
    }

    /// The releases of the seats that members `have` and that this pass gives them no more by `calls` on `open`. None of
    /// `unjudged`, of which it told nothing.
    fn released(
        have: &Assignments,
        (open, calls): (&[Open], &BTreeMap<String, Vec<Call>>),
        unjudged: &BTreeSet<SeatOf>,
        now: Timestamp,
    ) -> Vec<Change> {
        let mut released = Vec::new();
        for has in have.iter() {
            let Some((of, group)) = SeatOf::act(&has.action.act).zip(has.group.as_ref())
            else {
                continue;
            };
            if unjudged.contains(&of) {
                continue;
            }
            let one = open
                .iter()
                .find(|one| one.seats_of().any(|seat| seat == of));
            let calls = one.and_then(|one| calls.get(&one.change.to_string()));
            // Whoever wrote a design keeps its seat until its request is over, linked or not: once it is ready nobody is called to
            // write it.
            let is_written =
                || !calls.is_some_and(|calls| calls.iter().any(|call| call.draft));
            let writes = matches!(of, SeatOf::Design(_))
                && one.is_some_and(|one| one.is_by(&has.session) || is_written());
            if writes {
                continue;
            }
            let call = calls
                .into_iter()
                .flatten()
                .find(|call| call.group == *group);
            // Whoever else has it now took its place in the log.
            if call.is_some_and(|call| call.to.is_some()) {
                continue;
            }
            let late = call.is_some_and(|call| call.late.contains(&has.session));
            let why = match late {
                true => Why::Late,
                false => Why::TakenBack,
            };
            released.extend(has.released(now.into(), why).map(Change::from));
        }
        released
    }
}

impl<G: GitHub + Send + Sync + 'static, A: Attendance> Duty for Calls<G, A> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = CALLS;
    const EVERY: Duration = EVERY;
    const PAUSE: Duration = PAUSE;
    /// It reads the seats that the others wait for.
    const WAITS: bool = false;
    type Told = CallsTold;
    type Error = PassError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.looked.next
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(self.news.wakes()))
    }

    fn pass(
        &mut self,
        told: &mut CallsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        // The log may still open, and the staff answers meanwhile: neither is read inside the other.
        let ids = self.staff.read(|index, _| index.ids())?;
        let questions = self
            .sends
            .room
            .read(|mailroom| mailroom.questions().of(&ids));
        let members = self.staff.members()?;
        let set = self.settings.now();
        let times = self.board.times();
        let (mut open, mut shut) = self.staff.read(|index, roster| {
            Open::all(
                (index, &roster.gone(&set.limits), now),
                &set,
                &questions,
                &self.looked,
            )
        })?;
        let mut called = self.sends.room.read(Mailroom::asked_verdicts);
        for one in &mut open {
            let names = one.names();
            let roles = names.iter().filter_map(|name| called.remove(name));
            one.called = roles.flatten().collect();
        }
        open.retain(|open| {
            let room = &self.sends.room;
            let pr = open.change.pull_request();
            let hold = pr.and_then(|pr| room.review_hold(&members.directory, pr));
            let Some(hold) = hold else {
                return true;
            };
            shut.add(&open.change, open.number, Shut::Held(Box::new(hold)));
            false
        });
        open.iter_mut().for_each(|one| self.weigh(one));
        told.follow(&open);
        self.looked.next = None;
        self.looked.rung.clear();
        self.look(&open, now);
        let (vacant, unknown) = self.stand(&open, &set, now);

        let chats = Exchanges::chats(&set, &members.roster).unwrap_or_else(|error| {
            tracing::warn!(%error, "whose chats go on in the conversation of a review does not read");
            BTreeSet::new()
        });
        let stop = members.roster.hold.clone();
        let mut rows = None;
        let (mut calls, mut shown, mut tells) =
            (BTreeMap::new(), BTreeMap::new(), Vec::new());
        // A stop of the work sends no call and takes none back: its end lets them go.
        let stopped = |one: &Open| {
            stop.as_ref().is_some_and(|hold| {
                hold.stops_reviews(&one.task, &one.rows, one.outside.is_some())
            })
        };
        let due = open.iter().filter(|one| {
            let (live, calls) = (
                self.looked.live.get(&one.change),
                told.0.get(&one.change.to_string()),
            );
            live.zip(calls).is_some_and(|(live, calls)| {
                calls
                    .iter()
                    .any(|call| call.asks_lead(&live.sha, now, times.alone))
            }) && !stopped(one)
        });
        let due: Vec<&ChangeName> = due.map(|one| &one.change).collect();
        let designs = self.designs_of(&open, &vacant);
        self.looked.idle = self.idle(&vacant, &members.roster, now);
        // GitHub may take its time, and every take waits for the turn.
        let checked = self.checked(&due, now);
        // No seat is taken between the look at who has which and what the board shows.
        let board = self.board.clone();
        let turn = board.turn();
        let have = self.staff.seats(&set)?;
        let moved = self.moved(&open, &have)?;
        // What the staff log hears of this pass, and the seats that it judged nothing of.
        let (mut lines, mut unjudged) = (Vec::new(), BTreeSet::new());
        let mut opens: Vec<Opens> = Vec::new();
        // What the asks say that stay out.
        let mut stand = BTreeSet::new();
        for one in &open {
            let url = one.change.to_string();
            let before = told.0.get(&url).cloned().unwrap_or_default();
            let stopped = stopped(one);
            if stopped || unknown.contains(&url) || moved.contains(&one.change) {
                unjudged.extend(one.seats_of());
                stand.extend(before.iter().flat_map(Call::asks).cloned());
                if let Some(mut followed) = self.board.seats(&one.change) {
                    stand.extend(followed.seats.iter().map(|seat| seat.text.clone()));
                    if stopped {
                        followed.seats.iter_mut().for_each(|seat| seat.able.clear());
                    }
                    shown.insert(one.change.clone(), followed);
                }
                let why = match stopped {
                    true => Some(Shut::Stopped),
                    false => (!shown.contains_key(&one.change)).then_some(Shut::Unread),
                };
                if let Some(why) = why {
                    shut.add(&one.change, one.number, why);
                }
                calls.insert(url, before);
                continue;
            }
            let Some(&Reviews {
                calling,
                vacant: ref seats,
                ref given,
                ref changes,
                ref sides,
                ref brief,
            }) = vacant.get(&one.change)
            else {
                let live = self.looked.live.get(&one.change);
                let why = live.map_or(Shut::Unread, |live| match live.stage {
                    Stage::Draft => Shut::Draft,
                    Stage::Over => Shut::Over,
                    Stage::Ready => Shut::Unread,
                });
                shut.add(&one.change, one.number, why);
                continue;
            };
            if seats.is_empty() {
                let followed = Followed {
                    number: one.number,
                    task: one.task.clone(),
                    author: one.author.clone(),
                    seats: Vec::new(),
                    given: given.clone(),
                    changes: changes.clone(),
                };
                shown.insert(one.change.clone(), followed);
                continue;
            }
            let live = self.looked.live.get(&one.change);
            let told = live.map(|live| (live.sha.clone(), live.ours));
            let Some((sha, ours)) = told else {
                continue;
            };
            let rows = match &mut rows {
                Some(rows) => rows,
                none => none.insert(self.attendance.rows()?),
            };
            let draft = calling == Calling::Design;
            let round = Round {
                open: one,
                sha: &sha,
                calling,
                ours,
                members: &members,
                rows,
                sides,
                brief,
                design: designs.get(&one.change).unwrap_or(&Design::Unasked),
                helpers: self.helpers(one, &members.roster),
                chats: &chats,
                have: &have,
                times: &times,
            };
            let (mut out, mut seen): (Vec<Call>, Vec<OpenSeat>) =
                (Vec::new(), Vec::new());
            for seat in seats {
                let last = before.iter().find(|call| {
                    call.group == seat.group && call.draft == draft && !seat.ended(call)
                });
                let busy: BTreeSet<String> =
                    out.iter().filter_map(|call| call.to.clone()).collect();
                let seated = self.seat(&round, seat, (last, &busy), now);
                if !seated.shows.waits {
                    out.push(seated.call);
                }
                seen.push(seated.shows);
                tells.extend(seated.tells);
                opens.extend(seated.opens);
                lines.extend(seated.assigned.map(Change::from));
            }
            if let ([call], [seat]) = (out.as_mut_slice(), seen.as_slice())
                && changes.is_empty()
                && !draft
            {
                tells.extend(self.lonely(&round, call, (seat, &checked), now));
            }
            stand.extend(out.iter().flat_map(Call::asks).cloned());
            shown.insert(
                one.change.clone(),
                Followed {
                    number: one.number,
                    task: one.task.clone(),
                    author: one.author.clone(),
                    seats: seen,
                    given: given.clone(),
                    changes: changes.clone(),
                },
            );
            calls.insert(url, out);
        }
        lines.extend(Self::released(&have, (&open, &calls), &unjudged, now));
        let writes = |write: &mut Write<'_>| write.add_rows(&lines, "seats");
        if !lines.is_empty() {
            self.store.write(writes)?;
        }
        // The log has the seat before its ask: a pass sends one that a stop kept back.
        for Opens {
            to,
            action,
            text,
            acts,
        } in &opens
        {
            self.sends.ask_read(to, Some(action), text, acts)?;
        }
        if !opens.is_empty() {
            self.exchange.ring();
        }
        // A seat taken since the last pass stands on the board alone.
        let mut asks = self.board.asks();
        asks.extend(told.0.values().flatten().flat_map(Call::asks).cloned());
        for text in asks.difference(&stand).filter(|text| !text.is_empty()) {
            self.sends.take_back(text)?;
        }
        told.0 = calls;
        let draft = |one: &&Open| {
            self.looked
                .live
                .get(&one.change)
                .is_some_and(|live| live.stage == Stage::Draft)
        };
        let drafts = open.iter().filter(draft).filter_map(|one| {
            Some((one.change.pull_request()?.clone(), one.author.clone()))
        });
        self.board.shuts(shut);
        let passed_on = self.board.show(shown, drafts.collect());
        drop(turn);
        if passed_on {
            self.sends.room.moved(Part::Seats);
        }
        Ok(tells)
    }
}

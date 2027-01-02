//! A task: its log of events, its turns and who moves next.

mod ahead;
mod answered;
mod back;
mod by_change;
mod clock;
mod covers;
mod elsewhere;
mod file;
mod judge;
mod judged;
mod last_look;
mod leaving;
mod left;
mod linked_request;
mod missing;
mod named;
mod needed;
pub mod owed;
mod owners;
mod passed;
mod pins;
mod read;
mod recall;
mod row_ends;
mod shape;
mod status;
mod tried;
mod turn;
mod voice;

use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    slice,
    str::FromStr,
    sync::Arc,
};

use crate::{
    Plan,
    Row,
    action::{
        Act,
        Action,
    },
    roster::Absent,
    steps::Mark,
};
use co_core::{
    At,
    Blocker,
    Body,
    ChangeId,
    ChangeName,
    ChangeOpened,
    Chatted,
    Critical,
    Designs,
    Event,
    Group,
    Left,
    MANAGER,
    Minute,
    NamesChange,
    NoteId,
    Orbit,
    OwedEnd,
    OwedEnded,
    OwedItem,
    PointAnswered,
    PointId,
    PrHelped,
    PrLook,
    PrSettled,
    PrState,
    PullRequestRef,
    PushCounts,
    QuestionId,
    Raised,
    Refusal,
    Refuses,
    ReleaseRef,
    ReplyBegun,
    Repo,
    Resolved,
    RoleKey,
    Route,
    RouteName,
    Routing,
    RowsDesigned,
    RunRef,
    ScopePlaces,
    Sha,
    Shows,
    Subject,
    TEAM_LEAD,
    TaskId,
    Told,
    Verdict,
    VersionTried,
    WATCHER,
    WordAnswered,
    WordId,
    company::{
        OWNER,
        OWNER_WORD,
        PROGRAM_REPOSITORY,
        REPOSITORY,
    },
};
use indexmap::IndexMap;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::roster::{
    Roster,
    Session,
};

pub use ahead::Ahead;
pub use back::BackFiles;
pub use by_change::ByChange;
pub use clock::{
    Beside,
    Clock,
    Ended,
    Goes,
    Helped,
    Stretch,
    Turned,
    Work,
};
pub use co_github::{
    Carries,
    CarryError,
    MergeState,
    NoCarry,
};
pub use covers::{
    Instead,
    Lacks,
    Uncovered,
    WordAsked,
};
pub use file::TaskFile;
pub use judge::{
    Approvals,
    FilesAt,
    Judge,
    KeptFiles,
    MergedAlready,
    NoReviews,
    Pin,
    Proven,
    Said,
    UnfitError,
};
pub(crate) use judged::Judged;
use last_look::RowLook;
pub use last_look::{
    EndedLook,
    Later,
};
pub use left::{
    LeftBy,
    MergedFinding,
    MergedReview,
};
pub use linked_request::{
    LinkedRequest,
    Of,
    RequestKind,
};
pub use missing::{
    ChangedPaths,
    MissingError,
    OwnChecks,
};
pub use named::Named;
pub use needed::{
    ByThread,
    Facts,
    FactsAt,
    Needed,
    Needs,
    TellsTurns,
};
pub use owners::{
    Merger,
    Merges,
    Moves,
    Owners,
};
pub use passed::PassedFiles;
pub use read::{
    Listing,
    LoadError,
    LogFile,
    Tasks,
};
pub use recall::{
    Look,
    Recall,
};
pub use row_ends::{
    EndedRow,
    RowEnd,
    RowEnds,
};
pub use shape::ShapeTold;
pub use turn::{
    Asking,
    Asks,
    Ballots,
    Cast,
    Earlier,
    Entry,
    HandedOver,
    Handover,
    OpenFinding,
    ROUND,
    Round,
    SINCE_LINKS,
    SINCE_SHARE,
    Seat,
    Seated,
    SinceSize,
    TAKE_BACK,
    Turn,
    Turns,
};
pub use voice::Voice;

/// What the closing note of a task begins with that stopped before its work was done: its close asks nobody what they learned.
pub const STOPPED: &str = "stopped:";

/// A task's step in the company's flow (docs/flow.md).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub enum Step {
    /// Its intake.
    Intake,
    /// Its triage.
    Triage,
    /// Its discovery.
    Discovery,
    /// Its clarifications.
    Clarification,
    /// Its plan.
    Planning,
    /// Its execution.
    Execution,
    /// Its knowledge step.
    Knowledge,
    /// What its members learned.
    Learning,
    /// Done.
    Done,
}

/// Whether a task may be told of in a chat with people outside this tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Telling {
    /// It may.
    Released,
    /// It may not, its pull requests least of all.
    KeptBack,
}

impl fmt::Display for Telling {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Telling::Released => "released",
            Telling::KeptBack => "kept back",
        })
    }
}

/// The steps of a direct route: triage straight to execution.
const DIRECT: [Step; 6] = [
    Step::Intake,
    Step::Triage,
    Step::Execution,
    Step::Knowledge,
    Step::Learning,
    Step::Done,
];

/// The steps of a task with no route yet.
const UNROUTED: [Step; 2] = [Step::Intake, Step::Triage];

impl Step {
    /// Every step, in the flow's order.
    pub const ALL: [Step; 9] = [
        Step::Intake,
        Step::Triage,
        Step::Discovery,
        Step::Clarification,
        Step::Planning,
        Step::Execution,
        Step::Knowledge,
        Step::Learning,
        Step::Done,
    ];

    /// The step as a `step` event names it.
    pub fn name(self) -> &'static str {
        match self {
            Step::Intake => "intake",
            Step::Triage => "triage",
            Step::Discovery => "discovery",
            Step::Clarification => "clarification",
            Step::Planning => "planning",
            Step::Execution => "execution",
            Step::Knowledge => "knowledge",
            Step::Learning => "learning",
            Step::Done => "done",
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A text that names no step.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("no step {0:?}")]
pub struct StepError(String);

impl FromStr for Step {
    type Err = StepError;

    fn from_str(text: &str) -> Result<Step, StepError> {
        Step::ALL
            .into_iter()
            .find(|step| step.name() == text)
            .ok_or_else(|| StepError(text.to_owned()))
    }
}

co_core::as_text!(Step);

/// A step the task took: when, by which session, to which step, and the note it was taken with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stepped {
    /// When.
    pub at: At,
    /// The session that took it.
    pub session: String,
    /// The step.
    pub step: Step,
    /// Its note.
    pub note: String,
}

/// An event of one kind as its line recorded it: when, by which session, and its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded<B> {
    /// When.
    pub at: At,
    /// The session that wrote it.
    pub session: String,
    /// What it records.
    pub body: B,
}

impl<B: Clone> Recorded<B> {
    fn of(event: &Event, body: &B) -> Recorded<B> {
        Recorded {
            at: event.at,
            session: event.session.clone(),
            body: body.clone(),
        }
    }
}

/// A verdict as its event recorded it: when, by which session, and the verdict.
#[derive(Clone, Copy, Debug)]
pub struct Given<'t> {
    /// When.
    pub at: At,
    /// The session that gave it.
    pub session: &'t str,
    /// The verdict.
    pub body: &'t Verdict,
}

/// A log that folds to no task.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TaskError {
    /// The log does not open with the task's creation.
    #[error("the first event must be `created`")]
    Uncreated,
    /// A `step` event names no step.
    #[error("event {number}: {source}")]
    Step {
        /// The event's number in the log, from 1.
        number: usize,
        /// Why.
        source: StepError,
    },
}

impl Refuses for TaskError {}

/// Where a task stands, and since when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    /// Its orbit.
    pub orbit: Orbit,
    /// When it was last placed there.
    pub since: At,
}

/// A member's take of a plan row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Take {
    /// When.
    pub at: At,
    /// The taker's name.
    pub name: String,
    /// The repos it recorded.
    pub repos: Vec<Repo>,
}

/// How far a member came with a plan row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// When it was written.
    pub at: At,
    /// The id of the member who wrote it.
    pub by: String,
    /// The text.
    pub text: String,
}

/// The owner's pause of a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pause {
    /// Since when.
    pub since: At,
    /// The owner's word that began it.
    pub word: WordId,
}

/// The owner's cancel of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled {
    /// Since when.
    pub at: At,
    /// The owner's word that said so.
    pub word: WordId,
}

/// What is told of an importance's tag on a pull request beside the importance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagNote {
    /// It is there for what the change holds.
    Holds(ScopePlaces),
    /// It was taken back.
    TakenBack {
        /// The session that did.
        by: String,
        /// Why, in its words.
        why: String,
        /// The places it was there for.
        places: ScopePlaces,
    },
}

/// The repositories that an event names, as it holds them; a text that names none is passed over, so the rest of the log
/// still reads.
fn named(repos: &[String]) -> impl Iterator<Item = Repo> {
    repos.iter().filter_map(|repo| repo.parse().ok())
}

/// What a task's log folds to: its title and repos, who holds which role in it and the repos each works in, the PRs
/// it links and their state, the verdicts and blockers recorded on it, and every event in order. Each map keeps the
/// order its keys were first written in, as the log has them.
#[derive(Clone, Debug, Default)]
pub struct Task {
    /// Its id, `T-0001`.
    pub id: String,
    /// Its title.
    pub title: String,
    /// The repos it works in.
    pub repos: Vec<Repo>,
    /// Each member's role, by session.
    pub members: IndexMap<String, String>,
    /// Each member's name, by session; empty for none.
    pub names: IndexMap<String, String>,
    /// The repos each member works in, when its assignment or take names them; a member with none works in every
    /// repo.
    pub scopes: IndexMap<String, Vec<Repo>>,
    /// Each plan row's last take, by row id.
    pub row_takes: IndexMap<String, Take>,
    /// What was found of each plan row once its work was merged, by row id.
    pub row_looks: BTreeMap<String, RowLook>,
    /// The merged requests that each plan row last ended with, by row id.
    pub ended_with: BTreeMap<String, BTreeSet<ChangeName>>,
    /// What an agent answered about the design of plan rows, the oldest first.
    pub shapes: Vec<ShapeTold>,
    /// What each row answered last to each point of the owner, by the row's id.
    pub points: BTreeMap<String, BTreeMap<PointId, PointAnswered>>,
    /// What the builder of a plan row said is still to come there after its merges, by row id.
    pub later: BTreeMap<String, Later>,
    /// The newest summary of each plan row, by row id: what its member wrote as one, or said as it let the row go.
    pub summaries: BTreeMap<String, Summary>,
    /// The newest summary of each other action, such as a review.
    pub action_summaries: BTreeMap<Action, Summary>,
    /// How far its member came with each plan row it last let go, by row id.
    pub row_lefts: IndexMap<String, Left>,
    /// Each member that ever took a plan row, by row id: one that gave it back stays.
    pub row_holders: BTreeMap<String, BTreeSet<String>>,
    /// The member each joined Claude session runs as, by that session.
    pub aliases: IndexMap<String, String>,
    /// Each bound peer reviewer, with the author whose PRs it reviews.
    pub binds: IndexMap<String, String>,
    /// The commit of the owner's material it is pinned to.
    pub pin: Option<Sha>,
    /// Closed only by the manager's `co step <id> done --note "finished: …"`; nothing automatic moves it past
    /// execution.
    pub standing: bool,
    /// Its route, once triaged.
    pub route: Option<Route>,
    /// The note of its route.
    pub route_note: String,
    /// Each step it took, its intake at its creation first.
    pub steps: Vec<Stepped>,
    /// The members its close left owing their answer on what they learned, by session, as its last `learned-owed`
    /// record names them; none before one, and again once it steps anywhere but done.
    pub learned_owed: Option<Vec<String>>,
    /// Each member that said what it learned, by session, with the notes it named.
    pub learned: BTreeMap<String, BTreeSet<NoteId>>,
    /// Each numbered change that a member opened.
    pub changes: BTreeMap<ChangeId, ChangeOpened>,
    /// The number of each pull request that shows a numbered change.
    pub shown: BTreeMap<PullRequestRef, ChangeId>,
    /// Each linked PR and each numbered change, with the member that linked or opened it.
    pub prs: ByChange<String>,
    /// The members that wrote a part of a linked or joined PR and let another go on with it, or let go of a row it carries.
    pub wrote: ByChange<BTreeSet<String>>,
    /// The members that wrote a part of a linked or joined PR by a row of another task, as those that were read with this one
    /// tell it: no log of its own does.
    pub written_elsewhere: BTreeMap<ChangeName, BTreeSet<String>>,
    /// Each PR someone outside the company opened that the task links or a review row of its plan names, with the
    /// opener's GitHub login: no member self-reviews it.
    pub outside: ByChange<String>,
    /// Those of them whose opener GitHub names one of the repository's own people.
    pub coworkers: BTreeSet<PullRequestRef>,
    /// The commit that is still reviewed of each coworker's PR that merged or closed before its review was over.
    pub reviews_owed: BTreeMap<PullRequestRef, Sha>,
    /// The ends of what a coworker was owed, by their request.
    pub owed_ended: BTreeMap<PullRequestRef, BTreeMap<OwedItem, OwedEnd>>,
    /// The comment to a coworker that was begun last on each request, until it is known whether it is there.
    pub replies: BTreeMap<PullRequestRef, Recorded<ReplyBegun>>,
    /// The newest answer of a reviewer to each word of a coworker, by their request.
    pub word_answers: BTreeMap<PullRequestRef, BTreeMap<OwedItem, String>>,
    /// What each linked or joined PR is of, work or design, and the plan rows it is for, in the order they were named.
    pub requests: ByChange<LinkedRequest>,
    /// The merged design that each row came from which one split off a larger row, by the row's id.
    pub designed: IndexMap<String, RowsDesigned>,
    /// The merged design that left each row one piece, by the row's id.
    pub left_whole: IndexMap<String, RowsDesigned>,
    /// Each PR that a change of its rows went into, with when and by whom each row's did.
    pub joins: ByChange<IndexMap<String, Mark>>,
    /// The push whose verdicts at one commit count on each linked PR.
    pub pushed: BTreeMap<PullRequestRef, PushCounts>,
    /// How to see each row live, by its id, where its builder said it with a linked PR.
    pub looks: BTreeMap<String, PrLook>,
    /// What members did for linked PRs of others beside a review, in the order told.
    pub helps: Vec<Recorded<PrHelped>>,
    /// Each PR it links or joined that GitHub reported merged or closed and not reopened since, with the event that
    /// recorded it.
    pub settled: ByChange<Recorded<PrSettled>>,
    /// Each release its plan names that GitHub showed as published.
    pub published: BTreeSet<ReleaseRef>,
    /// Each run of the machine's queue its plan names that is over, by its number.
    pub runs_over: BTreeSet<u64>,
    /// Each linked PR's importances it is tagged with, in order: their review groups join its paths'.
    pub tags: ByChange<Vec<String>>,
    /// Each tagged PR's review groups by importance, as routing.toml gave them at the tag: the turn adds those of the
    /// tags standing, since a write records the groups without them.
    pub tagged: ByChange<IndexMap<String, Vec<Group>>>,
    /// What is told of a linked PR's tag beside its importance, by importance.
    pub tag_notes: ByChange<IndexMap<String, TagNote>>,
    /// The files of each linked PR that its merge waits for no lint at, with these lints.
    pub lints_passed: ByChange<PassedFiles>,
    /// The last trial of each linked PR that moves the company to another version of `co`.
    pub versions_tried: ByChange<VersionTried>,
    /// The change whose branch each change went onto.
    pub went_into: ByChange<ChangeName>,
    /// The findings of each merged change that a row of the plan holds.
    pub left_over: ByChange<Vec<Raised>>,
    /// Where in `events` the lines stand that say which findings a row of the plan holds, in order.
    pub held: Vec<usize>,
    /// Where in `events` the verdicts stand, in order.
    pub judged: Vec<usize>,
    /// Where in `events` the notes to the owner stand, in order.
    pub told: Vec<usize>,
    /// Each blocker, by its id.
    pub blockers: IndexMap<String, Recorded<Blocker>>,
    /// Each resolution, by the id of the blocker it resolves.
    pub resolutions: IndexMap<String, Recorded<Resolved>>,
    /// Where its last move placed it, which counts while it is open.
    pub moved: Option<Place>,
    /// Where its last move placed each plan row, by row id; a row that the plan has no more, or as closed, stands there
    /// no longer.
    pub row_places: IndexMap<String, Place>,
    /// The rows the owner cancelled, by their ids.
    pub cancelled: IndexMap<String, Cancelled>,
    /// The owner's pause that stands; none while it goes on.
    pub paused: Option<Pause>,
    /// The last setting of whether its pull requests merge without the owner; none before the first.
    pub without_owner: Option<bool>,
    /// Whether it may be told of in a chat, as somebody said last; none before anybody did, and then it may not.
    pub telling: Option<Telling>,
    /// The messages of a chat that gave it work, in the order it took them, each as it was written last; none for a task that
    /// no chat gave.
    pub chatted: Vec<Chatted>,
    /// The security auditor who kept it back since it was released last.
    pub kept_by: Option<String>,
    /// Every event, in order, shared with the task as it stood before a later write.
    pub events: Vec<Arc<Event>>,
    /// Where in `events` the links, messages and verdicts on each PR or other subject stand, in order.
    pub threads: IndexMap<Subject, Vec<usize>>,
    /// The PRs that are for each plan row, by its id: `requests` from the other side.
    pub row_requests: IndexMap<String, Vec<ChangeName>>,
    /// Where in `events` the takes, the returns and the ends of each plan row stand, by its id, in order.
    pub row_events: IndexMap<String, Vec<usize>>,
    /// The repositories of the PRs it links or holds a verdict on.
    pub pr_repos: BTreeSet<Repo>,
}

/// A note to the owner in a task's log.
#[derive(Clone, Copy, Debug)]
pub struct Note<'t> {
    /// Which event of the log it is, from 0.
    pub line: usize,
    /// When it was written.
    pub at: At,
    /// The session of the member that wrote it.
    pub by: &'t str,
    /// What it says.
    pub told: &'t Told,
}

impl Shows for Task {
    fn number_of(&self, link: &PullRequestRef) -> Option<ChangeId> {
        self.shown.get(link).copied()
    }

    fn link_of_number(&self, number: ChangeId) -> Option<&PullRequestRef> {
        let mut shown = self.shown.iter();
        shown.find(|(_, one)| **one == number).map(|(pr, _)| pr)
    }
}

impl Task {
    /// Whether a coworker opened `change`: somebody outside the staff whom GitHub names one of its repository's own people.
    pub fn is_coworkers(&self, change: &impl NamesChange) -> bool {
        let name = change.name();
        let link = name.pull_request();
        self.outside.contains_key(change)
            && link.is_some_and(|link| self.coworkers.contains(link))
    }

    /// Whether `co` itself opened the task, for the review of a coworker's request that it linked. One that it opened for a
    /// message of a chat is none.
    pub fn is_opened_for_review(&self) -> bool {
        let mut own = self.events.iter().filter(|event| event.session == WATCHER);
        let is_opened = own
            .next()
            .is_some_and(|event| matches!(event.body, Body::Created(_)));
        let links = |event: &Arc<Event>| matches!(&event.body, Body::PrLinked(linked) if !linked.author.is_empty());
        is_opened && self.chatted.is_empty() && own.any(links)
    }

    /// Whether `role` has reviewed `change`, which a coworker opened, so that whoever reviews it for that role reads it again.
    pub fn is_read_again(&self, change: &impl NamesChange, role: &RoleKey) -> bool {
        let thread = self.thread(&change.subject());
        self.is_coworkers(change)
            && thread
                .iter()
                .any(|entry| entry.verdict().is_some() && entry.role() == role)
    }

    /// Whether the log tells how `attempt` of `run` ended.
    pub fn ran(&self, run: &RunRef, attempt: u64) -> bool {
        let tells = |event: &Arc<Event>| matches!(&event.body, Body::Deployed(told) if told.run == *run && told.attempt == attempt);
        self.events.iter().any(tells)
    }

    /// Whether the pull requests of a task merge without the owner before somebody sets it.
    pub const MERGES_WITHOUT_OWNER: bool = true;

    /// Whether `name` is spelt as a task's id and folder are: `T-` and four digits or more.
    pub fn is_id(name: &str) -> bool {
        name.parse::<TaskId>().is_ok()
    }

    /// The task `events` write, the first of them its creation.
    pub fn fold(id: &str, events: Vec<impl Into<Arc<Event>>>) -> Result<Task, TaskError> {
        let events: Vec<Arc<Event>> = events.into_iter().map(Into::into).collect();
        let created = events.first().map(|event| &event.body);
        if !matches!(created, Some(Body::Created(_))) {
            return Err(TaskError::Uncreated);
        }
        let task = Task {
            id: id.to_owned(),
            events: Vec::with_capacity(events.len()),
            ..Task::default()
        };
        task.grown(events)
    }

    /// This task with `events`, the next ones of its log.
    pub(crate) fn grown(mut self, events: Vec<Arc<Event>>) -> Result<Task, TaskError> {
        for event in events {
            let number = self.events.len() + 1;
            self.apply(event)
                .map_err(|source| TaskError::Step { number, source })?;
        }
        Ok(self)
    }

    pub(crate) fn apply(&mut self, mut event: Arc<Event>) -> Result<(), StepError> {
        // Most verdicts of a task name the groups of the one before: they hold them together. An event that another
        // task holds too was given them there.
        if let Some(Event {
            body: Body::Verdict(verdict),
            ..
        }) = Arc::get_mut(&mut event)
            && let Some(before) = self.verdicts().next_back()
            && before.body.required == verdict.required
        {
            verdict.required = Arc::clone(&before.body.required);
        }
        let session = event.session.clone();
        match &event.body {
            Body::Created(created) => {
                self.title.clone_from(&created.title);
                self.repos = named(&created.repos).collect();
                // One opened outside every session waits for its first manager.
                if session != WATCHER {
                    self.members.insert(session.clone(), MANAGER.to_owned());
                }
                self.steps.push(Stepped {
                    at: event.at,
                    session,
                    step: Step::Intake,
                    note: String::new(),
                });
            }
            Body::Assigned(assigned) => {
                let member = assigned.member.clone();
                self.members.insert(member.clone(), assigned.role.clone());
                self.names.insert(member.clone(), assigned.name.clone());
                match &assigned.repo {
                    Some(repo) if !repo.is_empty() => {
                        let scope = named(slice::from_ref(repo)).collect();
                        self.scopes.insert(member.clone(), scope);
                    }
                    _ => {
                        self.scopes.shift_remove(&member);
                    }
                }
                if !assigned.reviews.is_empty() {
                    self.binds.insert(member, assigned.reviews.clone());
                }
            }
            Body::Taken(taken) => {
                let member = taken.member.clone();
                let holders = self
                    .row_holders
                    .entry(Row::id_of(&taken.row).to_owned())
                    .or_default();
                holders.insert(member.clone());
                let repos: Vec<Repo> = named(&taken.repos).collect();
                if self.members.get(&member) == Some(&taken.role) {
                    // A further row of the role it holds widens its repos; a member with no scope already has every
                    // repo.
                    if let Some(scope) = self.scopes.get_mut(&member) {
                        for repo in &repos {
                            if !scope.contains(repo) {
                                scope.push(repo.clone());
                            }
                        }
                    }
                } else {
                    self.members.insert(member.clone(), taken.role.clone());
                    self.names.insert(member.clone(), taken.name.clone());
                    self.scopes.insert(member.clone(), repos.clone());
                    self.binds.shift_remove(&member);
                }
                let take = Take {
                    at: event.at,
                    name: taken.name.clone(),
                    repos,
                };
                self.row_takes
                    .insert(Row::id_of(&taken.row).to_owned(), take);
            }
            Body::Left(left) => {
                let row = Row::id_of(&left.row).to_owned();
                let member = self.member_id(&session).to_owned();
                let handed = left.handed_on.of(&*self);
                let handed =
                    handed.map(|(pr, _)| (pr.first().into_owned(), member.clone()));
                // `co` gives a row back too, so the take names who worked on it, not the session that wrote the line.
                let taker = self.row_takes.get(&row).map(|take| &take.name);
                let took = |member: &&str| self.names.get(*member) == taker;
                let carried = self.requests_of(&row, Of::Any).flat_map(|pr| {
                    let wrote = self.writers(pr).filter(took);
                    wrote.map(|member| (pr.clone(), member.to_owned()))
                });
                let wrote: Vec<(ChangeName, String)> = handed.chain(carried).collect();
                for (pr, member) in wrote {
                    self.wrote.entry(pr).or_default().insert(member);
                }
                self.row_takes.shift_remove(&row);
                // What `co` or another member says of the work is no summary by who did it.
                if self.names.get(&member) == Some(&left.name) {
                    let text = left.summed();
                    if !text.is_empty() {
                        let summary = Summary {
                            at: event.at,
                            by: member,
                            text,
                        };
                        self.summaries.insert(row.clone(), summary);
                    }
                }
                self.row_lefts.insert(row, (**left).clone());
            }
            Body::Unassigned(unassigned) => {
                let member = &unassigned.member;
                self.members.shift_remove(member);
                self.names.shift_remove(member);
                self.scopes.shift_remove(member);
                self.binds.shift_remove(member);
            }
            Body::Joined(joined) => {
                self.aliases.insert(joined.claude_session.clone(), session);
            }
            Body::Routed(routed) => {
                self.route = Some(Route {
                    name: routed.route,
                    answers: routed.answers.clone(),
                    agree: routed.agree.clone(),
                });
                self.route_note.clone_from(&routed.note);
            }
            Body::StepTaken(taken) => {
                let step = taken.step.parse()?;
                if step != Step::Done {
                    self.learned_owed = None;
                }
                self.steps.push(Stepped {
                    at: event.at,
                    session,
                    step,
                    note: taken.note.clone(),
                });
            }
            Body::LearnedOwed(owed) => self.learned_owed = Some(owed.members.clone()),
            Body::Learned(learned) => {
                let member = self.member_id(&session).to_owned();
                self.learned.entry(member).or_default().extend(learned.note);
            }
            Body::ChangeOpened(opened) => {
                let author = self.member_id(&session).to_owned();
                self.prs.insert(opened.change.into(), author);
                if !self.pr_repos.contains(&opened.repo) {
                    self.pr_repos.insert(opened.repo.clone());
                }
                self.changes.insert(opened.change, (**opened).clone());
            }
            Body::ChangeShown(shown) => {
                let (link, number) = (shown.url.clone(), shown.change);
                self.shows(&link, number);
            }
            Body::PrLinked(linked) => {
                let url = linked.url.of(&*self).first().into_owned();
                let author = self.member_id(&session).to_owned();
                if self.prs.insert(url.clone(), author.clone()) != Some(author) {
                    self.request_becomes(&url, LinkedRequest::linked_anew);
                }
                self.links_repo(linked.url.of(&*self).link().cloned().as_ref());
                if !linked.author.is_empty() {
                    self.outside.insert(url.clone(), linked.author.clone());
                }
            }
            Body::PrLook(look) => {
                self.looks.insert(look.row.clone(), (**look).clone());
            }
            Body::PrHelped(helped) => self.helps.push(Recorded::of(&event, helped)),
            Body::PrOutside(outside) => {
                self.outside
                    .insert(outside.url.clone().into(), outside.author.clone());
            }
            Body::PrCoworkers(theirs) => {
                self.coworkers.insert(theirs.url.clone());
            }
            Body::OwedEnded(ended) => {
                let OwedEnded { url, item, end } = &**ended;
                // The comment that tells it is there.
                if matches!(end, OwedEnd::Sent(_))
                    && self
                        .replies
                        .get(url)
                        .is_some_and(|begun| begun.body.items.contains(item))
                {
                    self.replies.remove(url);
                }
                self.owed_ended
                    .entry(url.clone())
                    .or_default()
                    .entry(item.clone())
                    .or_insert_with(|| end.clone());
            }
            Body::ReplyBegun(begun) => {
                self.replies
                    .insert(begun.url.clone(), Recorded::of(&event, begun));
            }
            Body::ReplyUndone(undone) => {
                self.replies.remove(&undone.url);
            }
            Body::WordAnswered(answered) => {
                let WordAnswered {
                    url,
                    page,
                    since,
                    text,
                } = &**answered;
                let item = OwedItem::Word {
                    page: page.clone(),
                    since: *since,
                };
                self.word_answers
                    .entry(url.clone())
                    .or_default()
                    .insert(item, text.clone());
            }
            Body::PrRow(named) => {
                let url = named.url.of(&*self).first().into_owned();
                let rows: Vec<String> =
                    named.beside.iter().chain([&named.row]).cloned().collect();
                self.request_becomes(&url, |request| request.names(rows));
            }
            Body::RowsDesigned(design) => {
                for row in &design.rows {
                    self.designed.insert(row.clone(), (**design).clone());
                }
                if design.rows.is_empty() {
                    self.left_whole
                        .insert(design.of.clone(), (**design).clone());
                }
            }
            Body::PrRowLeft(left) => {
                let url = left.url.of(&*self).first().into_owned();
                self.request_becomes(&url, |request| request.leaves(&left.row));
            }
            Body::PrJoined(joined) => {
                let url = joined.url.of(&*self).first().into_owned();
                let joins = self.joins.entry(url.clone()).or_default();
                for row in &joined.rows {
                    joins.entry(row.clone()).or_insert_with(|| Mark {
                        at: event.at,
                        session: session.clone(),
                    });
                }
                self.request_becomes(&url, |request| request.names(joined.rows.clone()));
            }
            Body::PrWentInto(went) => {
                let url = went.url.of(&*self).first().into_owned();
                let into = went.into.of(&*self).first().into_owned();
                self.went_into.insert(url, into);
            }
            Body::PrHolds(holds) => {
                let url = holds.url.of(&*self).first().into_owned();
                self.request_becomes(&url, |request| request.holds(holds.design));
            }
            Body::PrMends(mend) => {
                let url = mend.url.of(&*self).first().into_owned();
                let merged = mend.mends.of(&*self).first().into_owned();
                self.request_becomes(&url, |request| request.repairs(merged));
            }
            Body::PrDecided(decided) => {
                let url = decided.url.of(&*self).first().into_owned();
                self.request_becomes(&url, |request| {
                    request.decides(decided.decision);
                });
            }
            Body::PrHandedUp(handed) => {
                let url = handed.url.of(&*self).first().into_owned();
                self.request_becomes(&url, |request| {
                    request.hands_up(handed.why.clone());
                });
            }
            Body::PushCounts(counts) => {
                let subject = Subject::Push(counts.push.clone());
                let given: Vec<usize> = self
                    .threads
                    .get(&subject)
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|&at| {
                        self.events
                            .get(at)
                            .and_then(|event| Entry::of(event))
                            .is_some_and(|entry| {
                                entry.verdict().is_some()
                                    && entry.sha() == Some(&counts.sha)
                                    && Some(self.member_id(&entry.event.session))
                                        != self.requester(&subject)
                            })
                    })
                    .collect();
                let on = self.first_name(&(&counts.url).into()).into_owned();
                let thread = self.threads.entry(on).or_default();
                // The last verdict of a member counts, and a second link of the PR brings them again.
                thread.extend(given);
                thread.sort_unstable();
                thread.dedup();
                self.pushed.insert(counts.url.clone(), (**counts).clone());
            }
            Body::PrSettled(settled) if settled.state == PrState::Open => {
                let url = settled.url.of(&*self).first().into_owned();
                url.pull_request()
                    .map(|link| self.reviews_owed.remove(link));
                self.settled.remove(&url);
            }
            Body::PrSettled(settled) => {
                let url = settled.url.of(&*self).first().into_owned();
                self.settled.insert(url, Recorded::of(&event, settled));
            }
            Body::ReviewOwed(owed) => {
                self.reviews_owed
                    .insert(owed.url.clone(), owed.head.clone());
            }
            Body::ReviewEnded(ended) => {
                self.reviews_owed.remove(&ended.url);
            }
            Body::Published(published) => {
                self.published.insert(published.release.clone());
            }
            Body::RunOver(over) => {
                self.runs_over.insert(over.run);
            }
            Body::PrTagged(tagged) => {
                let url = tagged.url.of(&*self).first().into_owned();
                if Designs::is_seat(&tagged.importance) && !self.is_design(&url) {
                    self.request_becomes(&url, LinkedRequest::becomes_design);
                }
                let tags = self.tags.entry(url.clone()).or_default();
                if !tags.contains(&tagged.importance) {
                    tags.push(tagged.importance.clone());
                }
                let groups = self.tagged.entry(url.clone()).or_default();
                groups.insert(tagged.importance.clone(), tagged.groups.clone());
                let notes = self.tag_notes.entry(url.clone()).or_default();
                match tagged.holds.is_empty() {
                    true => drop(notes.shift_remove(&tagged.importance)),
                    false => {
                        let note = TagNote::Holds(tagged.holds.clone());
                        notes.insert(tagged.importance.clone(), note);
                    }
                }
            }
            Body::LintsPassed(passed) => {
                let url = passed.url.of(&*self).first().into_owned();
                self.lints_passed.entry(url).or_default().join(passed);
            }
            Body::VersionTried(tried) => {
                let url = tried.url.of(&*self).first().into_owned();
                match tried.fails {
                    None => drop(self.versions_tried.insert(url, (**tried).clone())),
                    Some(_) => drop(self.versions_tried.remove(&url)),
                }
            }
            Body::PrUntagged(untagged) => {
                let url = untagged.url.of(&*self).first().into_owned();
                let kept = self.tags.get(&url).into_iter().flatten();
                let kept = kept
                    .filter(|t| **t != untagged.importance)
                    .cloned()
                    .collect();
                self.tags.insert(url.clone(), kept);
                if let Some(groups) = self.tagged.get_mut(&url) {
                    groups.shift_remove(&untagged.importance);
                }
                let notes = self.tag_notes.entry(url.clone()).or_default();
                match &untagged.reason {
                    Some(why) => {
                        let places = match notes.get(&untagged.importance) {
                            Some(TagNote::Holds(places)) => places.clone(),
                            _ => ScopePlaces::default(),
                        };
                        let note = TagNote::TakenBack {
                            places,
                            by: event.session.clone(),
                            why: why.clone(),
                        };
                        notes.insert(untagged.importance.clone(), note);
                    }
                    None => drop(notes.shift_remove(&untagged.importance)),
                }
            }
            Body::Verdict(verdict) => {
                self.judged.push(self.events.len());
                let link = verdict.subject.of(&*self).link().cloned();
                self.links_repo(link.as_ref());
            }
            Body::Leftover(left) => {
                self.held.push(self.events.len());
                let change = left.url.of(&*self).first().into_owned();
                let mut held = self.left_over.get(&change).cloned().unwrap_or_default();
                held.extend(left.findings.iter().cloned());
                self.left_over.insert(change, held);
            }
            Body::Told(_) => self.told.push(self.events.len()),
            Body::Blocker(blocker) => {
                self.blockers
                    .insert(blocker.id.clone(), Recorded::of(&event, blocker));
            }
            Body::Resolved(resolved) => {
                self.resolutions
                    .insert(resolved.blocker.clone(), Recorded::of(&event, resolved));
            }
            Body::Pinned(pinned) => {
                self.pin.get_or_insert_with(|| pinned.commit.clone());
            }
            Body::Standing(_) => self.standing = true,
            Body::Moved(moved) => {
                self.moved = Some(Place {
                    orbit: moved.to,
                    since: event.at,
                });
            }
            Body::Unplaced(_) => self.moved = None,
            Body::RowMoved(moved) => {
                let row = Row::id_of(&moved.row).to_owned();
                match moved.to {
                    Some(orbit) => {
                        self.row_places.insert(
                            row,
                            Place {
                                orbit,
                                since: event.at,
                            },
                        );
                    }
                    None => {
                        self.row_places.shift_remove(&row);
                    }
                }
            }
            Body::RowCancelled(cancelled) => {
                let row = Row::id_of(&cancelled.row).to_owned();
                match cancelled.state {
                    Some(_) => {
                        let by = Cancelled {
                            at: event.at,
                            word: cancelled.word,
                        };
                        self.cancelled.insert(row, by);
                    }
                    None => {
                        self.cancelled.shift_remove(&row);
                    }
                }
            }
            Body::Titled(titled) => self.title.clone_from(&titled.title),
            Body::Paused(paused) => {
                self.paused.get_or_insert(Pause {
                    since: event.at,
                    word: paused.word,
                });
            }
            Body::Resumed(_) => self.paused = None,
            Body::MergesWithoutOwner(set) => self.without_owner = Some(set.on),
            Body::Released(_) => {
                self.telling = Some(Telling::Released);
                self.kept_by = None;
            }
            Body::KeptBack(kept) => {
                self.telling = Some(Telling::KeptBack);
                self.kept_by = kept.auditor.clone().or(self.kept_by.take());
            }
            Body::ShapeAsked(asked) => self.shape_asked(asked, event.at),
            Body::ShapeSettled(settled) => self.shape_settled(settled),
            Body::PointAnswered(said) => {
                let row = self.points.entry(said.row.clone()).or_default();
                row.insert(said.answered.point, (**said).clone());
            }
            Body::Summed(summed) => {
                let summary = Summary {
                    at: event.at,
                    by: self.member_id(&session).to_owned(),
                    text: summed.text.clone(),
                };
                self.summaries
                    .insert(Row::id_of(&summed.row).to_owned(), summary);
            }
            Body::ActionSummed(summed) => {
                // A key that does not read names no action that anybody could ask for.
                if let Ok(action) = summed.action.parse() {
                    let summary = Summary {
                        at: event.at,
                        by: self.member_id(&session).to_owned(),
                        text: summed.text.clone(),
                    };
                    self.action_summaries.insert(action, summary);
                }
            }
            Body::Chatted(chatted) => {
                let mut taken = self.chatted.iter_mut();
                match taken.find(|taken| taken.message == chatted.message) {
                    Some(taken) => *taken = (**chatted).clone(),
                    None => self.chatted.push((**chatted).clone()),
                }
            }
            Body::ReposAdded(added) => self.repos.extend(named(&added.repos)),
            Body::ReposRemoved(removed) => {
                let removed: Vec<Repo> = named(&removed.repos).collect();
                self.repos.retain(|repo| !removed.contains(repo));
            }
            // A grant, a window, what they ran, what its leads or a member heard, which conversation a member goes back to,
            // whether it is still needed and an old landing order stay in `events`; the task's state does not turn on them.
            Body::Granted(_)
            | Body::Needed(_)
            | Body::Dispatched(_)
            | Body::Merged(_)
            | Body::RunGranted(_)
            | Body::Ran(_)
            | Body::WindowGranted(_)
            | Body::DispatchStarted(_)
            | Body::Deployed(_)
            | Body::ActGranted(_)
            | Body::PrHeld(_)
            | Body::Finished(_)
            | Body::ReviewsJudged(_)
            | Body::LookOpened(_)
            | Body::LookLater(_)
            | Body::RowOpened(_)
            | Body::WentBack(_)
            | Body::LookTaken(_)
            | Body::LookGiven(_)
            | Body::LookWaits(_)
            | Body::LookEnded(_)
            | Body::LastRows(_)
            | Body::PieceNamed(_)
            | Body::PushLetGo(_)
            | Body::PlanSplit(_)
            | Body::NewsNamed(_)
            | Body::FeatureSaid(_)
            | Body::Message(_) => {}
        }
        if let Some(first) = Entry::threaded(&event, self) {
            self.threads
                .entry(first)
                .or_default()
                .push(self.events.len());
        }
        self.hears_of_look(&event);
        let row = match &event.body {
            Body::Taken(taken) => Some(&taken.row),
            Body::Left(left) => Some(&left.row),
            Body::Finished(finished) => Some(&finished.row),
            Body::LookEnded(ended) => Some(&ended.row),
            _ => None,
        };
        if let Some(row) = row {
            let row = Row::id_of(row).to_owned();
            self.row_events
                .entry(row)
                .or_default()
                .push(self.events.len());
        }
        self.events.push(event);
        Ok(())
    }

    /// Notes the repository of `pr`, which it links or judges.
    fn links_repo(&mut self, pr: Option<&PullRequestRef>) {
        if let Some(pr) = pr.filter(|pr| !self.pr_repos.contains(&pr.repo)) {
            self.pr_repos.insert(pr.repo.clone());
        }
    }

    /// `link` shows the change `number` from now on: what was recorded of the link before is the change's.
    fn shows(&mut self, link: &PullRequestRef, number: ChangeId) {
        self.links_repo(Some(link));
        self.shown.insert(link.clone(), number);
        if let Some(before) = self.threads.shift_remove(&Subject::from(link)) {
            let thread = self.threads.entry(Subject::Change(number)).or_default();
            thread.extend(before);
            thread.sort_unstable();
        }
        let change = ChangeName::from(number);
        let (own, of_link) = (self.requests.get(&change), self.requests.get(link));
        let request = match (own.cloned(), of_link.cloned()) {
            (Some(own), Some(of_link)) => Some(own.shown_by(of_link)),
            (own, of_link) => own.or(of_link),
        };
        self.holds_request(&link.name(), LinkedRequest::default());
        self.requests.remove(link);
        self.prs.shows(link, number);
        self.wrote.shows(link, number);
        self.outside.shows(link, number);
        self.requests.shows(link, number);
        self.joins.shows(link, number);
        self.settled.shows(link, number);
        self.tags.shows(link, number);
        self.tagged.shows(link, number);
        self.tag_notes.shows(link, number);
        self.lints_passed.shows(link, number);
        self.versions_tried.shows(link, number);
        self.went_into.shows(link, number);
        self.left_over.shows(link, number);
        if let Some(request) = request {
            self.holds_request(&change, request);
        }
    }

    /// `change` says what the request `pr` is of or for from now on. One that nothing was recorded of is work for no row.
    fn request_becomes(
        &mut self,
        pr: &ChangeName,
        change: impl FnOnce(&mut LinkedRequest),
    ) {
        let mut request = self.requests.get(pr).cloned().unwrap_or_default();
        change(&mut request);
        self.holds_request(pr, request);
    }

    /// `pr` is `request` from now on. One whose link names its rows anew comes after all others.
    fn holds_request(&mut self, pr: &ChangeName, request: LinkedRequest) {
        for row in self.rows_of(pr, Of::Any).to_vec() {
            if let Some(prs) = self.row_requests.get_mut(&row) {
                prs.retain(|one| one != pr);
            }
        }
        let named = |held: &LinkedRequest| held.is_named();
        if request.is_named() && !self.requests.get(pr).is_some_and(named) {
            self.requests.remove(pr);
        }
        let rows = request.rows_of(Of::Any).to_vec();
        self.requests.insert(pr.clone(), request);
        let place = |one: &ChangeName| self.requests.place(one);
        for row in rows {
            let prs = self.row_requests.entry(row).or_default();
            if !prs.contains(pr) {
                let at = prs.partition_point(|one| place(one) < place(pr));
                prs.insert(at, pr.clone());
            }
        }
    }

    /// The PRs of those kinds that are for the plan row with the id `row`, in the order they were named for it.
    pub fn requests_of(&self, row: &str, of: Of) -> impl Iterator<Item = &ChangeName> {
        let requests = self.row_requests.get(row).into_iter().flatten();
        requests.filter(move |pr| {
            let request = self.requests.get(*pr);
            request.is_some_and(|request| !request.rows_of(of).is_empty())
        })
    }

    /// The takes, the returns and the ends of the plan row with the id `row`, in order, each with its place among all
    /// events.
    pub fn events_of<'t>(
        &'t self,
        row: &str,
    ) -> impl DoubleEndedIterator<Item = (usize, &'t Event)> + use<'t> {
        let places = self.row_events.get(row).into_iter().flatten();
        places.filter_map(|&at| Some((at, &**self.events.get(at)?)))
    }

    /// The id of the member who took the plan row with the id `row` last, whoever has it now; none where nobody took it.
    pub fn last_taker(&self, row: &str) -> Option<&str> {
        self.events_of(row)
            .rev()
            .find_map(|(_, event)| match &event.body {
                Body::Taken(taken) => Some(self.member_id(&taken.member)),
                _ => None,
            })
    }

    /// The step it is at; a task with no step yet is at its intake.
    pub fn step(&self) -> Step {
        self.steps.last().map_or(Step::Intake, |s| s.step)
    }

    /// Its route's steps in order: every step for discovery, triage straight to execution for direct, and intake to
    /// triage with no route yet.
    pub fn walk(&self) -> &'static [Step] {
        match self.route.as_ref().map(|route| route.name) {
            None => &UNROUTED,
            Some(RouteName::Direct) => &DIRECT,
            Some(RouteName::Discovery) => &Step::ALL,
        }
    }

    /// Whether it is not done.
    pub fn open(&self) -> bool {
        self.step() != Step::Done
    }

    /// The one of `closed` that was closed last: it answers for what several of them hold.
    pub(crate) fn last_closed<'t>(
        closed: impl IntoIterator<Item = &'t Task>,
    ) -> Option<&'t Task> {
        let closed = closed.into_iter();
        closed.max_by_key(|task| task.steps.last().map(|last| last.at))
    }

    /// Whether it was closed before its work was done.
    pub fn is_stopped(&self) -> bool {
        let last = self.steps.last();
        last.is_some_and(|last| last.step == Step::Done && last.note.starts_with(STOPPED))
    }

    /// Where it stands: where its last move placed it, and before any move on [`Orbit::Next`] for a task on the
    /// company's own tools. None for another that nobody has placed, and none once it is closed.
    pub fn place(&self) -> Option<Place> {
        let place = self.moved.or_else(|| {
            let created = self.events.first().filter(|_| self.on_own_tools())?;
            Some(Place {
                orbit: Orbit::Next,
                since: created.at,
            })
        });
        place.filter(|_| self.open())
    }

    /// Whether it works in the company's own repositories alone.
    fn on_own_tools(&self) -> bool {
        let own =
            |repo: &Repo| [&*REPOSITORY, &*PROGRAM_REPOSITORY].contains(&repo.as_str());
        !self.repos.is_empty() && self.repos.iter().all(own)
    }

    /// Whether its pull requests merge without the owner, which they do until somebody sets it otherwise.
    pub fn merges_without_owner(&self) -> bool {
        self.without_owner.unwrap_or(Task::MERGES_WITHOUT_OWNER)
    }

    /// Whether it links `pr` and asks the owner about its merge.
    pub fn asks_owner(&self, pr: &impl NamesChange) -> bool {
        self.owner_asked_for(pr).is_some()
    }

    /// Why it asks the owner about the merge of `pr`: a manager handed that up, or it asks about each of its merges. None
    /// where it doesn't, or does not link `pr`.
    pub fn owner_asked_for(&self, pr: &impl NamesChange) -> Option<Critical> {
        if !self.prs.contains_key(pr) {
            return None;
        }
        let handed = self.request(pr).and_then(LinkedRequest::handed);
        handed
            .map(|why| Critical::Handed(why.to_owned()))
            .or_else(|| {
                (!self.merges_without_owner()).then(|| Critical::Task(self.id.clone()))
            })
    }

    /// Whether it asks the owner about the merge of any request.
    pub fn asks_owner_of_any(&self) -> bool {
        self.prs.keys().any(|pr| self.asks_owner(pr))
    }

    /// Since when it asks the owner about each merge; none while it does not.
    pub fn asks_owner_since(&self) -> Option<At> {
        if self.merges_without_owner() {
            return None;
        }
        let mut last = self.events.iter().rev();
        last.find_map(|event| {
            matches!(event.body, Body::MergesWithoutOwner(_)).then_some(event.at)
        })
    }

    /// Why nothing new starts in it: the owner's pause that stands. What runs goes on to its end, its reviews and merges
    /// too.
    pub fn pause_refusal(&self) -> Option<Refusal> {
        let Pause { since, word } = self.paused?;
        let since = Minute::from(since);
        Some(Refusal::new(format!(
            "{OWNER} paused {} at {since} UTC ({word}): nobody starts anything new in it until {OWNER} lets it go on.",
            self.id
        )))
    }

    /// The order of the company's list: the open tasks by orbit, on each the longest placed first, then those without
    /// a place, then the closed ones. Tasks that tie go by id.
    pub fn by_orbit(&self, other: &Task) -> Ordering {
        let key = |task: &Task| (!task.open(), task.place().is_none(), task.place());
        key(self)
            .cmp(&key(other))
            .then_with(|| self.id.cmp(&other.id))
    }

    /// Where a move placed `row`; none where it stands as the plan has it, and none once it is closed.
    pub fn row_place(&self, row: &Row) -> Option<Place> {
        self.row_places
            .get(row.id())
            .copied()
            .filter(|_| row.open())
    }

    /// The order in which its rows are taken: by orbit, on each the longest placed first. One that nobody placed comes
    /// after those placed on the first orbit. Rows that tie keep the plan's order in a stable sort.
    pub fn by_row_orbit(&self, one: &Row, other: &Row) -> Ordering {
        let key = |row: &Row| {
            let place = self.row_place(row);
            (
                place.map_or(Orbit::Now, |place| place.orbit),
                place.is_none(),
                place,
            )
        };
        key(one).cmp(&key(other))
    }

    /// Each PR of it that neither merged nor closed.
    pub fn unsettled(&self) -> impl Iterator<Item = &ChangeName> {
        self.unsettled_links().map(|(pr, _)| pr)
    }

    /// How `pr` stands by what is recorded: open where neither a merge nor a close is.
    pub fn recorded_state(&self, pr: &impl NamesChange) -> PrState {
        let end = self.settled.get(pr);
        end.map_or(PrState::Open, |end| end.body.state)
    }

    /// The commit that is still reviewed of `pr`, a coworker's, which merged or closed before its review was over; none for any
    /// other.
    pub fn goes_on(&self, pr: &impl NamesChange) -> Option<&Sha> {
        let name = pr.name();
        self.reviews_owed.get(self.shown_by(&name)?)
    }

    /// Whether reviewers are still called to `pr`, which it links: it neither merged nor closed, or its review goes on after that.
    pub fn is_reviewed_on(&self, pr: &impl NamesChange) -> bool {
        !self.settled.contains_key(pr) || self.goes_on(pr).is_some()
    }

    /// Each PR that reviewers are still called to.
    pub fn prs_to_review(&self) -> impl Iterator<Item = &PullRequestRef> {
        let links = self.prs.keys().filter(|pr| self.is_reviewed_on(*pr));
        links.filter_map(|name| self.shown_by(name))
    }

    /// Each PR it links, or that shows a change of it.
    pub fn linked_prs(&self) -> impl Iterator<Item = &PullRequestRef> {
        self.prs.keys().filter_map(|name| self.shown_by(name))
    }

    /// Each PR of it that merged or closed, with the record of that.
    pub fn settled_prs(
        &self,
    ) -> impl Iterator<Item = (&PullRequestRef, &Recorded<PrSettled>)> {
        let settled = self.settled.iter();
        let over = settled.filter(|(_, end)| end.body.state != PrState::Open);
        over.filter_map(|(name, end)| Some((self.shown_by(name)?, end)))
    }

    /// The PR that `subject` is or that shows it.
    pub fn request_of<'s>(&'s self, subject: &'s Subject) -> Option<&'s PullRequestRef> {
        match subject {
            Subject::PullRequest(pr) => Some(pr),
            Subject::Change(number) => self.link_of_number(*number),
            Subject::Release(_) | Subject::Push(_) | Subject::Route => None,
        }
    }

    /// Whether `one` and `other` name one change, each by its number or by the PR that shows it.
    pub fn is_one(&self, one: &impl NamesChange, other: &ChangeName) -> bool {
        self.first_name(&one.subject()) == self.first_name(&other.subject())
    }

    /// Each name of `change`, once: as it is given, its number and each PR that shows it.
    pub fn names_of(&self, change: &impl NamesChange) -> BTreeSet<ChangeName> {
        let first = self.first_name(&change.subject()).change();
        let shown = self.shown.iter();
        let shown = shown
            .filter(|(_, number)| first.as_ref() == Some(&ChangeName::Number(**number)));
        let links = shown.map(|(pr, _)| ChangeName::from(pr.clone()));
        let names: BTreeSet<ChangeName> = links.chain([change.name()]).collect();
        names.into_iter().chain(first.clone()).collect()
    }

    /// The PR that `change` is or that shows it.
    pub fn shown_by<'s>(&'s self, change: &'s ChangeName) -> Option<&'s PullRequestRef> {
        match change {
            ChangeName::PullRequest(pr) => Some(pr),
            ChangeName::Number(number) => self.link_of_number(*number),
        }
    }

    /// The PR that `body` links, on its own or as the one that shows a change opened before it.
    pub fn links<'s>(&'s self, body: &'s Body) -> Option<&'s PullRequestRef> {
        match body {
            Body::PrLinked(linked) => linked.url.of(self).link(),
            Body::ChangeShown(shown) => Some(&shown.url),
            _ => None,
        }
    }

    /// Whether `body` opens the change `pr` or links a PR of it.
    pub fn brings(&self, body: &Body, pr: &impl NamesChange) -> bool {
        match body {
            Body::ChangeOpened(opened) => self.is_one(pr, &opened.change.into()),
            Body::ChangeShown(shown) => self.is_one(pr, &shown.change.into()),
            Body::PrLinked(linked) => {
                self.is_one(pr, linked.url.of(self).first().as_ref())
            }
            _ => false,
        }
    }

    /// Those of [`Task::unsettled`] that GitHub shows.
    pub fn unsettled_prs(&self) -> impl Iterator<Item = &PullRequestRef> {
        self.unsettled().filter_map(|name| self.shown_by(name))
    }

    /// Those of [`Task::unsettled_links`] that GitHub shows.
    pub fn unsettled_pr_links(&self) -> impl Iterator<Item = (&PullRequestRef, &str)> {
        let links = self.unsettled_links();
        links.filter_map(|(name, by)| Some((self.shown_by(name)?, by)))
    }

    /// Those of [`Task::joined`] that GitHub shows.
    pub fn joined_prs(&self) -> impl Iterator<Item = &PullRequestRef> {
        self.joined().filter_map(|name| self.shown_by(name))
    }

    /// Those of [`Task::awaited`] that GitHub shows.
    pub fn awaited_prs(&self) -> impl Iterator<Item = &PullRequestRef> {
        self.awaited().filter_map(|name| self.shown_by(name))
    }

    /// Each PR of another task that a change of its rows went into. Its author, its thread and its reviews are that
    /// task's.
    pub fn joined(&self) -> impl Iterator<Item = &ChangeName> {
        self.joins.keys().filter(|pr| {
            !self.prs.contains_key(*pr) && !self.rows_of(*pr, Of::Any).is_empty()
        })
    }

    /// Those of [`Task::joined`] that neither merged nor closed.
    pub fn joined_open(&self) -> impl Iterator<Item = &ChangeName> {
        self.joined().filter(|pr| !self.settled.contains_key(*pr))
    }

    /// Each PR whose merge or close it waits for: those it links, then those it joined.
    pub fn awaited(&self) -> impl Iterator<Item = &ChangeName> {
        self.unsettled().chain(self.joined_open())
    }

    /// When the change of the row with the id `row` went into `pr`, and by whom; none where it is no PR it joined.
    pub fn join_of(&self, pr: &impl NamesChange, row: &str) -> Option<&Mark> {
        self.joins.get(pr)?.get(row)
    }

    /// Those of [`Task::requests_of`] that have neither merged nor closed.
    pub fn open_requests_of(
        &self,
        row: &str,
        of: Of,
    ) -> impl Iterator<Item = &ChangeName> {
        self.requests_of(row, of)
            .filter(|pr| !self.settled.contains_key(*pr))
    }

    /// What `pr`, linked or joined, is of; none where nothing names a row of it.
    pub fn request(&self, pr: &impl NamesChange) -> Option<&LinkedRequest> {
        self.requests.get(pr)
    }

    /// The names of the members who took an open row of `plan`, this task's, that `pr` is for.
    pub fn takers(&self, pr: &impl NamesChange, plan: &Plan) -> BTreeSet<String> {
        let rows = self
            .request(pr)
            .map_or(&[][..], LinkedRequest::last_rows)
            .iter()
            .filter_map(|id| plan.open_row(id));
        rows.filter_map(|row| row.taker().map(str::to_owned))
            .collect()
    }

    /// The ids of the plan rows that `pr` is for, where it is one of those kinds; none where its link names no row.
    pub fn rows_of(&self, pr: &impl NamesChange, of: Of) -> &[String] {
        self.request(pr).map_or(&[], |request| request.rows_of(of))
    }

    /// Whether `pr` holds work and nothing names the row it is for, so that it may be for any of its author's. A design is
    /// none: no row's work is in it.
    pub fn names_no_row(&self, pr: &impl NamesChange) -> bool {
        match self.request(pr).map(LinkedRequest::kind) {
            Some(RequestKind::Design) => false,
            Some(RequestKind::Work { .. }) | None => {
                self.rows_of(pr, Of::Work).is_empty()
            }
        }
    }

    /// Whether `pr` is a design.
    pub fn is_design(&self, pr: &impl NamesChange) -> bool {
        self.request(pr).is_some_and(LinkedRequest::is_design)
    }

    /// Each PR of those kinds that is for a row, with the ids of its rows, in the order they were named.
    pub fn requests_with_rows(
        &self,
        of: Of,
    ) -> impl Iterator<Item = (&ChangeName, &[String])> {
        let requests = self.requests.iter();
        let requests = requests.map(move |(pr, request)| (pr, request.rows_of(of)));
        requests.filter(|(_, rows)| !rows.is_empty())
    }

    /// When `pr` was last linked to it, or a change last opened.
    pub fn linked_at(&self, pr: &impl NamesChange) -> Option<At> {
        let subject = pr.subject();
        let thread = self.threads.get(self.first_name(&subject).as_ref())?;
        let mut thread = thread.iter().rev().filter_map(|&at| self.events.get(at));
        let linked = thread.find(|event| {
            matches!(event.body, Body::PrLinked(_) | Body::ChangeOpened(_))
        })?;
        Some(linked.at)
    }

    /// Whether `co` calls the reviewers of `pr` at `now`: of every one once `routing` says so, and always of one by someone
    /// outside the company, who asks nobody by hand.
    pub fn calls_reviewers(
        &self,
        pr: &impl NamesChange,
        routing: &Routing,
        now: Timestamp,
    ) -> bool {
        self.outside.contains_key(pr) || routing.calls_reviewers(now)
    }

    /// The rows whose linked requests are all settled and one at least merged since the row was last taken, each with
    /// those and when the merge was recorded; `coming` is a merge that no line records yet. An open repair keeps a row from
    /// them only where the member that linked the merged request linked it too.
    pub fn merged_rows(
        &self,
        coming: Option<(&ChangeName, At)>,
    ) -> BTreeMap<&str, Vec<(&ChangeName, At)>> {
        let mut merged: BTreeMap<&str, Vec<(&ChangeName, At)>> = BTreeMap::new();
        let mut open = BTreeSet::new();
        let coming =
            coming.map(|(pr, at)| (self.first_name(&pr.subject()).into_owned(), at));
        for (pr, row) in self
            .requests_with_rows(Of::Work)
            .flat_map(|(pr, rows)| rows.iter().map(move |row| (pr, row.as_str())))
        {
            let coming = coming
                .as_ref()
                .filter(|(coming, _)| *coming == pr.subject())
                .map(|(_, at)| (PrState::Merged, *at));
            match coming.or_else(|| {
                self.settled
                    .get(pr)
                    .map(|settled| (settled.body.state, settled.at))
            }) {
                Some((PrState::Merged, at))
                    if self.row_takes.get(row).is_some_and(|take| at >= take.at) =>
                {
                    merged.entry(row).or_default().push((pr, at));
                }
                Some(_) => {}
                None if self.mended_by_another(pr, row) => {}
                None => {
                    open.insert(row);
                }
            }
        }
        merged.retain(|row, _| !open.contains(row));
        merged
    }

    /// What members did for `pr` beside a review, in the order told.
    pub fn helps_of<'t>(
        &'t self,
        pr: &'t impl NamesChange,
    ) -> impl Iterator<Item = &'t Recorded<PrHelped>> {
        let first = self.first_name(&pr.subject()).into_owned();
        self.helps
            .iter()
            .filter(move |help| help.body.url.of(self).first().subject() == first)
    }

    /// How to see `row` live, as its builder last said; none where that was with a PR that closed unmerged.
    pub fn look_of(&self, row: &str) -> Option<&PrLook> {
        let closed = |look: &&PrLook| {
            let settled = self.settled.get(look.url.of(self).first().as_ref());
            settled.is_some_and(|settled| settled.body.state == PrState::Closed)
        };
        self.looks.get(row).filter(|look| !closed(look))
    }

    /// Whether `pr` repairs a merged request for `row` that another member linked: that one's work on the row is over.
    fn mended_by_another(&self, pr: &impl NamesChange, row: &str) -> bool {
        let mends = self.request(pr).and_then(LinkedRequest::mends);
        mends.is_some_and(|merged| {
            self.prs.get(merged) != self.prs.get(pr)
                && self.rows_of(merged, Of::Any).iter().any(|one| one == row)
        })
    }

    /// Each PR of it that neither merged nor closed, and the member who linked it.
    pub fn unsettled_links(&self) -> impl Iterator<Item = (&ChangeName, &str)> {
        let links = self
            .prs
            .iter()
            .filter(|(pr, _)| !self.settled.contains_key(*pr));
        links.map(|(pr, by)| (pr, by.as_str()))
    }

    /// Each point that a row would build otherwise than the owner said, with its row and the question that asks him; none
    /// where he was not asked yet. One that is a difference from his order is asked there, and is left out.
    pub fn points_changed(
        &self,
    ) -> impl Iterator<Item = (&str, PointId, Option<QuestionId>)> {
        self.points.iter().flat_map(|(row, points)| {
            let changed = points
                .iter()
                .filter(|(_, said)| said.answered.answer.proposed().is_some())
                .filter(|(_, said)| said.difference.is_none());
            changed.map(move |(point, said)| (row.as_str(), *point, said.asked))
        })
    }

    /// The questions that ask the owner about a point that a row would build otherwise than he said, each with its row.
    pub fn points_asked(&self) -> impl Iterator<Item = (&str, QuestionId)> {
        self.points_changed()
            .filter_map(|(row, _, asked)| Some((row, asked?)))
    }

    /// The question by which a row of `pr` put `proposed` in place of `point` to the owner before its code.
    pub fn asked_before_code(
        &self,
        pr: &impl NamesChange,
        point: PointId,
        proposed: &str,
    ) -> Option<QuestionId> {
        self.rows_of(pr, Of::Any).iter().find_map(|row| {
            let said = self.points.get(row)?.get(&point)?;
            said.asked
                .filter(|_| said.answered.answer.proposed() == Some(proposed))
        })
    }

    /// `action` with its change named by the request that shows it, where one does.
    fn shown_action(&self, action: &Action) -> Action {
        let mut shown = action.clone();
        if let Act::Review { change, .. } | Act::Cover(change) = &mut shown.act
            && let Some(link) = self.shown_by(change)
        {
            *change = link.clone().into();
        }
        shown
    }

    /// The newest summary of `action`: of the work on a row that of the row.
    pub fn summary_of(&self, action: &Action) -> Option<&Summary> {
        match &action.act {
            Act::Work(row) => self.summaries.get(&row.row),
            _ => {
                let action = self.shown_action(action);
                let all = self.action_summaries.iter();
                let own = all.filter(|(of, _)| self.shown_action(of) == action);
                own.map(|(_, summary)| summary)
                    .max_by_key(|summary| summary.at)
            }
        }
    }

    /// Whether the summary of `row` holds what was said of the work as it was last let go, or is newer.
    pub fn sums_left(&self, row: &str) -> bool {
        let Some(summary) = self.summaries.get(row) else {
            return false;
        };
        let last = self
            .events
            .iter()
            .rev()
            .find_map(|event| match &event.body {
                Body::Summed(summed) if Row::id_of(&summed.row) == row => Some(true),
                Body::Left(left) if Row::id_of(&left.row) == row => {
                    Some(left.summed() == summary.text)
                }
                _ => None,
            });
        last.unwrap_or(false)
    }

    /// Whether the member `name` let `row` go until an answer comes, and nobody took it since: how far it is stands in that
    /// member's conversation alone.
    pub fn is_let_go_by(&self, row: &str, name: &str) -> bool {
        let left = self.row_lefts.get(row);
        !self.row_takes.contains_key(row)
            && left.is_some_and(|left| {
                left.back.is_none() && left.because.is_none() && left.name == name
            })
    }

    /// Whether the member `name` gave `row` back as the last who let it go.
    pub fn gave_back(&self, row: &str, name: &str) -> bool {
        let left = self.row_lefts.get(row);
        left.is_some_and(|left| left.back.is_some() && left.name == name)
    }

    /// The open requests that go with `row` to whoever takes it: those that the last member to give it back handed on
    /// with it and still holds. None once somebody took the row, that member too.
    pub fn goes_with(&self, row: &str) -> Vec<ChangeName> {
        let free = !self.row_takes.contains_key(row);
        let Some(left) = self.row_lefts.get(row).filter(|_| free) else {
            return Vec::new();
        };
        let open = self
            .unsettled_links()
            .filter(|(_, by)| self.names.get(*by) == Some(&left.name))
            .filter(|(pr, _)| {
                left.handed_on.of(self).any(|(one, _)| *one.first() == **pr)
            });
        open.map(|(pr, _)| pr.clone()).collect()
    }

    /// Whether the open request `change` goes with its rows to whoever takes them, so that nobody has to mend it until then.
    pub fn is_let_go(&self, change: &impl NamesChange) -> bool {
        let rows = self.rows_of(change, Of::Any);
        let goes = |row: &String| self.goes_with(row).iter().any(|one| change.is(one));
        !rows.is_empty() && rows.iter().all(goes)
    }

    /// Whether its close left the member with session `member` owing its answer on what it learned, not given since.
    pub fn left_owing(&self, member: &str) -> bool {
        !self.open()
            && !self.learned.contains_key(member)
            && self
                .learned_owed
                .iter()
                .flatten()
                .any(|owed| owed == member)
    }

    /// The ids of the rows for which a take said why nobody else can do a part of them.
    pub fn kept_whole(&self) -> impl Iterator<Item = &str> {
        self.events.iter().filter_map(|event| match &event.body {
            Body::Taken(taken) => taken.said.whole.as_ref().map(|_| taken.row.as_str()),
            _ => None,
        })
    }

    /// Whether co's sync recorded `pr` merged: a state GitHub never changes, so no one need ask it again.
    pub fn merged(&self, pr: &impl NamesChange) -> bool {
        self.settled
            .get(pr)
            .is_some_and(|settled| settled.body.state == PrState::Merged)
    }

    /// Whether the design of `row` that merged last leaves it one piece.
    pub fn is_left_whole(&self, row: &str) -> bool {
        self.whole_design(row).is_some()
    }

    /// The same design.
    fn whole_design(&self, row: &str) -> Option<&RowsDesigned> {
        let left = self.left_whole.get(row)?;
        let by = ChangeName::from(left.url.clone());
        (self.merged_design(row) == Some(&by)).then_some(left)
    }

    /// The merged design behind `row`: its own, which left it one piece, else the one that it is a part of.
    pub fn design_behind(&self, row: &str) -> Option<&RowsDesigned> {
        self.whole_design(row).or_else(|| self.designed.get(row))
    }

    /// The design of `row` that merged last; none where none did.
    pub fn merged_design(&self, row: &str) -> Option<&ChangeName> {
        let of_row = |(pr, rows): &(&ChangeName, &[String])| {
            rows.iter().any(|one| one == row) && self.merged(*pr)
        };
        self.requests_with_rows(Of::Design)
            .filter(of_row)
            .map(|(pr, _)| pr)
            .max_by_key(|pr| self.settled.get(*pr).map(|settled| settled.at))
    }

    /// Whether a design of `row` is open or merged.
    pub fn has_design(&self, row: &str) -> bool {
        self.merged_design(row).is_some()
            || self.open_requests_of(row, Of::Design).next().is_some()
    }

    /// The PRs linked and the changes opened after its last step.
    pub fn linked_since_step(&self) -> Vec<&ChangeName> {
        let last = self
            .events
            .iter()
            .rposition(|e| matches!(e.body, Body::StepTaken(_)))
            .map_or(0, |at| at + 1);
        let since = &self.events[last..];
        self.prs
            .keys()
            .filter(|pr| since.iter().any(|e| self.brings(&e.body, *pr)))
            .collect()
    }

    /// The assigned member behind a session id that may be a joined Claude session.
    pub fn member_id<'a>(&'a self, session_id: &'a str) -> &'a str {
        if self.members.contains_key(session_id) {
            return session_id;
        }
        self.aliases
            .get(session_id)
            .map_or(session_id, String::as_str)
    }

    /// The notes to the owner, the oldest first.
    pub fn notes(&self) -> impl Iterator<Item = Note<'_>> {
        self.told.iter().filter_map(|&line| {
            match self.events.get(line).map(Arc::as_ref) {
                Some(Event {
                    at,
                    session,
                    body: Body::Told(told),
                }) => Some(Note {
                    line,
                    at: *at,
                    by: self.member_id(session),
                    told,
                }),
                _ => None,
            }
        })
    }

    /// The newest note by a member who took `row` that answers why it took longer than its time; another member's answer
    /// is none.
    pub fn late_answer(&self, row: &str) -> Option<Note<'_>> {
        let answers = self.notes().filter(|note| {
            note.told.late.as_ref().is_some_and(|late| late.row == row)
                && self.held(row, note.by)
        });
        answers.last()
    }

    /// Whether `member`, called `name`, ever took the row of id `row`: by its id, or by its name where it was hired anew
    /// since.
    pub fn took(&self, row: &str, member: &str, name: Option<&str>) -> bool {
        let named = |holder: &String| {
            name.is_some_and(|name| self.names.get(holder).is_some_and(|is| is == name))
        };
        self.row_holders
            .get(row)
            .is_some_and(|holders| holders.contains(member) || holders.iter().any(named))
    }

    /// Its team leads but `writer`, else its managers, without those who have left the staff of `roster`.
    pub fn above(&self, roster: &Roster, writer: &str) -> Vec<&str> {
        self.leading(|member| member != writer && roster.left(member).is_none())
    }

    /// Its team leads that `counts` takes, else its managers that it takes.
    pub fn leading(&self, counts: impl Fn(&str) -> bool) -> Vec<&str> {
        let leads: Vec<&str> = self.team_leads().filter(|one| counts(one)).collect();
        match leads.is_empty() {
            true => self.managers().filter(|one| counts(one)).collect(),
            false => leads,
        }
    }

    /// Whether `member` ever took the row of id `row`, under any session of its name, and so answers for its time.
    pub fn held(&self, row: &str, member: &str) -> bool {
        self.took(row, member, self.names.get(member).map(String::as_str))
    }

    /// The member whose work on the row of id `row` the event `end` is the end of: whoever took it last until then,
    /// whoever writes that it is done. The writer, where nobody took it or whoever did let it go.
    pub fn ended_for<'t>(&'t self, end: &'t Event, row: &str) -> &'t str {
        let told = self.events_of(row).rev().map(|(_, one)| one);
        let before = told.skip_while(|one| one.at > end.at);
        let mut holders = before.filter_map(|one| match &one.body {
            Body::Taken(taken) => Some(Some(taken.member.as_str())),
            Body::Left(_) => Some(None),
            _ => None,
        });
        let holder = holders.next().flatten();
        holder.unwrap_or_else(|| self.member_id(&end.session))
    }

    /// The assigned session id `session` runs as.
    pub fn member_of(&self, session: &Session) -> Option<&str> {
        if let Some((member, _)) = self.members.get_key_value(&session.id) {
            return Some(member);
        }
        let member = self.aliases.get(session.claude.as_deref()?)?;
        self.members
            .get_key_value(member)
            .map(|(member, _)| member.as_str())
    }

    /// The role `session` holds.
    pub fn role_of(&self, session: &Session) -> Option<&str> {
        self.members
            .get(self.member_of(session)?)
            .map(String::as_str)
    }

    /// The repos `session` works in on this task: every repo of the task when its assignment names none, else those
    /// its assignment or takes name that the task still has.
    pub fn repos_of(&self, session: &Session) -> Vec<Repo> {
        let scope = self
            .member_of(session)
            .and_then(|member| self.scopes.get(member));
        self.repos
            .iter()
            .filter(|repo| scope.is_none_or(|scope| scope.contains(repo)))
            .cloned()
            .collect()
    }

    /// The take that wrote the owner cell of `row`; none where the plan names its owner itself.
    pub fn take_of(&self, row: &Row) -> Option<&Take> {
        row.taken_in(&self.row_takes)
    }

    /// Whether the member called `name` took `row` last, and has it.
    pub fn is_taken_by(&self, row: &Row, name: &str) -> bool {
        self.take_of(row).is_some_and(|take| take.name == name)
    }

    /// The task's repos an open plan row works in: for a row a take wrote, those that take recorded, so neither a
    /// later `co repos` change nor the taker's other rows move it; for any other row, a took cell naming another
    /// member included, those its files cell names.
    pub fn row_repos(&self, row: &Row) -> Vec<&Repo> {
        let taken = self.take_of(row);
        self.repos
            .iter()
            .filter(|repo| match taken {
                Some(take) => take.repos.contains(repo),
                None => row.names_repo(repo),
            })
            .collect()
    }

    /// The repositories in which the work on an open plan row is: those that its take recorded, which no later edit of its
    /// files cell moves; for a row that no take wrote, [`Row::repos_in`].
    pub fn works_in(&self, row: &Row) -> Vec<Repo> {
        self.take_of(row)
            .map_or_else(|| row.repos_in(&self.repos), |take| take.repos.clone())
    }

    /// The open rows whose owners author a push of `branch` to `repo`, of those a named member owns: the rows working
    /// in it ([`Task::row_repos`]), else the rows whose files cell names only paths, narrowed to those naming the
    /// branch when any do; and whether they are the paths-only ones, which name no push of their own and so are read
    /// by their first owner alone.
    pub fn author_rows<'r>(
        &self,
        rows: &'r [Row],
        repo: &Repo,
        branch: &str,
    ) -> (Vec<&'r Row>, bool) {
        let names: Vec<&str> = self
            .names
            .values()
            .map(String::as_str)
            .filter(|n| !n.is_empty())
            .collect();
        let owned: Vec<&Row> = rows
            .iter()
            .filter(|row| row.first_owner(names.iter().copied()).is_some())
            .collect();
        let mut found: Vec<&Row> = owned
            .iter()
            .copied()
            .filter(|row| self.row_repos(row).contains(&repo))
            .collect();
        let paths_only = found.is_empty();
        if paths_only {
            found = owned
                .into_iter()
                .filter(|row| !row.paths().is_empty() && self.row_repos(row).is_empty())
                .collect();
        }
        let named: Vec<&Row> = found
            .iter()
            .copied()
            .filter(|row| row.names_branch(branch))
            .collect();
        (if named.is_empty() { found } else { named }, paths_only)
    }

    /// Whether `member` is a manager of the task.
    pub fn managed_by(&self, member: &str) -> bool {
        self.members.get(member).is_some_and(|role| role == MANAGER)
    }

    /// Who fixes a PR's findings: its author, else, when the author is among `gone` or is the watcher, the task's lead;
    /// none for a PR the task does not link.
    pub fn developer(&self, pr: &impl NamesChange, gone: &Absent) -> Option<&str> {
        let author = self.prs.get(pr)?;
        if gone.has(author) || author == WATCHER {
            self.lead(gone)
        } else {
            Some(author)
        }
    }

    /// Who hears what is for the developer of `change`: the same, else the company's managers, while nobody of the task is
    /// at work; none for a change that the task does not link, nor for a coworker's: they hear on their request, and the team lead
    /// of what waits to be sent there.
    pub fn hears_of(&self, change: &impl NamesChange, gone: &Absent) -> Option<&str> {
        self.prs.get(change)?;
        if self.is_coworkers(change) {
            return None;
        }
        self.developer(change, gone).or(Some(MANAGER))
    }

    /// The members, neither among `gone` nor at rest, whose role is one of `roles`.
    pub fn holding(&self, roles: &[&str], gone: &Absent) -> Vec<&str> {
        let present = self.members.iter().filter(|(member, role)| {
            roles.contains(&role.as_str()) && !gone.runs_nothing(member)
        });
        present.map(|(member, _)| member.as_str()).collect()
    }

    /// Who hears what is for the team leads of the task: those at work, else its managers at work, else every manager.
    pub fn leads_at_work(&self, gone: &Absent) -> Vec<&str> {
        let leads = self.leading(|member| !gone.runs_nothing(member));
        match leads.is_empty() {
            true => vec![MANAGER],
            false => leads,
        }
    }

    /// Who runs the task: its first team lead neither among `gone` nor at rest, else its first manager
    /// who is neither; none where nobody of them is at work, and what is for the lead goes to the company's managers.
    pub fn lead(&self, gone: &Absent) -> Option<&str> {
        self.lead_of(|_| true, gone)
    }

    /// The same but for `author`, who does not take the merge line of its own request.
    pub fn lead_beside(&self, author: &str, gone: &Absent) -> Option<&str> {
        self.lead_of(|member| member != author, gone)
    }

    /// The same among those that `counts`.
    fn lead_of(&self, counts: impl Fn(&str) -> bool, gone: &Absent) -> Option<&str> {
        self.first_lead(|member| counts(member) && !gone.runs_nothing(member))
    }

    /// Whether `member` may decide for the task: its first team lead who has not left the staff of `roster`, else its
    /// manager. One who is switched off or at rest keeps this right, and whoever leads the task by `gone` meanwhile has it
    /// too.
    pub fn decided_by(&self, member: &str, roster: &Roster, gone: &Absent) -> bool {
        self.first_lead(|lead| !roster.fired.contains(lead)) == Some(member)
            || self.lead(gone) == Some(member)
    }

    /// The first of those who may lead the task that `counts`.
    fn first_lead(&self, counts: impl Fn(&str) -> bool) -> Option<&str> {
        self.heads().find(|member| counts(member))
    }

    /// Those who may lead the task, whoever comes first ahead: its team leads, then its managers.
    pub fn heads(&self) -> impl Iterator<Item = &str> {
        self.team_leads().chain(self.managers())
    }

    /// The task's team leads, those who are gone among them.
    pub fn team_leads(&self) -> impl Iterator<Item = &str> {
        self.members_as(TEAM_LEAD)
    }

    /// The task's managers, those who are gone among them.
    pub fn managers(&self) -> impl Iterator<Item = &str> {
        self.members_as(MANAGER)
    }

    fn members_as(&self, role: &'static str) -> impl Iterator<Item = &str> {
        let held = self.members.iter().filter(move |(_, held)| *held == role);
        held.map(|(member, _)| member.as_str())
    }

    /// The name of the member `id`: as the task gave it, else as the staff knows it, else the id. An empty one is none.
    pub fn name_of<'a>(&'a self, id: &'a str, staff: &'a Roster) -> &'a str {
        let given = self
            .names
            .get(id)
            .map(String::as_str)
            .filter(|name| !name.is_empty());
        given
            .or_else(|| staff.by_session(id).map(|member| member.name.as_str()))
            .unwrap_or(id)
    }

    /// The name of `member`, who gave `verdict`.
    pub fn reviewer<'t>(&'t self, member: &'t str, verdict: &'t Verdict) -> &'t str {
        match verdict.name.as_str() {
            "" => self.names.get(member).map_or(member, String::as_str),
            name => name,
        }
    }

    /// The member whose verdicts on a PR are its self-review: the one that linked it, none when someone outside the
    /// company opened it.
    pub fn self_reviewer(&self, pr: &impl NamesChange) -> Option<&str> {
        if self.outside.contains_key(pr) {
            return None;
        }
        self.prs.get(pr).map(String::as_str)
    }

    /// The review groups that the tag `importance` of `pr` called for what the change holds; none for any other tag.
    pub fn called_by_content(
        &self,
        pr: &impl NamesChange,
        importance: &str,
    ) -> Option<&[Group]> {
        match self.tag_notes.get(pr)?.get(importance)? {
            TagNote::Holds(_) => {
                let groups = self.tagged.get(pr)?.get(importance)?;
                Some(groups.as_slice())
            }
            TagNote::TakenBack { .. } => None,
        }
    }

    /// Whether the work of `row` is the review of a request that someone outside the company opened.
    pub fn reviews_outside(&self, row: &Row) -> bool {
        row.review_of()
            .is_some_and(|pr| self.outside.contains_key(&pr))
    }

    /// Whether `member` holds `row` or held it once.
    pub fn has_held(&self, row: &Row, member: &str) -> bool {
        self.names
            .get(member)
            .is_some_and(|name| row.owned_by(name))
            || self
                .row_holders
                .get(row.id())
                .is_some_and(|holders| holders.contains(member))
    }

    /// Whether `member` wrote a part of a PR: its author, one that let another go on with it, or the last that took a row it
    /// carries, also once they let go of it. A take after the PR ended is of what comes next.
    pub fn has_written(&self, pr: &impl NamesChange, member: &str) -> bool {
        let ended = self.settled.get(pr).map(|end| end.at);
        let took = |row: &String| {
            self.row_takes.get(row).is_some_and(|take| {
                self.names.get(member) == Some(&take.name)
                    && ended.is_none_or(|ended| take.at < ended)
            })
        };
        self.self_reviewer(pr) == Some(member)
            || self
                .wrote
                .get(pr)
                .is_some_and(|wrote| wrote.contains(member))
            || self.rows_of(pr, Of::Any).iter().any(took)
    }

    /// Each member that this task's log knows to have written a part of a PR, as [`Task::has_written`] tells it; none where
    /// it neither links nor joined that.
    pub fn writers<'t>(
        &'t self,
        pr: &'t impl NamesChange,
    ) -> impl Iterator<Item = &'t str> {
        let left = self.wrote.get(pr).into_iter().flatten();
        let known = self.names.keys().chain(left).map(String::as_str);
        let known = self.request(pr).map(|_| known).into_iter().flatten();
        known.filter(move |member| self.has_written(pr, member))
    }

    /// Every verdict, in the order given.
    pub fn verdicts(&self) -> impl DoubleEndedIterator<Item = Given<'_>> {
        let events = self.judged.iter().filter_map(|&at| self.events.get(at));
        events.filter_map(|event| match &event.body {
            Body::Verdict(body) => Some(Given {
                at: event.at,
                session: &event.session,
                body,
            }),
            _ => None,
        })
    }

    /// The blockers no resolution answered, in the order raised, each with who raised it and when.
    pub fn open_blockers(&self) -> Vec<&Recorded<Blocker>> {
        self.blockers
            .iter()
            .filter(|(id, _)| !self.resolutions.contains_key(*id))
            .map(|(_, raised)| raised)
            .collect()
    }

    /// Those of [`Task::open_blockers`] that wait for the owner.
    pub fn owners_blockers(&self) -> impl Iterator<Item = &Recorded<Blocker>> {
        let open = self.open_blockers().into_iter();
        open.filter(|raised| raised.body.to == OWNER_WORD)
    }

    /// Each pull request the task links, then the one of each verdict on any.
    pub fn requests(&self) -> impl Iterator<Item = &PullRequestRef> {
        let judged = self
            .verdicts()
            .filter_map(|given| given.body.subject.of(self).link());
        self.linked_prs().chain(judged)
    }

    /// `subject` by its first name: the number of the change that a pull request shows.
    pub fn first_name<'s>(&self, subject: &'s Subject) -> Cow<'s, Subject> {
        let number = subject.pull_request().and_then(|pr| self.shown.get(pr));
        number.map_or(Cow::Borrowed(subject), |number| {
            Cow::Owned(Subject::Change(*number))
        })
    }

    /// The pull request that `subject` is or that shows it, where the task links it.
    pub fn link_of(&self, subject: &Subject) -> Option<PullRequestRef> {
        let name = self.first_name(subject).change()?;
        let held = self.prs.contains_key(&name);
        self.shown_by(&name).filter(|_| held).cloned()
    }

    /// The repository of `change`; none for a number that the task did not give.
    pub fn repo_of(&self, change: &impl NamesChange) -> Option<Repo> {
        match change.name() {
            ChangeName::Number(number) => {
                self.changes.get(&number).map(|opened| opened.repo.clone())
            }
            ChangeName::PullRequest(pr) => Some(pr.repo),
        }
    }

    /// The change of the branch `branch` of `repo` that the task holds open; none where it has none.
    pub fn opened_on(&self, repo: &Repo, branch: &str) -> Option<&ChangeOpened> {
        self.changes.values().find(|opened| {
            opened.repo == *repo
                && opened.branch == branch
                && !self.settled.contains_key(&ChangeName::from(opened.change))
        })
    }

    /// Whether `subject` is a change that the task links or opened.
    pub fn is_held_change(&self, subject: &Subject) -> bool {
        match self.first_name(subject).as_ref() {
            Subject::Change(number) => self.changes.contains_key(number),
            Subject::PullRequest(pr) => self.prs.contains_key(pr),
            Subject::Release(_) | Subject::Push(_) | Subject::Route => false,
        }
    }

    /// Whether the task links or opened `subject` or holds a verdict on it, by either name of a change.
    pub fn holds(&self, subject: &Subject) -> bool {
        self.is_held_change(subject)
            || self
                .thread(subject)
                .iter()
                .any(|entry| entry.verdict().is_some())
    }
}

//! `co pr merge`: a PR merged at the head its merger names, once what a merge can miss is read: an open point of a
//! person, a failed check, a hold, a head that moved.

use co_store::store::{
    ReadStore,
    Store,
};
use std::{
    fmt,
    slice,
    str::FromStr,
};

use co_core::{
    Acts,
    AskedMethod,
    At,
    AtError,
    ChangeName,
    Critical,
    Decision,
    DecisionId,
    Doer,
    GateName,
    LeftToManager,
    MANAGER,
    Message,
    NamesChange,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    RowIdError,
    Ruling,
    Sha,
    UnreadFiles,
    WATCHER,
    company::OWNER,
};
use co_github::{
    Act,
    ActError,
    Acting,
    Answers,
    AskAgain,
    Before,
    Blocked,
    Commit,
    FileDiff,
    GitHub,
    GitHubReview,
    MainRow,
    MergeMethod,
    MergeMethods,
    MergeStatus,
    Note,
    RequiredChecks,
    RollupState,
    Seen,
    TakenBack,
};
use co_lints::Gap;
use co_messages::queue::HeldPr;
use co_store::{
    Comes,
    Does,
    Mover,
    called::called,
    task::{
        Listing,
        NoReviews,
        Pin,
        Proven,
        Task,
        Tasks,
        UnfitError,
    },
};
use thiserror::Error;

use crate::{
    answers::{
        AskedAt,
        Compares,
        NoCallers,
        Unfitting,
    },
    company::{
        Company,
        CompanyError,
    },
    decided::{
        Word,
        Yes,
    },
    holds::Held,
    parts::{
        Joins,
        Linked,
    },
    state::{
        LastVerdict,
        Quoted,
        Standing,
        State,
    },
    tested::Tested,
    verdict::Writer,
};

pub use asks::{
    Asked,
    Asks,
};
pub use files::{
    Files,
    FilesRoute,
    HeadFiles,
};
pub use trunk::Trunk;

mod approval;
mod asks;
mod files;
pub mod local;
mod trunk;

/// What keeps a request from merging inside another one.
pub(crate) enum PartStop {
    /// A member holds it.
    Held(HeldPr),
    /// A task that links it asks the owner about its merge.
    AsksOwner {
        /// The request.
        part: PullRequestRef,
        /// Why.
        why: Critical,
    },
    /// The owner's stop holds a row it is for, or no row is named for it.
    Stopped {
        /// The request.
        part: PullRequestRef,
        /// The stop, in words.
        hold: String,
    },
}

impl PartStop {
    /// The stop it is for `pr`, which joins it.
    fn of_joint(&self, pr: &PullRequestRef) -> Stop {
        match self {
            PartStop::Held(_) => {
                Stop::new(StopKind::Held, format!("{pr} joins a held request: {self}"))
            }
            PartStop::Stopped { .. } => Stop::new(
                StopKind::Held,
                format!("{pr} joins a stopped request: {self}."),
            ),
            PartStop::AsksOwner { part, .. } => Stop::new(
                StopKind::Owners(part.clone()),
                format!("{pr} joins a request of {OWNER}'s: {self}."),
            ),
        }
    }
}

impl fmt::Display for PartStop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PartStop::Held(hold) => Held(hold).fmt(f),
            PartStop::AsksOwner { part, why } => {
                write!(f, "{OWNER} merges {part}: {why}")
            }
            PartStop::Stopped { part, hold } => {
                write!(f, "{part} is not merged, all work is {hold}")
            }
        }
    }
}

/// Where a merge is read and who does it.
pub struct Merging<'a, G, A> {
    /// Reads where each PR stands.
    pub github: &'a G,
    /// Starts a merge once, and reads what became of it.
    pub acting: &'a A,
    /// Whom the company names for it.
    pub acts: Acts,
    /// How GitHub is asked again for what it does not tell yet.
    pub again: AskAgain,
    /// Which main branches take no merge while they are red.
    pub trunk: Trunk<'a>,
    /// The check of the files each request's merge makes; none where nothing checks them.
    pub files: Option<&'a dyn HeadFiles>,
    /// What asks something of the company at a merge; none where nothing does.
    pub asks: Option<&'a dyn Asks>,
}

impl<G, A: Acting> Merging<'_, G, A> {
    /// What the merge of `request` asks of the company, answered; none where it asks nothing. Refused without an answer.
    fn asked(&self, request: &MergeRequest) -> Result<Option<Asked>, Refusal> {
        self.asks.map_or(Ok(None), |asks| asks.lets(request))
    }

    /// What became of `act` once `doer` started it, asked again while GitHub may still tell; with what the start itself
    /// met, where GitHub didn't tell at once.
    fn started(&self, act: &Act, doer: &Doer, before: &Before) -> (Seen, Option<String>) {
        let mut seen = self.acting.start(act, doer, before);
        let Seen::Unknown {
            why,
            until: Some(_),
        } = &seen
        else {
            return (seen, None);
        };
        let first = why.clone();
        self.again.until(|| {
            seen = self.acting.seen(act, before, None);
            !matches!(seen, Seen::Unknown { until: Some(_), .. })
        });
        (seen, Some(first))
    }
}

/// How a request merges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeWay {
    /// The method.
    pub method: AskedMethod,
    /// Whether it is a joint request.
    pub joint: Joint,
    /// The open request on its branch for which it merges by a merge commit; none where it does so anyway or may not.
    pub above: Option<PullRequestRef>,
}

/// Whether a request is a joint one, which a person merges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joint {
    /// It is none.
    No,
    /// It is one, and the requests that it joins, if any, count as merged with it.
    Whole,
    /// It is one whose repository allows no merge commit, so none of the requests that it joins counts as merged.
    Unmerged,
}

/// One merge `co pr merge` is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRequest {
    /// The PR.
    pub pr: PullRequestRef,
    /// The head to merge.
    pub sha: Sha,
    /// The test runs `build/approvals.toml` asks for that the words of its merge line leave out; none without a line that
    /// tells, and then each run the table asks for the files it changes counts as left out.
    pub unnamed: Option<Vec<String>>,
    /// What its merger read of it, as the refusal of an earlier call printed it.
    pub read: Option<Reading>,
    /// The decision that records the owner's yes to it, where the merge is the owner's.
    pub decision: Option<DecisionId>,
    /// The merged request that it takes back, by that yes.
    pub reverts: Option<PullRequestRef>,
}

impl MergeRequest {
    /// The merge of `pr` at `sha` by itself, of which nobody read anything and whose test runs nobody has to name.
    pub(crate) fn at(pr: PullRequestRef, sha: Sha) -> MergeRequest {
        MergeRequest {
            pr,
            sha,
            unnamed: Some(Vec::new()),
            read: None,
            decision: None,
            reverts: None,
        }
    }

    /// Whether `other` asks the same merge, whatever their lines tell.
    pub fn is(&self, other: &MergeRequest) -> bool {
        self.pr == other.pr && self.sha == other.sha
    }

    /// Takes what another line of the same merge names, `unnamed` being what that one leaves out: a run counts as left
    /// out where both leave it out.
    pub fn joined(&mut self, unnamed: Option<Vec<String>>) {
        self.unnamed = match (self.unnamed.take(), unnamed) {
            (Some(mine), Some(other)) => {
                Some(mine.into_iter().filter(|run| other.contains(run)).collect())
            }
            (mine, other) => mine.or(other),
        };
    }

    /// The look its merger read, at `now`; none for a moment that has not come, which no look had.
    fn look(&self, now: At) -> Option<At> {
        self.read.map(|read| read.at).filter(|read| *read <= now)
    }

    /// The decision its merger read, beside what stopped an earlier call.
    fn read_decision(&self) -> Option<DecisionId> {
        self.read.and_then(|read| read.decision)
    }
}

/// Whose merge the merge table makes one, as a member reads it.
pub(crate) trait WhoseMerge {
    /// Who merges `pr` and why, as a sentence.
    fn whose_merge(&self, pr: &PullRequestRef) -> String;
}

impl WhoseMerge for Critical {
    fn whose_merge(&self, pr: &PullRequestRef) -> String {
        let table = match self {
            Critical::Task(_) | Critical::Handed(_) => "",
            _ => " (build/approvals.toml)",
        };
        format!("{OWNER} merges {pr}{table}: {self}.")
    }
}

impl WhoseMerge for LeftToManager {
    fn whose_merge(&self, pr: &PullRequestRef) -> String {
        format!(
            "A {} merges {pr} (build/approvals.toml): {self}.",
            called(MANAGER)
        )
    }
}

/// What the merger of a request read, `<moment>` or `<moment>,<decision>`: what stopped the call that printed it stops the
/// next one no more, and what came at that moment or later does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// When that call read the request.
    pub at: At,
    /// The decision it showed, for one that does not link the request.
    pub decision: Option<DecisionId>,
}

/// Why a text is no [`Reading`].
#[derive(Debug, Error)]
pub enum ReadingError {
    /// Its moment does not read.
    #[error(transparent)]
    At(#[from] AtError),
    /// Its decision does not read.
    #[error(transparent)]
    Decision(#[from] RowIdError),
}

impl From<At> for Reading {
    fn from(at: At) -> Reading {
        Reading { at, decision: None }
    }
}

impl FromStr for Reading {
    type Err = ReadingError;

    fn from_str(text: &str) -> Result<Reading, ReadingError> {
        let Some((at, decision)) = text.split_once(',') else {
            return Ok(Reading::from(text.parse::<At>()?));
        };
        Ok(Reading {
            at: at.parse()?,
            decision: Some(decision.parse()?),
        })
    }
}

impl fmt::Display for Reading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.at)?;
        match self.decision {
            Some(decision) => write!(f, ",{decision}"),
            None => Ok(()),
        }
    }
}

/// What lifts a [`Stop`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopKind {
    /// GitHub merges it only once this has changed: the PR or its base.
    ForGood,
    /// Its author solves the conflict with its base: the owner's press waits for that.
    Conflict,
    /// A rule of the branch, which GitHub lets some accounts pass: the owner's press asks it to.
    Rule,
    /// GitHub calls it blocked, and its checks deny that ([`Standing::denies_block`]): the start of its merge asks with
    /// the login that merges, and stops where a rule does hold it back.
    Denied,
    /// Its author marks it ready.
    Draft,
    /// Who holds it, or the manager, lets it go.
    Held,
    /// The lints have not looked at its last commit: it waits for that by itself.
    Unread,
    /// Its author mends what the lints refuse there, or what keeps them from reading it.
    Lints,
    /// The company's own rule, which the owner's press passes.
    Company,
    /// A person who asked for changes on GitHub lifts that there.
    Veto {
        /// Whether a rule of the branch counts it, so that the owner's press asks GitHub to pass it.
        by_rule: bool,
    },
    /// The owner merges this request, which it joins: their press or their recorded yes passes it.
    Owners(PullRequestRef),
    /// The approval GitHub asks for.
    Approval,
    /// Its author or a reviewer compares the other side of a bond of its rows as that stands now.
    Bond(Compares),
    /// An approve of each review group its change needs. `co pr merge` tells it and merges.
    Review,
    /// A team lead sends the coworker who opened it what they are owed: the findings and the answers to their words.
    Owed,
    /// A test run the repo asks for its files is named. `co pr merge` tells it and merges.
    Run,
    /// Whoever merges reads it.
    ToRead,
    /// Whoever merges reads which checks failed or still run.
    Checks,
    /// A check failed or still runs that no rule requires, and each that one requires passed. `co pr merge` tells it and
    /// merges.
    Beside,
}

impl StopKind {
    /// Who lifts a stop of this kind.
    fn mover(&self) -> Mover {
        match self {
            StopKind::Draft => Mover::Author(Does::Finish),
            StopKind::Conflict => Mover::Author(Does::Solve),
            StopKind::Lints | StopKind::Beside => Mover::Author(Does::Mend),
            StopKind::Veto { .. } => Mover::Author(Does::Answer),
            StopKind::ForGood
            | StopKind::Rule
            | StopKind::Denied
            | StopKind::Bond(Compares::Author) => Mover::Author(Does::Clear),
            StopKind::Run => Mover::Author(Does::HandIn),
            StopKind::Held => Mover::Holder,
            StopKind::Unread => Mover::Nobody(Comes::Lints),
            StopKind::Review | StopKind::Bond(Compares::Reviewer(_)) => {
                Mover::Reviewers(Vec::new())
            }
            StopKind::Owners(_) => Mover::Owner,
            StopKind::Company
            | StopKind::ToRead
            | StopKind::Checks
            | StopKind::Owed
            | StopKind::Approval => Mover::Merger,
        }
    }

    /// The request whose merge is the owner's, where that is the stop.
    fn owners(&self) -> Option<&PullRequestRef> {
        match self {
            StopKind::Owners(part) => Some(part),
            _ => None,
        }
    }

    /// Whether the company's review round is not finished while it stands, or gives no approval on GitHub yet. What GitHub's
    /// own rules lack, what a merger alone reads and whose the merge is say nothing of the round.
    pub(crate) fn keeps_approval(&self) -> bool {
        match self {
            StopKind::ForGood
            | StopKind::Draft
            | StopKind::Held
            | StopKind::Unread
            | StopKind::Lints
            | StopKind::Company
            | StopKind::Veto { .. }
            | StopKind::Bond(_)
            | StopKind::Owed
            | StopKind::Review => true,
            StopKind::Conflict
            | StopKind::Rule
            | StopKind::Denied
            | StopKind::Owners(_)
            | StopKind::Approval
            | StopKind::Run
            | StopKind::ToRead
            | StopKind::Checks
            | StopKind::Beside => false,
        }
    }

    /// Whether it keeps `co pr merge` from merging until it is lifted: a merger lifts what is to be read by reading it,
    /// and what is only told lifts nothing.
    fn stands(&self) -> bool {
        !matches!(
            self,
            StopKind::Denied
                | StopKind::Review
                | StopKind::Run
                | StopKind::ToRead
                | StopKind::Checks
                | StopKind::Beside
        )
    }
}

/// What a request lacks whose last commit the lints have not looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unlinted {
    /// Their word alone: whoever merges it lifts all else by the merge.
    Alone,
    /// Something else too.
    Beside,
}

/// One thing that keeps a PR from merging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    /// What lifts it.
    pub kind: StopKind,
    /// What it is, as `co pr merge` prints it.
    pub why: String,
    /// Who lifts it, where its cause says more than its kind.
    by: Option<Mover>,
    /// How many answers of its author a reviewer has still to judge, where that is what it lacks.
    answers: usize,
    /// The part of `why` that stays while it stands; none where that is all of it.
    fault: Option<String>,
}

/// What the checks of a request still owe.
struct OwedChecks {
    /// What is wrong with those that ended, or that some run.
    fault: String,
    /// Those that run beside a fault.
    running: Vec<String>,
}

impl fmt::Display for OwedChecks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.fault)?;
        if !self.running.is_empty() {
            write!(f, "; still running: {}", self.running.join(", "))?;
        }
        Ok(())
    }
}

impl Stop {
    pub(crate) fn new(kind: StopKind, why: String) -> Stop {
        Stop {
            kind,
            why,
            by: None,
            answers: 0,
            fault: None,
        }
    }

    /// The stop of this `kind` for what the checks owe.
    fn checks(kind: StopKind, owed: OwedChecks) -> Stop {
        Stop {
            fault: Some(owed.fault.clone()),
            ..Stop::new(kind, owed.to_string())
        }
    }

    /// The part of `why` that stays while it stands.
    pub(crate) fn fault(&self) -> &str {
        self.fault.as_deref().unwrap_or(&self.why)
    }

    /// The same, which `mover` lifts; as its kind says where there is none.
    fn by(self, mover: impl Into<Option<Mover>>) -> Stop {
        Stop {
            by: mover.into(),
            ..self
        }
    }

    /// Who lifts it.
    pub fn mover(&self) -> Mover {
        self.by.clone().unwrap_or_else(|| self.kind.mover())
    }

    /// How many answers of its author wait for a reviewer's judgement; 0 where it lacks something else.
    pub(crate) fn answers(&self) -> usize {
        self.answers
    }

    /// Whether it lacks an approve that a reviewer gives, or their judgement of an answer, which they give with an
    /// approve. An answer that its author owes is a stop of the same kind, and is the author's.
    pub(crate) fn is_an_approve(&self) -> bool {
        self.kind == StopKind::Review && matches!(self.by, Some(Mover::Reviewers(_)))
    }

    /// Its author has not marked `pr` ready.
    fn draft(pr: &PullRequestRef) -> Stop {
        let why = format!("{pr} is a draft: its author marks it ready.");
        Stop::new(StopKind::Draft, why)
    }

    fn company(why: String) -> Stop {
        Stop::new(StopKind::Company, why)
    }

    /// The refusal of `pr`'s merge by `stops`, which `looked` read: the first one reading does not lift, else all of
    /// them to be read. None without one of either.
    fn refusal(stops: &[Stop], pr: &PullRequestRef, looked: Reading) -> Option<Refusal> {
        if let Some(stop) = stops.iter().find(|stop| stop.kind.stands()) {
            return Some(Refusal::new(stop.why.clone()));
        }
        let to_read = stops
            .iter()
            .filter(|stop| matches!(stop.kind, StopKind::ToRead | StopKind::Checks));
        let why: Vec<&str> = to_read.map(|stop| stop.why.as_str()).collect();
        (!why.is_empty()).then(|| {
            Refusal::new(format!(
                "{pr} is not merged.\n{}\nRead each, then add --read {looked}.",
                why.join("\n")
            ))
        })
    }
}

/// A request with where its PR stood and whether it may merge.
struct Looked<'r> {
    request: &'r MergeRequest,
    state: Option<State>,
    mergeable: Result<Mergeable<'r>, CompanyError>,
}

/// A PR `co pr merge` may merge, every check passed.
#[derive(Clone, Debug)]
pub struct Mergeable<'a> {
    request: &'a MergeRequest,
    method: MergeMethod,
    /// The branch it goes into, as its merge was judged.
    base: String,
    /// What the merge tells beside itself, a line each.
    told: Vec<String>,
    /// The owner's yes, where the merge is theirs.
    yes: Option<Yes>,
    /// The task that links it and the facts its pinned line moves on, where all four hold.
    pinned: Option<(String, Proven)>,
}

impl Mergeable<'_> {
    /// Has whom `by` names merge it, once `stopped` finds nothing after the last look at GitHub.
    fn merge<G, A: Acting>(
        self,
        by: &Merging<'_, G, A>,
        stopped: impl FnOnce(MergeMethod, Option<&Yes>) -> Result<Option<Yes>, Refusal>,
    ) -> Result<Merged, Refusal> {
        let MergeRequest {
            pr, sha, reverts, ..
        } = self.request;
        let act = Act::Merge {
            pr: pr.clone(),
            head: sha.clone(),
            base: self.base,
            how: self.method,
            approves: false,
        };
        let doer = by.acts.of_member(act.kind(), act.repo());
        let refused = |why: ActError| Refusal::new(format!("{pr} is not merged: {why}."));
        if let Some(undone) = reverts {
            let said = self.yes.as_ref().filter(|yes| !yes.links).map(|yes| yes.at);
            by.acting
                .takes_back(&act, &TakenBack { undone, said })
                .map_err(refused)?;
        }
        // The owner's word for a revert passes what their press does.
        let before = by
            .acting
            .before(&act, doer, reverts.is_some())
            .map_err(refused)?;
        if before.draft {
            return Err(Refusal::new(Stop::draft(pr).why));
        }
        let yes = stopped(self.method, self.yes.as_ref())?;
        let (seen, first) = by.started(&act, doer, &before);
        match seen {
            Seen::Done { by, .. } => Ok(Merged {
                method: self.method,
                by,
                told: self.told,
                yes,
                approved: false,
                trunk: None,
                files: None,
            }),
            Seen::NotDone { why } | Seen::Waits { why, .. } => {
                Err(Refusal::new(format!("{pr} is not merged as asked: {why}.")))
            }
            Seen::Unknown { why, .. } | Seen::Runs { link: why, .. } => {
                // What the start itself met, which no later look tells.
                let first = first.filter(|first| *first != why);
                let met = first
                    .map(|first| format!("{first}; then: {why}"))
                    .unwrap_or(why);
                let met: Vec<&str> = met.split_whitespace().collect();
                Err(Refusal::new(format!(
                    "whether {pr} merged is not known: {}. `co pr state {pr}` tells.",
                    met.join(" ").trim_end_matches('.')
                )))
            }
        }
    }
}

/// How a PR merged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    /// The method.
    pub method: MergeMethod,
    /// Whose login GitHub shows for it.
    pub by: Option<String>,
    /// A line for each test run the repo asks for its files that nothing names, and one for the checks that failed or
    /// still run and that no rule requires; and that what it joins does not count as merged, where that is so.
    pub told: Vec<String>,
    /// The owner's yes it merged by; none for a merge that was the company's.
    pub yes: Option<Yes>,
    /// Whether it was approved from the owner's account just before.
    pub approved: bool,
    /// What [`Trunk`] tells of the branch it went into.
    pub trunk: Option<String>,
    /// What [`HeadFiles`] tells of the files it made, where that did not stop it.
    pub files: Option<String>,
}

/// What became of one request.
#[derive(Debug)]
pub struct Attempt<'a> {
    /// The request.
    pub request: &'a MergeRequest,
    /// Where its PR stood at the look that judged it; none when it did not read.
    pub state: Option<State>,
    /// How it merged, or why it did not.
    pub merged: Result<Merged, Refusal>,
    /// Whether whoever asked may merge it, and nothing kept it but that the lints have not looked at its last commit.
    pub unread: bool,
}

impl State {
    /// Each reviewer's last verdict, but for those given beside the seats.
    pub(crate) fn counted(&self) -> impl Iterator<Item = &LastVerdict> {
        let last = self.reviews.iter().flat_map(|(_, verdicts)| verdicts);
        last.filter(|verdict| verdict.counts())
    }

    /// The points of the repo's people a merger answers or reads first: each written or edited since the last approval, and every
    /// one where no reviewer approved; those `seen` holds for are left out.
    /// On a coworker's request the owner's alone: what is owed there to anybody else is a stop of its own.
    fn open_points(&self, seen: impl Fn(At) -> bool) -> Vec<&Note> {
        let approved = self
            .counted()
            .filter(|verdict| verdict.decision == Decision::Approve)
            .map(|verdict| verdict.at)
            .max();
        let notes = self.standing.activity.notes.iter();
        notes
            .filter(|note| {
                note.asks()
                    && (!self.is_coworkers || note.author.is_owner())
                    && approved.is_none_or(|approved| note.since() > approved)
                    && !seen(note.since())
            })
            .collect()
    }

    /// The reviewers whose last verdict asks for changes, each with the head it judged, but for those `seen` holds for.
    fn objections(&self, seen: impl Fn(At) -> bool) -> Option<String> {
        let named: Vec<String> = self
            .counted()
            .filter(|verdict| verdict.decision == Decision::Changes && !seen(verdict.at))
            .map(
                |verdict| match verdict.sha.as_ref() == Some(&self.standing.ci.head) {
                    true => format!("{} {} at this head", verdict.role, verdict.by),
                    false => format!("{} {} at an older head", verdict.role, verdict.by),
                },
            )
            .collect();
        (!named.is_empty()).then(|| named.join(", "))
    }

    /// Whether the manager holds the merge: their last verdict asks for changes at the PR's head.
    fn held(&self) -> bool {
        self.counted()
            .any(|verdict| verdict.holds(&self.standing.ci.head))
    }

    /// Why `pr` is no longer open at `head`; none while it is.
    pub(crate) fn left(&self, pr: &PullRequestRef, head: &Sha) -> Option<String> {
        let Standing { ci, merge, .. } = &self.standing;
        match merge.state {
            PrState::Open if ci.head == *head => None,
            PrState::Open => Some(format!(
                "{pr} is at {}, not {head}: read what changed first.",
                ci.head
            )),
            PrState::Merged | PrState::Closed => {
                Some(format!("{pr} is {}.", merge.state))
            }
        }
    }

    /// What whoever merges reads first, but for what came before the look they `read`.
    pub(crate) fn unread(&self, read: Option<At>) -> impl Iterator<Item = String> {
        let seen = |at: At| read.is_some_and(|read| at < read);
        let points: String = self
            .open_points(seen)
            .into_iter()
            .map(|note| Quoted(note).to_string())
            .collect();
        let points = (!points.is_empty())
            .then(|| format!("open points of the repo's people:\n{}", points.trim_end()));
        let objections = self.objections(seen);
        let objections =
            objections.map(|reviewers| format!("still asking for changes: {reviewers}"));
        [points, objections].into_iter().flatten()
    }

    /// What its checks still owe, but for what came before the look they `read`.
    fn unread_checks(&self, read: Option<At>) -> Option<OwedChecks> {
        // Any look read a check GitHub gives no time for.
        self.owed_checks()
            .filter(|_| match self.standing.ci.last_owed {
                Some(owed) => read.is_none_or(|read| owed >= read),
                None => read.is_none(),
            })
    }

    /// What the checks still owe: the failed ones by name, those that GitHub never started apart and those billing kept from
    /// starting aside, that they failed where GitHub names none, or that some run.
    fn owed_checks(&self) -> Option<OwedChecks> {
        let ci = &self.standing.ci;
        let (unstarted, failed): (Vec<&str>, Vec<&str>) = ci
            .failing
            .iter()
            .filter(|name| !ci.refused.contains(name))
            .map(String::as_str)
            .partition(|name| ci.unstarted.iter().any(|unstarted| unstarted == name));
        let named = [
            ("these checks failed", failed),
            ("GitHub never started these", unstarted),
        ];
        let owed: Vec<String> = named
            .into_iter()
            .filter(|(_, names)| !names.is_empty())
            .map(|(what, names)| format!("{what}: {}", names.join(", ")))
            .collect();
        let alone = |fault: &str| OwedChecks {
            fault: fault.to_owned(),
            running: Vec::new(),
        };
        match ci.state {
            _ if !owed.is_empty() => Some(OwedChecks {
                fault: owed.join("; "),
                running: ci.running.clone(),
            }),
            _ if ci.red() => {
                Some(alone("its checks failed, and GitHub doesn't say which"))
            }
            Some(RollupState::Pending | RollupState::Expected) => {
                Some(alone("checks still running"))
            }
            _ => None,
        }
    }
}

impl Company<'_, Store> {
    /// Merges each of `requests` on its own as the answer is iterated, in their order: one refused stops no other. Every
    /// PR is read before the first merges. While GitHub works out whether one of them merges it is asked again, and after
    /// that wait every PR is read anew. One that could not merge is read anew once another merged, which may have lifted
    /// what stopped it. Each is read on GitHub once more ahead of its own merge, which the one before it may have given a
    /// conflict, and what the company's store holds against it is read last. `before` hears of each that can merge, and
    /// how, ahead of that last look at the store.
    pub fn merge<'r>(
        &mut self,
        by: Merging<'_, impl GitHub, impl Acting>,
        requests: &'r [MergeRequest],
        before: impl Fn(&MergeRequest, MergeMethod),
    ) -> impl Iterator<Item = Attempt<'r>> {
        let looked = self.settled(&by, requests);
        let mut moved = false;
        looked.into_iter().map(move |looked| {
            let looked = match looked.mergeable {
                Err(_) if moved => self
                    .settled(&by, slice::from_ref(looked.request))
                    .pop()
                    .unwrap_or(looked),
                _ => looked,
            };
            let Looked {
                request,
                state,
                mergeable,
            } = looked;
            let mut unread = false;
            let merged = by.trunk.lets(by.github, request).and_then(|told| {
                let merged = match mergeable {
                    Ok(mergeable) => self.land(&by, mergeable, &before),
                    Err(why) => self
                        .merged_with_approval(&by, request, state.as_ref(), &before)
                        .unwrap_or_else(|| Err(why.into())),
                };
                if let (Err(_), Some(state)) = (&merged, &state)
                    && self.may_merge(&request.pr).is_ok()
                {
                    // What does not read is no reason to build it first.
                    let lacks = self.unlinted(by.github, request, state);
                    unread = matches!(lacks, Ok(Some(Unlinted::Alone)));
                }
                let merged = merged?;
                let trunk = match by.trunk.mends {
                    Some(_) => told.map(|told| self.noted(request, told)),
                    None => told,
                };
                Ok(Merged { trunk, ..merged })
            });
            moved |= merged.is_ok();
            Attempt {
                request,
                state,
                merged,
                unread,
            }
        })
    }

    /// Merges what `mergeable` holds once the files its merge makes pass, or their faults have the owner's yes, and what it
    /// asks of the company is answered: `before` hears how as it is about to start, the answer is kept, then the store is read
    /// last for a stop, and a pinned line that moves on its facts has them written into its thread.
    fn land<G: GitHub, A: Acting>(
        &mut self,
        by: &Merging<'_, G, A>,
        mergeable: Mergeable<'_>,
        before: impl Fn(&MergeRequest, MergeMethod),
    ) -> Result<Merged, Refusal> {
        let request = mergeable.request;
        let (files, over) = self.files_pass(by, request)?;
        let asked = by.asked(request)?;
        let pinned = mergeable.pinned.clone();
        let merged = mergeable.merge(by, |method, yes| {
            // It may take seconds, in which a stop can come.
            before(request, method);
            if let Some((asks, asked)) = by.asks.zip(asked) {
                asks.keeps(&asked).map_err(|why| {
                    let pr = &request.pr;
                    Refusal::new(format!(
                        "{pr} is not merged: its answer is not kept: {why}"
                    ))
                })?;
            }
            let yes = self.unstopped(by.github, request, yes)?;
            if let Some((task_id, proven)) = pinned {
                self.proven(request, &task_id, &proven)?;
            }
            Ok(yes)
        })?;
        let yes = merged.yes.or(over);
        Ok(Merged {
            files,
            yes,
            ..merged
        })
    }

    /// What the check of the files `request`'s merge makes tells, and the owner's yes its faults merge by; refused where
    /// they are faulty and no yes holds.
    pub(crate) fn files_pass<G, A>(
        &self,
        by: &Merging<'_, G, A>,
        request: &MergeRequest,
    ) -> Result<(Option<String>, Option<Yes>), Refusal> {
        match by
            .files
            .map_or(Ok(Files::Elsewhere), |files| files.lets(request))?
        {
            Files::Clean(told) | Files::Pass(told) => Ok((Some(told), None)),
            Files::Elsewhere => Ok((None, None)),
            Files::Faulty(why) => {
                let yes = self.yes_over(request, &request.pr, &why)?;
                Ok((Some(why), Some(yes)))
            }
            Files::Conflicts(why) => Err(Refusal::new(why)),
        }
    }

    /// Writes into the thread of `request`'s PR in `task_id`, as this session, the facts its pinned line moves on.
    fn proven(
        &mut self,
        request: &MergeRequest,
        task_id: &str,
        proven: &Proven,
    ) -> Result<(), CompanyError> {
        let store = self.store;
        store.write(|write| {
            let Writer { role, name, .. } = self.pr_writer(&*write, task_id, None, "")?;
            let message = Message {
                subject: (&request.pr).into(),
                sha: request.sha.clone(),
                role,
                required: proven.groups.clone().into(),
                name,
            };
            self.append(write, task_id, message.into(), Some(&proven.to_string()))?;
            Ok(())
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// [`Company::look`] at each of `requests`, all of them anew once GitHub worked out whether each merges, or the asks
    /// for that are spent.
    fn settled<'r>(
        &mut self,
        by: &Merging<'_, impl GitHub, impl Acting>,
        requests: &'r [MergeRequest],
    ) -> Vec<Looked<'r>> {
        let github = by.github;
        let looked = self.look(github, requests);
        let unsettled: Vec<PullRequestRef> = looked
            .iter()
            .filter(|looked| matches!(looked.mergeable, Err(CompanyError::Unsettled(_))))
            .map(|looked| looked.request.pr.clone())
            .collect();
        if unsettled.is_empty() {
            return looked;
        }
        by.again.until(|| {
            let states = github.merge_states(&unsettled).and_then(Answers::whole);
            states.is_ok_and(|states| {
                states
                    .values()
                    .all(|merge| merge.status != MergeStatus::Unknown)
            })
        });
        self.look(github, requests)
    }

    /// Where the PR of each of `requests` stands now, and whether it may merge.
    fn look<'r>(
        &mut self,
        github: &impl GitHub,
        requests: &'r [MergeRequest],
    ) -> Vec<Looked<'r>> {
        let look = |request: &'r MergeRequest| match self.state(github, &request.pr) {
            Ok(state) => Looked {
                request,
                mergeable: self.mergeable(github, request, &state),
                state: Some(state),
            },
            Err(unread) => Looked {
                request,
                state: None,
                mergeable: Err(unread),
            },
        };
        requests.iter().map(look).collect()
    }

    /// Refused when the store holds what stops `request` by now, though it held nothing when its PR was read, or when
    /// the owner's `yes` it was read with is over by now. The yes it merges by; none where the merge is the company's.
    fn unstopped(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
        yes: Option<&Yes>,
    ) -> Result<Option<Yes>, CompanyError> {
        self.may_merge(&request.pr)?;
        let yes = yes
            .map(|yes| self.named_yes(request, yes.decision, &yes.pr))
            .transpose()?;
        let since = self.unstopped_since(github, request)?;
        Ok(yes.or(since))
    }

    /// The same of all but who merges it: the stop of all work, what the lints say, and whether the yes it was read with
    /// holds.
    pub(crate) fn unstopped_since(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
    ) -> Result<Option<Yes>, CompanyError> {
        let MergeRequest { pr, sha, .. } = request;
        if let Some(stop) = self.stop_of_lints(&pr.clone().into(), sha)? {
            return Err(Refusal::new(stop.why).into());
        }
        let look = request.look(At::from(self.store.as_ref().now()));
        let mut yes = None;
        let listing = self.store.as_ref().tasks()?;
        if let Some(why) = listing.iter().find_map(|task| task.owner_asked_for(pr)) {
            yes = Some(self.yes_over(
                request,
                pr,
                &format!("{OWNER} merges {pr}: {why}."),
            )?);
        }
        let holds = self.holds.on(pr)?.into_iter().map(PartStop::Held);
        let asks_owner = listing.asks_owner();
        let parts = self.stopped_parts(github, request, &Joins::default(), asks_owner)?;
        for stop in holds.chain(parts) {
            let why = format!("Held while the merges ran: {stop}");
            match &stop {
                PartStop::Held(_) | PartStop::Stopped { .. } => {
                    return Err(Refusal::new(why).into())
                }
                PartStop::AsksOwner { part, .. } => {
                    yes = Some(self.yes_over(request, part, &format!("{why}."))?);
                }
            }
        }
        let changes = self
            .reviews(pr)?
            .into_iter()
            .flat_map(|(_, verdicts)| verdicts);
        let mut stops = changes.filter(|verdict| {
            let read = look.is_some_and(|look| verdict.at < look);
            verdict.holds(sha)
                || (verdict.decision == Decision::Changes && verdict.counts() && !read)
        });
        match stops.next() {
            Some(LastVerdict { role, by, .. }) => Err(Refusal::new(format!(
                "{pr} is not merged: {} {by} asked for changes while the merges ran.",
                called(role.as_str())
            ))
            .into()),
            None => match yes
                .as_ref()
                .and_then(|yes| yes.to_read(request.read_decision()))
            {
                Some(why) => {
                    Err(Refusal::new(format!("{pr} is not merged: {why}")).into())
                }
                None => Ok(yes),
            },
        }
    }

    /// What stops the requests that `pr` joins at `sha`, by `joins`. Those are asked for only where a hold may stand, the
    /// owner's stop does or, by `asks_owner`, a task asks the owner at all.
    pub(crate) fn stopped_parts(
        &self,
        github: &impl GitHub,
        MergeRequest { pr, sha, .. }: &MergeRequest,
        joins: &Joins,
        asks_owner: bool,
    ) -> Result<Vec<PartStop>, CompanyError> {
        let staff = self.staff()?;
        if !self.holds.may_be() && staff.hold.is_none() && !asks_owner {
            return Ok(Vec::new());
        }
        let Linked { joined, unseen } = joins.of(github, pr, sha)?;
        if joined.is_empty() && unseen.is_empty() {
            return Ok(Vec::new());
        }
        let listing = self.store.as_ref().tasks()?;
        let stops = |part: &PullRequestRef| -> Result<Vec<PartStop>, CompanyError> {
            let holds = self.holds.on(part)?.into_iter();
            let mut stops: Vec<PartStop> = holds.map(PartStop::Held).collect();
            let asking = listing.iter().find_map(|task| task.owner_asked_for(part));
            stops.extend(asking.map(|why| PartStop::AsksOwner {
                part: part.clone(),
                why,
            }));
            let hold = staff.hold_of_merge(listing.iter(), part);
            stops.extend(hold.map(|hold| PartStop::Stopped {
                part: part.clone(),
                hold: hold.to_string(),
            }));
            Ok(stops)
        };
        for part in unseen {
            if !stops(part)?.is_empty() {
                return Err(Refusal::new(format!(
                    "GitHub shows no {part}, which {pr} links and which may not merge yet."
                ))
                .into());
            }
        }
        let mut stopped = Vec::new();
        for part in joined {
            stopped.extend(stops(part)?);
        }
        Ok(stopped)
    }

    /// Whether this session may merge `request`'s PR now, from `state` and what `github` tells of its reviews and its
    /// files. Refused for a change the owner merges unless `request` names the decision that records their yes, for a
    /// session that is no owner of the merge gate, while the owner's stop of all work stands, and while one of its
    /// [`Company::stops`] stands but a missing review, which the state it read tells, or a test run nothing names, which
    /// its merge tells.
    pub fn mergeable<'r>(
        &self,
        github: &impl GitHub,
        request: &'r MergeRequest,
        state: &State,
    ) -> Result<Mergeable<'r>, CompanyError> {
        let mut yeses = Vec::new();
        yeses.extend(self.yes_by_table(github, request, state)?);
        self.may_merge(&request.pr)?;
        state.holds.as_ref().map_err(Refusal::clone)?;
        let mut stops = self.stops(github, request, state)?;
        if stops
            .iter()
            .all(|stop| stop.kind.owners().is_some() || !stop.kind.stands())
        {
            if let Some(undone) = &request.reverts {
                let why = format!(
                    "Only {OWNER}'s word has {} take back {undone} past a required check.",
                    request.pr
                );
                yeses.push(self.yes_over(request, &request.pr, &why)?);
            }
            for stop in &stops {
                if let Some(part) = stop.kind.owners() {
                    yeses.push(self.yes_over(request, part, &stop.why)?);
                }
            }
            stops.retain(|stop| stop.kind.owners().is_none());
        }
        let to_read = yeses
            .iter()
            .filter_map(|yes| yes.to_read(request.read_decision()));
        stops.extend(to_read.map(|why| Stop::new(StopKind::ToRead, why)));
        // GitHub may name what it works out now beside these.
        let settled = state.standing.merge.status != MergeStatus::Unknown;
        if !settled && !stops.iter().any(|stop| stop.kind.stands()) {
            return Err(CompanyError::Unsettled(request.pr.clone()));
        }
        let looked = Reading {
            at: state.at,
            decision: request
                .decision
                .filter(|_| yeses.iter().any(|yes| !yes.links)),
        };
        if let Some(refusal) = Stop::refusal(&stops, &request.pr, looked) {
            return Err(refusal.into());
        }
        let method = self.method(github, request, state)?;
        let told = stops
            .into_iter()
            .filter(|stop| matches!(stop.kind, StopKind::Run | StopKind::Beside));
        let told = told.map(|stop| stop.why);
        let told = told.chain(state.unmerged_parts(github)?).collect();
        // GitHub's silence here writes no facts: the stops above told it.
        let pinned = match (
            &state.reviews,
            state.pin(github, &self.config.approvals.merge, &NoReviews),
        ) {
            (Some((task_id, _)), Ok(Pin::Proven(proven))) => {
                Some((task_id.clone(), proven.clone()))
            }
            _ => None,
        };
        Ok(Mergeable {
            request,
            method,
            base: state.standing.ci.base.clone(),
            told,
            yes: yeses.pop(),
            pinned,
        })
    }

    /// What the lints keep of `change` at `sha`. That nobody tells is one more reason to wait.
    fn stop_of_lints(
        &self,
        change: &ChangeName,
        sha: &Sha,
    ) -> Result<Option<Stop>, CompanyError> {
        let mut stop = self.lints.stops(change, sha, &UnreadFiles::default());
        // The task's log is read only where a team lead may have let something pass.
        if let Ok(Some(gap)) = &stop
            && gap.is_for_a_lead()
        {
            stop = self
                .lints
                .stops(change, sha, &self.lints_passed(change, sha)?);
        }
        let (kind, why) = match stop {
            Ok(None) => return Ok(None),
            Ok(Some(Gap::Author(why))) => (StopKind::Lints, why),
            Ok(Some(gap)) => (StopKind::Unread, gap.told(change)),
            Err(why) => (StopKind::Unread, why.to_string()),
        };
        let why = format!("{change} does not merge yet: {why}");
        Ok(Some(Stop::new(kind, why)))
    }

    /// What `request`'s PR lacks at its last commit by `state` and what `github` tells; none once the lints looked there. A
    /// merger reads open points and gives the approval, and a check that no rule requires holds no merge.
    pub(crate) fn unlinted(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
        state: &State,
    ) -> Result<Option<Unlinted>, CompanyError> {
        let unread = |stop: &Stop| stop.kind == StopKind::Unread;
        let of_lints = self.stop_of_lints(&request.pr.clone().into(), &request.sha)?;
        if !of_lints.as_ref().is_some_and(unread) {
            return Ok(None);
        }
        if state.standing.merge.status == MergeStatus::Unknown {
            return Ok(Some(Unlinted::Beside));
        }
        let passes = state.standing.ci.passes_the_rules();
        let stops = self.stops(github, request, state)?;
        let alone = stops.iter().all(|stop| match stop.kind {
            StopKind::Unread
            | StopKind::ToRead
            | StopKind::Approval
            | StopKind::Beside => true,
            StopKind::Denied => passes,
            _ => false,
        });
        Ok(Some(match alone {
            true => Unlinted::Alone,
            false => Unlinted::Beside,
        }))
    }

    /// All that keeps `request`'s PR from merging, whoever merges it, from `state` and what `github` tells of its
    /// reviews; refused where GitHub did not tell its files, by which it needs them. It is not open or at another head than `state`'s, and then nothing else is told; it is a draft,
    /// stacked, held by a member or joins a request that is, or goes into a branch that is not the repo's default;
    /// GitHub blocks it; a person's changes request or the manager's changes at its head stand; a review group its
    /// change needs has not approved it, but for a pinned line that asks none, on facts GitHub tells now; no merge line
    /// names a test run the repo asks for its files; its author has not compared the other side of a bond as it
    /// stands now, or no reviewer has. To be read, and left out where it is older than the moment `request` names: open
    /// points, a reviewer's standing changes, and checks that failed or still run.
    pub fn stops(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
        state: &State,
    ) -> Result<Vec<Stop>, CompanyError> {
        let MergeRequest { pr, sha, .. } = request;
        let Standing { ci, merge, .. } = &state.standing;
        if let Some(why) = state.left(pr, sha) {
            return Ok(vec![Stop::new(StopKind::ForGood, why)]);
        }
        if let Some(why) = state.unlisted.get() {
            let why = format!(
                "which reviews {pr} needs is not known, its files were not read: {why}"
            );
            return Err(Refusal::new(why).into());
        }
        let mut stops = Vec::new();
        if ci.draft {
            stops.push(Stop::draft(pr));
        }
        let holds = state.holds.iter().flatten();
        stops.extend(holds.map(|hold| Stop::new(StopKind::Held, Held(hold).to_string())));
        stops.extend(
            self.stopped_parts(github, request, &state.joins, state.asks_owner)?
                .iter()
                .map(|stop| stop.of_joint(pr)),
        );
        // What the lints keep of a draft its author hears from `gh pr ready`.
        if !ci.draft {
            stops.extend(self.stop_of_lints(&pr.clone().into(), sha)?);
        }
        if state.held() {
            let why = format!(
                "the {} asked for changes on {pr} that aren't made yet.",
                called(MANAGER)
            );
            stops.push(Stop::company(why).by(Mover::Author(Does::Answer)));
        }
        let reviews = github.reviews(pr)?;
        let vetoers = GitHubReview::vetoers(&reviews);
        let mut by_rule = false;
        // An unstable PR merges: its checks are read below.
        for blocked in merge.blocks().filter(|blocked| *blocked != Blocked::CiRed) {
            let why = format!("{pr} does not merge: {blocked}.");
            match blocked {
                Blocked::After(base) => {
                    let why = format!("{pr} merges after {base}, its base.");
                    let other = Mover::Nobody(Comes::Other(base));
                    stops.push(Stop::company(why).by(other));
                }
                Blocked::OtherBase => {
                    let why = format!(
                        "{pr} would merge into {}, not the repo's default branch: retarget it first.",
                        ci.base
                    );
                    stops.push(Stop::company(why).by(Mover::Author(Does::Clear)));
                }
                Blocked::Draft if ci.draft => {} // told above
                // Read below.
                Blocked::RequiredCheck
                    if request.reverts.is_some()
                        && ci.required_checks() != RequiredChecks::Passed => {}
                // A revert's start passes what the rules hold back, so it stops here.
                Blocked::RequiredCheck
                    if request.reverts.is_none() && state.standing.denies_block() =>
                {
                    stops.push(Stop::new(StopKind::Denied, why));
                }
                Blocked::ChangesRequested if !vetoers.is_empty() => by_rule = true, /* told below, by name */
                Blocked::NeedsApproval => stops.push(Stop::new(StopKind::Approval, why)),
                Blocked::Draft => stops.push(Stop::new(StopKind::Draft, why)),
                Blocked::Behind | Blocked::RequiredCheck | Blocked::ChangesRequested => {
                    let by = match blocked {
                        Blocked::RequiredCheck => state.standing.checks_mover(),
                        _ => None,
                    };
                    stops.push(Stop::new(StopKind::Rule, why).by(by));
                }
                Blocked::Conflicts => stops.push(Stop::new(StopKind::Conflict, why)),
                Blocked::CiRed => {
                    stops.push(Stop::new(StopKind::ForGood, why));
                }
            }
        }
        if !vetoers.is_empty() {
            let why = format!(
                "{} asked for changes on {pr}; each lifts it on GitHub first.",
                vetoers.join(", ")
            );
            stops.push(Stop::new(StopKind::Veto { by_rule }, why));
        }
        let untested = ci.untested();
        if !untested.is_empty() {
            let why = format!("{pr} is {}.", RequiredChecks::Untested(untested));
            stops.push(Stop::company(why).by(Mover::Nobody(Comes::Checks)));
        }
        if let Some(Tested::Owed(why)) = &state.tests {
            let why = format!("{pr} does not merge yet: {why}");
            stops.push(Stop::company(why).by(Mover::Author(Does::Clear)));
        }
        if state.reviews.is_some() {
            // Read again at the merge, where the store's reviews are not at hand.
            let pin = || state.pin(github, &self.config.approvals.merge, &NoReviews);
            let lacks = state.approved.lacks_beside(pin);
            if let Some(lacks) = lacks {
                let yes = self.asks_a_yes(&pr.clone().into(), sha)?;
                let why = format!("{pr} has {lacks}.{yes}");
                let by = state.approved.mover(state.at);
                stops.push(Stop::new(StopKind::Review, why).by(by));
            }
        }
        // The daemon reads the checks and the facts at the merge, and asks for the reviews where a fact fails there.
        let table = &self.config.approvals.merge;
        if let Some(moves) = state.approved.said.version(table, &pr.repo)
            && self.session.id != WATCHER
        {
            let version = Commit {
                repo: moves.of.clone(),
                rev: moves.to.clone(),
            };
            if let Err(error) = version.prove(github) {
                let why = format!("{pr} has no review, and {error}.");
                stops.push(Stop::company(why).by(Mover::Nobody(Comes::Checks)));
            }
            let fact = match state.unfit(github, table, &NoReviews) {
                Ok(fact) => fact.map(str::to_owned),
                // It stops this merge, and the next look reads it again.
                Err(UnfitError::Unread(why)) => Some(why),
                Err(UnfitError::GitHub(error)) => return Err(error.into()),
            };
            if let Some(fact) = fact {
                stops.push(Stop::company(format!("{pr} has no review, and {fact}.")));
            }
        }
        stops.extend(self.owes_a_coworker(github, state, pr)?);
        let runs = self.unnamed(github, request, state)?.into_iter();
        stops.extend(runs.map(|why| Stop::new(StopKind::Run, why)));
        stops.extend(
            state
                .unread(request.look(state.at))
                .map(|why| Stop::new(StopKind::ToRead, why)),
        );
        let ci = &state.standing.ci;
        let kind = match ci.passes_the_rules() {
            true => StopKind::Beside,
            false => StopKind::Checks,
        };
        let checks = state.unread_checks(request.look(state.at));
        let by = state.standing.checks_mover();
        stops.extend(checks.map(|owed| Stop::checks(kind, owed).by(by)));
        // Read last and only where nothing else stops it for sure, since an unread head is read from GitHub.
        let may_pass = stops
            .iter()
            .all(|stop| matches!(stop.kind, StopKind::Checks | StopKind::Beside));
        if let (true, Some((task_id, _))) = (may_pass, &state.reviews) {
            let at = AskedAt {
                task_id,
                pr,
                sha,
                callers: &NoCallers,
                linted: None,
                kept: None,
            };
            let unjudged = self.unjudged(github, at)?;
            stops.extend(unjudged.map(|waits| Stop {
                answers: waits.answers,
                ..Stop::new(StopKind::Review, format!("{}.", waits.why)).by(waits.by)
            }));
            let unfitting = self.unfitting(github, at)?;
            stops.extend(unfitting.into_iter().map(|Unfitting { why, by }| {
                Stop::new(StopKind::Bond(by), format!("{why}."))
            }));
        }
        Ok(stops)
    }

    /// That the coworker who opened `pr` is still owed something; none for any other request.
    fn owes_a_coworker(
        &self,
        github: &impl GitHub,
        state: &State,
        pr: &PullRequestRef,
    ) -> Result<Option<Stop>, CompanyError> {
        let Some((task_id, _)) = state.reviews.as_ref().filter(|_| state.is_coworkers)
        else {
            return Ok(None);
        };
        let task = self.store.as_ref().load(task_id)?;
        let owed = task.owed(pr, &github.spoken(pr)?).len();
        Ok((owed > 0).then(|| {
            let what = match owed {
                1 => "one thing",
                _ => "several things",
            };
            let why = format!(
                "the coworker who opened {pr} is still owed {what}: a team lead sends them the findings and the answers with \
                 `co pr reply {pr}`."
            );
            Stop::new(StopKind::Owed, why)
        }))
    }

    /// A line for each test run the merge table asks for the files `request`'s PR changes that no merge line names. The
    /// files are read only for a request whose line does not tell, in a repo the table asks one of. A list GitHub cuts
    /// asks none: its merge is the owner's, whatever it changes.
    fn unnamed(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
        state: &State,
    ) -> Result<Vec<String>, CompanyError> {
        let MergeRequest { pr, unnamed, .. } = request;
        let table = &self.config.approvals.merge;
        let runs = match unnamed {
            Some(runs) => runs.clone(),
            None if !table.asks_runs(&pr.repo) => Vec::new(),
            None => match state.files(github)? {
                None => Vec::new(),
                Some(files) => {
                    let paths: Vec<&str> =
                        files.iter().flat_map(FileDiff::paths).collect();
                    table.unnamed_runs(&pr.repo, &paths, "")
                }
            },
        };
        let line = |run| {
            format!(
                "no merge line given holds the words `{run}`, the run build/approvals.toml asks for the files {pr} changes."
            )
        };
        Ok(runs.into_iter().map(line).collect())
    }

    /// How `request`'s PR merges, as [`Company::method_asked`] tells it. Refused where its repo allows no such merge.
    pub(crate) fn method(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
        state: &State,
    ) -> Result<MergeMethod, CompanyError> {
        let (repo, merge) = (&request.pr.repo, &state.standing.merge);
        let is_whole =
            || Ok(state.is_joint(github)? || self.above(github, &request.pr)?.is_some());
        let asked = self.method_asked(repo, merge.methods, is_whole)?;
        let method = merge.methods.choose(asked, merge.rebaseable);
        let refused = || {
            Refusal::new(format!(
                "{repo} allows no {asked}; build/approvals.toml asks for one."
            ))
        };
        Ok(method.ok_or_else(refused)?)
    }

    /// The method that a request of `repo` asks for, which allows `allowed`: one that lands whole takes a merge commit where
    /// it may. A joint one does, since only then does what it joins count as merged, and so does one below another.
    fn method_asked(
        &self,
        repo: &Repo,
        allowed: MergeMethods,
        is_whole: impl FnOnce() -> Result<bool, CompanyError>,
    ) -> Result<AskedMethod, CompanyError> {
        Ok(match allowed.merge && is_whole()? {
            true => AskedMethod::Merge,
            false => self.config.approvals.merge.method_of(repo),
        })
    }

    /// An open request of the repository's own whose base is the branch of `pr`, in a repository whose members hear which
    /// branch to begin on. An approve counts while the base holds the commit that it was given on, and the main branch holds
    /// that of `pr` after a merge commit alone.
    fn above(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<Option<PullRequestRef>, CompanyError> {
        if !MainRow::told_ahead(self.build)?.contains(&pr.repo) {
            return Ok(None);
        }
        let open = github.open_pulls(&pr.repo)?;
        let Some(own) = open.iter().find(|one| one.pr == *pr && !one.fork) else {
            return Ok(None);
        };
        let above = open.iter().find(|one| !one.fork && one.base == own.branch);
        Ok(above.map(|one| one.pr.clone()))
    }

    /// How `pr` merges at `sha`, as its merge line tells it.
    pub fn way(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        sha: &Sha,
    ) -> Result<MergeWay, CompanyError> {
        let joins = !Joins::default().of(github, pr, sha)?.joined.is_empty();
        let is_joint = joins || self.is_of_several(&self.store.as_ref().tasks()?, pr)?;
        let above = match is_joint {
            true => None,
            false => self.above(github, pr)?,
        };
        if !is_joint && above.is_none() {
            return Ok(MergeWay {
                method: self.config.approvals.merge.method_of(&pr.repo),
                joint: Joint::No,
                above: None,
            });
        }
        let states = github.merge_states(slice::from_ref(pr))?.whole()?;
        let state = states.get(pr).ok_or_else(|| {
            Refusal::new(format!("GitHub shows no merge state of {pr}."))
        })?;
        Ok(MergeWay {
            method: self.method_asked(&pr.repo, state.methods, || Ok(true))?,
            joint: match is_joint {
                false => Joint::No,
                true if joins && !state.methods.merge => Joint::Unmerged,
                true => Joint::Whole,
            },
            above: above.filter(|_| state.methods.merge),
        })
    }

    /// The owner's yes by which `request` merges, where the merge table leaves its PR to them: for a file it changes,
    /// unless `state` holds the check an approve at the head lifts that with, or because GitHub lists only some of them.
    /// None where the company merges it, or a manager, who alone does.
    pub(crate) fn yes_by_table(
        &self,
        github: &impl GitHub,
        request: &MergeRequest,
        state: &State,
    ) -> Result<Option<Yes>, CompanyError> {
        let pr = &request.pr;
        match self.ruling(github, pr, state)? {
            Ruling::Company => Ok(None),
            Ruling::Manager(judged) => {
                let listing = self.store.as_ref().tasks()?;
                self.member(self.linking(&listing, pr)?, &[MANAGER])
                    .map_err(|no| {
                        Refusal::new(format!("{} {no}", judged.whose_merge(pr)))
                    })?;
                Ok(None)
            }
            Ruling::Owner(why) => {
                self.yes_over(request, pr, &why.whose_merge(pr)).map(Some)
            }
        }
    }

    /// The owner's yes that `request` names over `why`, which leaves the merge of `pr`, itself or one it joins, to them.
    /// Refused without one, for anybody but a manager, and for a decision that [`Company::yes_to`] refuses.
    fn yes_over(
        &self,
        request: &MergeRequest,
        pr: &PullRequestRef,
        why: &str,
    ) -> Result<Yes, CompanyError> {
        let Some(id) = request.decision else {
            return Err(Refusal::new(format!(
                "{why} With {OWNER}'s yes on record a {} merges it: --decision P-…, the decision that holds it.",
                called(MANAGER)
            ))
            .into());
        };
        let listing = self.store.as_ref().tasks()?;
        self.member(self.linking(&listing, &request.pr)?, &[MANAGER])?;
        self.named_yes(request, id, pr)
    }

    /// The owner's yes to the merge of `pr` that `id` records. Where the decision does not name the request, an architect
    /// and a security auditor, neither its author, each approve the commit that `request` merges and name `id` there first: both say that its
    /// words cover what the change does. A company without one of the two roles asks the other alone. Refused as
    /// [`Company::yes_to`] refuses it, and with what each of them says so far.
    fn named_yes(
        &self,
        request: &MergeRequest,
        id: DecisionId,
        pr: &PullRequestRef,
    ) -> Result<Yes, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let task = self.linking(&listing, &request.pr)?;
        let on = (&request.pr, &request.sha);
        match self.word(task, on, (id, pr), request.reverts.as_ref())? {
            Word::Covers(yes) => Ok(yes),
            Word::Void(why) => Err(why.into()),
            Word::Unsaid(lacks) | Word::Denied(lacks) => Err(Refusal::new(format!(
                "{} is not merged by {id} before {}.",
                request.pr,
                Self::lacking((&request.sha, id), &lacks)
            ))
            .into()),
        }
    }

    /// The task of `listing` that links `pr`; refused where none does.
    pub(crate) fn linking<'t>(
        &self,
        listing: &'t Listing,
        pr: &PullRequestRef,
    ) -> Result<&'t Task, CompanyError> {
        let task = listing.task_of(&pr.into());
        Ok(task.ok_or_else(|| {
            Refusal::new(format!(
                "no task links {pr}; its author links it first: co pr link."
            ))
        })?)
    }

    /// Whose merge `pr` is by the merge table, with what the approves in `state` say.
    pub(crate) fn ruling(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        state: &State,
    ) -> Result<Ruling, CompanyError> {
        let table = &self.config.approvals.merge;
        // The pin as `Company::state` judged it with the store's reviews.
        let pin = |_: &[FileDiff]| state.pin(github, table, &NoReviews).cloned();
        let said = &state.approved.said;
        Ok(said.ruled(table, &pr.repo, state.files(github)?, pin)?)
    }

    /// Refused as [`Company::merger`] refuses it.
    fn may_merge(&self, pr: &PullRequestRef) -> Result<(), CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let task = self.linking(&listing, pr)?;
        self.merger(&listing, task, pr).map(drop)
    }

    /// The position by which this session merges `change`, which `task` of `listing` holds, at GitHub or here. Refused
    /// while the owner's stop of all work stands, or a hold of all but some rows holds the rows of `change`, and unless
    /// this session holds a position in `task` that owns the merge gate.
    fn merger<'t>(
        &self,
        listing: &Listing,
        task: &'t Task,
        change: &impl NamesChange,
    ) -> Result<&'t str, CompanyError> {
        let staff = self.staff()?;
        let hold = staff
            .full_hold()
            .or_else(|| staff.hold_of_merge(listing.iter(), change));
        if let Some(hold) = hold {
            return Err(Refusal::new(format!(
                "{} is not merged, all work is {hold}.",
                change.name()
            ))
            .into());
        }
        Ok(self.member_in(task, &staff, &self.merge_owners())?)
    }

    /// The roles that merge, by the settings.
    pub fn merge_owners(&self) -> Vec<&str> {
        let gate = self.config.approvals.gate(GateName::Merge);
        gate.iter()
            .flat_map(|gate| gate.owners.iter().map(String::as_str))
            .collect()
    }
}

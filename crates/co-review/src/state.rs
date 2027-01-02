//! `co pr state`: where a PR stands, in one short block: its state, head and base, whether it merges now and who holds
//! it, its checks, each reviewer's last verdict with the head it judged, and what people wrote since the last push.

use co_store::store::ReadStore;
use std::{
    borrow::Borrow,
    cell::RefCell,
    fmt,
    ptr,
    slice,
    sync::OnceLock,
    thread,
    time::Instant,
};

use co_core::{
    At,
    Beginning as _,
    Changed,
    Config,
    Critical,
    Decision,
    Group,
    HeldBy,
    HelpGiven,
    MANAGER,
    MergeTable,
    OneLine as _,
    PrState,
    PullRequestRef,
    Refusal,
    RoleKey,
    Ruling,
    ScopedAnswer as _,
    Sha,
    ShortSha,
    Verdict,
    daemon::Route,
    one_line,
};
use co_github::{
    Activity,
    Answers,
    Beside as _,
    Blocked,
    Carries,
    CarryError,
    Ci,
    FileDiff,
    GitHub,
    GitHubError,
    Look,
    MergeState,
    MergeStatus,
    MergedAs,
    Note,
    RequiredChecks,
    RollupState,
    Tips,
};
use co_messages::queue::HeldPr;
use co_store::{
    Comes,
    Does,
    LastMover,
    Mover,
    called::called,
    task::{
        Approvals,
        Asks,
        ChangedPaths,
        FactsAt,
        Judge,
        Listing,
        MissingError,
        OwnChecks,
        Pin,
        Said,
        TagNote,
        Task,
        Tasks,
        Turn,
        UnfitError,
        Voice,
    },
};
use indexmap::{
    IndexMap,
    IndexSet,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    ahead::{
        Ahead,
        Stood,
    },
    company::{
        Company,
        CompanyError,
    },
    decided::Word,
    holds::Held,
    parts::Joins,
    tested::{
        Tested,
        UncheckedHead,
    },
};

/// A PR as GitHub has it: its checks, its merge state, and its pushes and notes.
#[derive(Clone, Debug)]
pub struct Standing {
    /// Its link.
    pub pr: PullRequestRef,
    /// Its head, whether it is a draft, its base and its checks.
    pub ci: Ci,
    /// Whether its merge button works now.
    pub merge: MergeState,
    /// Its last push and its notes.
    pub activity: Activity,
}

/// A reviewer's last verdict on a PR.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastVerdict {
    /// The position it was given in.
    pub role: RoleKey,
    /// Who gave it.
    pub by: String,
    /// The decision.
    pub decision: Decision,
    /// The checks it claims.
    pub checks: Vec<String>,
    /// The head it judged.
    pub sha: Option<Sha>,
    /// When it was given.
    pub at: At,
    /// Whether it was given beside the seats, so that it fills no place and holds no merge.
    pub beside: bool,
    /// The globs of the files whose change brings the request back to its reviewer.
    pub back: Vec<String>,
    /// Who took its giver's place: another member of the role reviewed the pull request since, so it counts no more.
    pub replaced: Option<String>,
    /// Whether the pull request is its giver's own.
    pub own: bool,
    /// The push it was given on, in words; empty where it was given on the pull request.
    pub given_on: String,
    /// What stands behind its decision of what it rests on; empty where that is the whole change.
    pub basis: &'static str,
}

impl LastVerdict {
    /// Whether it speaks for its role, for or against the merge.
    pub(crate) fn counts(&self) -> bool {
        !self.beside && self.replaced.is_none()
    }

    /// Whether it holds the merge of its pull request at `head`: the manager's `changes`, given there.
    pub(crate) fn holds(&self, head: &Sha) -> bool {
        self.counts()
            && self.role == MANAGER
            && self.decision == Decision::Changes
            && self.sha.as_ref() == Some(head)
    }
}

/// What the store holds of a PR for its state.
struct Recorded {
    /// The task that links it, and each reviewer's last verdict there; none when no task does.
    reviews: Option<(String, Vec<LastVerdict>)>,
    /// What members did for it beside a review, in the order told.
    helps: Vec<HelpGiven>,
    /// A line for each tag its change called for, and for each that somebody took back.
    tags: Vec<String>,
    /// What it lacks by the owner's decision that it names, in words.
    covers: Option<String>,
    /// Whether several members took open rows that it is for.
    is_of_several: bool,
    /// Whether a coworker opened it.
    is_coworkers: bool,
    asks_owner: bool,
}

/// What `co pr state` prints.
#[derive(Clone, Debug)]
pub struct State {
    /// When it was read, by the store's clock, before the first answer: `co pr merge --read` takes it back.
    pub at: At,
    /// The PR as GitHub has it.
    pub standing: Standing,
    /// The task that links it, and each reviewer's last verdict there; none when no task does.
    pub reviews: Option<(String, Vec<LastVerdict>)>,
    /// What members did for it beside a review, in the order told.
    pub helps: Vec<HelpGiven>,
    /// What its merge lacks by the owner's decision that it names, in words; none where it names none.
    covers: Option<String>,
    /// Whether several members took open rows that it is for: each one's part has commits of its own.
    pub(crate) is_of_several: bool,
    /// Whether a coworker opened it, who is owed what the reviews say.
    pub(crate) is_coworkers: bool,
    /// Whether any task asks the owner about its merges.
    pub(crate) asks_owner: bool,
    /// The requests that its head joins, once somebody asked.
    pub(crate) joins: Joins,
    /// What is told of its tags: those it has for what its change holds, and those taken back.
    tags: Vec<String>,
    /// What the approves that count at the head come to, given there or carried to it.
    pub approved: Approved,
    /// The members' holds on it, or why nobody tells them.
    pub holds: Result<Vec<HeldPr>, Refusal>,
    /// Whether its tests passed, by the runs of this computer; none where GitHub runs checks at its head or asks for one, and
    /// where it is not open.
    pub(crate) tests: Option<Tested>,
    /// The path that still waits for a check of a reviewer, once [`Company::stands`] asked, or why nobody tells it.
    waits: Result<Option<Critical>, Refusal>,
    /// The files it changes, once somebody asked for them.
    pub(crate) files: OnceLock<Option<Vec<FileDiff>>>,
    /// Why GitHub did not tell the files as its reviews were counted, by what the verdicts wrote down then; none where it did.
    pub(crate) unlisted: OnceLock<String>,
    /// What GitHub says of the facts on which it moves a pinned line, once somebody asked.
    pin: OnceLock<Pin>,
    /// The fact that fails of the version to which the PR moves the company with no review, once somebody asked.
    unfit: OnceLock<Option<String>>,
}

impl State {
    /// Whether it merges and how its checks ended, with nothing that anybody says of the change: its reviewer reads that
    /// after the code.
    pub fn facts(&self) -> String {
        let standing = &self.standing;
        let tests = self.tests.as_ref();
        let tests = tests.map(|tests| format!("tests: {tests}\n"));
        format!(
            "mergeable: {}\nchecks: {}\n{}",
            standing.mergeable(),
            standing.checks(),
            tests.unwrap_or_default()
        )
    }

    /// What its merge lacks beside its checks, in words; none where it lacks nothing or no task links it.
    fn missing(&self) -> Option<String> {
        self.reviews.as_ref()?;
        let waits = match &self.waits {
            Ok(path) => path.as_ref().map(Critical::to_string),
            Err(why) => Some(why.reason().to_owned()),
        };
        let missing: Vec<String> = self
            .approved
            .lacks()
            .into_iter()
            .chain(waits)
            .chain(self.covers.clone())
            .collect();
        (!missing.is_empty()).then(|| missing.join("; "))
    }

    /// The files the PR changes, read from `github` once for this state; none where GitHub may have cut the list short.
    pub(crate) fn files(
        &self,
        github: &impl GitHub,
    ) -> Result<Option<&[FileDiff]>, GitHubError> {
        let files = match self.files.get() {
            Some(files) => files,
            None => {
                let read = github.whole_files(&self.standing.pr)?;
                self.files.get_or_init(|| read)
            }
        };
        Ok(files.as_deref())
    }

    /// What `github` and `approvals` say of the facts on which the PR moves a pinned line of `table`, read once for this
    /// state; not a move of one where GitHub may have cut its list of files short.
    pub(crate) fn pin(
        &self,
        github: &impl GitHub,
        table: &MergeTable,
        approvals: &dyn Approvals,
    ) -> Result<&Pin, GitHubError> {
        if let Some(pin) = self.pin.get() {
            return Ok(pin);
        }
        let judge = Judge { table, github };
        let pin =
            judge.pin_of(&self.standing.pr.repo, || self.files(github), approvals)?;
        Ok(self.pin.get_or_init(|| pin))
    }

    /// The fact that fails, as `github` and `approvals` say, of the version to which the PR moves the company with no review by
    /// `table`, read once for this state; none where each holds, and for any other PR.
    pub(crate) fn unfit(
        &self,
        github: &impl GitHub,
        table: &MergeTable,
        approvals: &dyn Approvals,
    ) -> Result<Option<&str>, UnfitError> {
        let Some(moves) = self.approved.said.version(table, &self.standing.pr.repo)
        else {
            return Ok(None);
        };
        let fact = match self.unfit.get() {
            Some(fact) => fact,
            None => {
                let fact = Judge { table, github }.unfit(moves, approvals)?;
                self.unfit.get_or_init(|| fact)
            }
        };
        Ok(fact.as_deref())
    }
}

/// What the kept answers do not tell of a pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gap {
    /// The files it changes, on which hangs whether a path waits for a check and whose merge it is.
    Files,
    /// Whether its tests passed: that hangs on a commit of its base.
    Tests,
    /// Which of the verdicts on it count at its head.
    Reviews,
    /// Whether one of the lines it changes waits for a check.
    Lines,
}

impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Gap::Files => "the files it changes",
            Gap::Tests => "whether its tests passed",
            Gap::Reviews => "which reviews count at its head",
            Gap::Lines => "whether a line it changes waits for a check",
        })
    }
}

/// When what is told of a pull request was read, where that is long ago.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OldReads {
    /// Whether it merges.
    pub merge: Option<At>,
    /// Its checks.
    pub checks: Option<At>,
}

/// Where a pull request stands by what was kept of GitHub's answers, with what those do not tell.
#[derive(Clone, Debug)]
pub struct Partly {
    state: State,
    gaps: Vec<Gap>,
}

impl Partly {
    /// The state, where all of it is told.
    fn whole(self) -> Option<State> {
        self.gaps.is_empty().then_some(self.state)
    }

    /// Whether something keeps it from its merge, by what is told.
    pub fn lacks_some(&self) -> bool {
        let standing = &self.state.standing;
        standing.merge.state == PrState::Open
            && (standing.ci.draft
                || standing.merge.blocks().next().is_some()
                || standing.checks_mover().is_some()
                || self.state.missing().is_some())
    }

    /// How it stands, on one line: what `co pr state` says of its merge, its checks and what is missing, with the time of
    /// each of the `old` reads; then what is not told.
    pub fn in_short(&self, old: &OldReads) -> String {
        let standing = &self.state.standing;
        if standing.merge.state != PrState::Open {
            return standing.merge.state.to_string();
        }
        let read = |at: Option<At>| {
            at.map(|at| format!(", as told at {at}"))
                .unwrap_or_default()
        };
        let gaps: Vec<String> = self.gaps.iter().map(Gap::to_string).collect();
        let parts = [
            standing.ci.draft.then(|| "draft".to_owned()),
            Some(format!(
                "mergeable: {}{}",
                standing.mergeable(),
                read(old.merge)
            )),
            Some(format!("checks: {}{}", standing.checks(), read(old.checks))),
            self.state
                .missing()
                .map(|missing| format!("missing: {missing}")),
            (!gaps.is_empty()).then(|| format!("not told: {}", gaps.join(", "))),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join("; ")
    }
}

impl Partly {
    /// How `pr`, which waits for `next`, stands in a line, with the time of each of the `old` reads.
    pub fn brief(
        &self,
        pr: &PullRequestRef,
        old: &OldReads,
        next: Option<LastMover>,
    ) -> Brief {
        let ci = &self.state.standing.ci;
        Brief {
            pr: pr.clone(),
            head: ci.head.clone(),
            draft: ci.draft,
            next,
            stands: self.for_its_author(old),
        }
    }

    /// How it stands for whoever goes on with it, on one line: its head, each verdict that counts, those that ask for
    /// changes first, and [`Partly::in_short`], whose names of checks can be long: the line may be cut at its end.
    pub fn for_its_author(&self, old: &OldReads) -> String {
        let head = &self.state.standing.ci.head;
        let given = self.state.reviews.iter().flat_map(|(_, given)| given);
        let mut given: Vec<_> = given.filter(|one| one.counts()).collect();
        given.sort_by_key(|one| one.decision != Decision::Changes);
        let given = given.into_iter().map(|one| {
            let at = one.sha.as_ref().filter(|sha| *sha != head);
            let at = at.map(|sha| format!(" at {}", sha.short_sha()));
            format!(
                "{} {} {}{}",
                called(one.role.as_str()),
                one.by,
                one.decision,
                at.unwrap_or_default()
            )
        });
        let given: Vec<String> = given.collect();
        let verdicts = match given.is_empty() {
            true => "none".to_owned(),
            false => given.join(", "),
        };
        format!("at {}; verdicts: {verdicts}; {}", head, self.in_short(old))
    }
}

/// `pr.state`: where a pull request stands by what the daemon keeps of it; none where GitHub has to be asked.
pub struct StateRoute;

impl Route for StateRoute {
    const NAME: &'static str = "pr.state";
    type Ask = PullRequestRef;
    type Answer = Option<Remembered>;
    const WRITES: bool = false;
}

/// `pr.brief`: how each of some pull requests stands in a line, by what the daemon keeps of it; one that it does not keep is
/// left out.
pub struct BriefsRoute;

impl Route for BriefsRoute {
    const NAME: &'static str = "pr.brief";
    type Ask = Vec<PullRequestRef>;
    type Answer = Vec<Brief>;
    const WRITES: bool = false;
}

/// How a pull request stands, in a line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brief {
    /// The pull request.
    pub pr: PullRequestRef,
    /// The head it is told at.
    pub head: Sha,
    /// Whether it is told as a draft.
    pub draft: bool,
    /// Whose move it waits for; none where nobody looked yet.
    pub next: Option<LastMover>,
    /// [`Partly::for_its_author`].
    pub stands: String,
}

impl Brief {
    /// The most characters of a line: `co pr state` has the rest.
    const LINE: usize = 600;

    /// It on one line, cut where that is too long.
    pub fn line(&self) -> String {
        Brief::cut(&self.to_string())
    }

    /// What is said of a request that has no such line, `said`, as a line of the same length at most.
    pub fn cut(said: &str) -> String {
        said.one_line().first_words(Self::LINE)
    }

    /// What precedes the lines of `requests`, such as `Your open requests`.
    pub fn heading(requests: &str) -> String {
        format!(
            "{requests} as they stand now, so ask for none of it, but a newer head that you read of wins; `co pr state <link>` \
             has the rest of a line that ends with `…`"
        )
    }
}

impl fmt::Display for Brief {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Brief {
            pr, next, stands, ..
        } = self;
        let next = next.as_ref();
        write!(f, "{}{stands}", BriefStart { pr, next })
    }
}

/// How the line of a pull request begins, also where nothing more is told of it: its link and whom it waits for.
pub struct BriefStart<'b> {
    /// The pull request.
    pub pr: &'b PullRequestRef,
    /// Whose move it waits for; none where nobody looked yet.
    pub next: Option<&'b LastMover>,
}

impl fmt::Display for BriefStart<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.pr)?;
        match self.next {
            Some(next) => write!(f, "waits for {next}; "),
            None => Ok(()),
        }
    }
}

/// `pr.open`: how far each of some requests is, by what the daemon keeps of it; one that it does not follow, or knows as
/// merged or closed, is left out.
pub struct OpenRequestsRoute;

impl Route for OpenRequestsRoute {
    const NAME: &'static str = "pr.open";
    type Ask = Vec<PullRequestRef>;
    type Answer = Vec<OpenRequest>;
    const WRITES: bool = false;
}

/// How many files of a request are named; the rest are counted.
const NAMED: usize = 20;

/// An open request, as whoever goes on with it reads of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenRequest {
    /// The request.
    pub request: PullRequestRef,
    /// Whose move it waits for; none where nobody looked yet.
    pub next: Option<LastMover>,
    /// The files that it changes; none where they are not read, or GitHub may not have told all.
    pub files: Option<Vec<String>>,
    /// Its newest commit; none where its checks are not read, and from a daemon that does not say.
    #[serde(default)]
    pub head: Option<Sha>,
}

impl fmt::Display for OpenRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let OpenRequest {
            request,
            next,
            files,
            head: _,
        } = self;
        write!(f, "{request}")?;
        if let Some(next) = next {
            write!(f, ", waits for {next}")?;
        }
        let Some(files) = files else {
            return f.write_str("; its files are not known");
        };
        if files.is_empty() {
            return f.write_str("; it changes no file");
        }
        write!(
            f,
            "; it changes {}",
            files[..files.len().min(NAMED)].join(", ")
        )?;
        match files.len().saturating_sub(NAMED) {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

/// Where a pull request stands, as `co pr state` prints it from memory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remembered {
    /// [`State`] in words.
    pub text: String,
    /// Whose move it waits for; none where nobody looked yet, and for one that ended.
    #[serde(default)]
    pub next: Option<LastMover>,
    /// When GitHub told the oldest part of it.
    pub at: At,
    /// The head it is told at, and the branch; none from a daemon that does not say.
    #[serde(default)]
    pub head: Option<Head>,
    /// [`State::facts`]; none for one that ended, and from a daemon that does not say.
    #[serde(default)]
    pub facts: Option<String>,
}

/// The head of a pull request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    /// Its commit.
    pub sha: Sha,
    /// Its branch.
    pub branch: String,
}

impl From<&Ci> for Head {
    fn from(ci: &Ci) -> Head {
        Head {
            sha: ci.head.clone(),
            branch: ci.branch.clone(),
        }
    }
}

/// An open pull request whose head was pushed so lately that GitHub, or the daemon, tells only of the one before.
#[derive(Clone, Debug)]
pub struct JustPushed {
    /// The pull request.
    pub pr: PullRequestRef,
    /// Its new head.
    pub head: Sha,
}

impl fmt::Display for JustPushed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let JustPushed { pr, head } = self;
        writeln!(f, "{pr}: open")?;
        writeln!(f, "head: {head}, pushed just now")?;
        writeln!(
            f,
            "not told yet at this head: whether it merges, its checks and its reviews; ask again in a minute"
        )
    }
}

impl fmt::Display for Remembered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)?;
        if let Some(next) = &self.next {
            writeln!(f, "next: {next}")?;
        }
        writeln!(f, "as GitHub told it at {}", self.at)
    }
}

/// What was kept of GitHub's answers on a pull request.
#[derive(Clone, Debug)]
pub struct Kept<'k, F, C> {
    /// Its head and its checks.
    pub ci: &'k Ci,
    /// Whether it merges.
    pub merge: &'k MergeState,
    /// Its last push and its notes.
    pub activity: &'k Activity,
    /// The files it changes.
    pub files: &'k F,
    /// Which earlier verdicts count.
    pub carry: C,
    /// When the oldest of these was told.
    pub at: At,
}

impl<'k, F, C> Kept<'k, F, C> {
    /// The same, but `carry` tells which earlier verdicts count.
    pub fn carried_by<D>(self, carry: D) -> Kept<'k, F, D> {
        let Kept {
            ci,
            merge,
            activity,
            files,
            at,
            ..
        } = self;
        Kept {
            ci,
            merge,
            activity,
            files,
            carry,
            at,
        }
    }
}

/// What the approves that count at a PR's head come to.
#[derive(Clone, Debug, Default)]
pub struct Approved {
    /// Who gave one, by name: those whose approve the merge counts.
    pub by: Vec<String>,
    /// The checks they say.
    pub said: Said,
    /// The review groups the PR needs that none of them meets, those a path or a tag asks for first; none while they do
    /// not name what it needs.
    pub missing: Option<Vec<Group>>,
    /// What its review waits for; none once every review is in, and where no task links the PR.
    asks: Option<Asks>,
}

/// The files of one request, read from GitHub once, by whoever asks first.
struct Listed<'g, G> {
    github: &'g G,
    /// None where GitHub may have cut the list short.
    files: OnceLock<Option<Vec<FileDiff>>>,
    /// Why it did not tell them.
    unlisted: OnceLock<String>,
}

impl<G: GitHub> ChangedPaths for Listed<'_, G> {
    /// None too where GitHub does not answer, which [`State::unlisted`] keeps: all else that was read is told still.
    fn paths(&self, pr: &PullRequestRef) -> Result<Option<Vec<String>>, GitHubError> {
        if self.files.get().is_none() {
            match self.github.whole_files(pr) {
                Ok(read) => _ = self.files.set(read),
                Err(error) => {
                    self.unlisted.get_or_init(|| error.to_string());
                }
            }
        }
        let files = self.files.get().and_then(Option::as_deref);
        Ok(files.map(FileDiff::all_paths))
    }
}

impl Approved {
    /// What the approves of `pr` that count at `head` come to in `listing`, by what `carry` and `files` tell; nothing while
    /// no task links it.
    fn read<F: ChangedPaths, C: Carries + ?Sized>(
        listing: &Listing,
        config: &Config,
        files: &F,
        carry: &mut C,
        ((pr, head), is_merged): ((&PullRequestRef, &Sha), bool),
    ) -> Result<Approved, MissingError<C::Error>> {
        let Some(task) = listing.task_of(&pr.into()) else {
            return Ok(Approved::default());
        };
        let links = listing.iter().filter(|task| task.prs.contains_key(pr));
        let own = OwnChecks {
            config,
            files,
            allowed: OwnChecks::<()>::allowed(&config.approvals.merge, pr, links),
            is_merged,
        };
        // What a merged one needed was written down.
        let paths = match is_merged {
            true => None,
            false => files.paths(pr)?,
        };
        let now = FactsAt {
            sha: head,
            facts: own.facts(pr, paths.as_deref()),
        };
        let mut turns = task.turns(carry).by(&now);
        let missing = turns.missing(pr, head, &own)?;
        let author = task.self_reviewer(pr);
        let reviews = turns.reviews(pr, Some(head)).map_err(MissingError::Carry)?;
        let word = turns.own(pr, Some(head)).map_err(MissingError::Carry)?;
        // The author's own stands only where the table lets it, and none that they gave as a peer before the request was
        // theirs; another's while the last review of its role approves.
        let counts = |voice: Voice<'_>, role: &str, given: &Verdict| match voice
            .is_authors(author)
        {
            true => own.allowed && word.is_some_and(|word| ptr::eq(word, given)),
            false => reviews
                .get(role)
                .is_some_and(|last| last.decision == Decision::Approve),
        };
        let ballots = turns
            .ballots(&pr.into(), Some(head), None)
            .map_err(MissingError::Carry)?;
        let by: IndexSet<&str> = ballots
            .everyones()
            .filter(|((voice, role), verdict)| {
                verdict.decision == Decision::Approve && counts(*voice, role, verdict)
            })
            .map(|((voice, _), verdict)| task.reviewer(voice.member, verdict))
            .collect();
        let said = turns
            .said(pr, Some(head), listing.iter())
            .map_err(MissingError::Carry)?;
        let missing = missing
            .map(|groups| own.asked_first(pr, task, groups))
            .transpose()?;
        let asks = turns
            .asks(pr, Some(head), missing.as_deref())
            .map_err(MissingError::Carry)?;
        Ok(Approved {
            asks,
            by: by.into_iter().map(str::to_owned).collect(),
            missing,
            said,
        })
    }

    /// Whose move the review is `now`; none where nothing tells what it waits for.
    pub(crate) fn mover(&self, now: At) -> Option<Mover> {
        self.asks.as_ref().map(|asks| asks.mover(now))
    }

    /// The reviews the change needs and lacks, in words, if any.
    pub fn lacks(&self) -> Option<String> {
        match self.missing.as_deref() {
            Some([]) => None,
            Some(groups) => {
                let positions = Turn::positions(groups);
                Some(format!("no approval of its newest version by {positions}"))
            }
            None => Some("no approval of its newest version".to_owned()),
        }
    }

    /// What the change lacks for its merge, in words, if anything: a pinned line whose five facts hold, as `pin` says,
    /// and that asks no role needs no approve.
    pub(crate) fn lacks_beside<P: Borrow<Pin>>(
        &self,
        pin: impl FnOnce() -> Result<P, GitHubError>,
    ) -> Option<String> {
        let lacks = self.lacks()?;
        match pin().as_ref().map(P::borrow) {
            Ok(Pin::Proven(proven)) if proven.groups.is_empty() => None,
            Ok(Pin::Not | Pin::Proven(_)) => Some(lacks),
            Ok(Pin::Unproven(fact)) => Some(format!(
                "{lacks}, since its pinned line's fact fails: {fact}"
            )),
            Err(error) => Some(format!(
                "{lacks}, since GitHub did not say whether its pinned line may move on no review: {error}"
            )),
        }
    }
}

impl Standing {
    /// The most characters of a note's first line a line quotes; its link holds the rest.
    const QUOTED: usize = 200;

    /// `pr` as `github` answers it now, with the requests it joins and where its two ends stood in that answer. Its
    /// checks and all else are asked together, so a push can fall between the two answers: where they name two heads
    /// both are asked once more, and refused if they still do.
    pub(crate) fn read(
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<(Standing, Joins, Tips), CompanyError> {
        let (mut ci, mut look) = Self::ask(github, pr)?;
        if ci.head != look.tips.head {
            (ci, look) = Self::ask(github, pr)?;
        }
        if ci.head != look.tips.head {
            return Err(CompanyError::Moved {
                pr: pr.clone(),
                heads: [ci.head, look.tips.head],
            });
        }
        Ok(Self::told(pr, ci, look))
    }

    /// `pr` by the two answers, which tell of one head.
    fn told(pr: &PullRequestRef, ci: Ci, look: Look) -> (Standing, Joins, Tips) {
        let Look {
            merge,
            activity,
            text,
            tips,
        } = look;
        let standing = Standing {
            pr: pr.clone(),
            ci,
            merge,
            activity,
        };
        (standing, Joins::told(text), tips)
    }

    /// The checks of `pr` and the rest of it, asked together.
    fn ask(github: &impl GitHub, pr: &PullRequestRef) -> Result<(Ci, Look), Refusal> {
        let (look, checks) = thread::scope(|scope| {
            let look = scope
                .beside(|| github.looks(slice::from_ref(pr)).and_then(Answers::whole));
            let checks = github.checks(slice::from_ref(pr)).and_then(Answers::whole);
            (look.joined(), checks)
        });
        let unread = || Refusal::new(format!("GitHub shows no {pr}."));
        Ok((
            checks?.remove(pr).ok_or_else(unread)?,
            look?.remove(pr).ok_or_else(unread)?,
        ))
    }

    /// What people of the repo said since the last push, oldest first; all of it where the newest commits hold no push.
    pub fn said(&self) -> impl Iterator<Item = &Note> {
        let pushed = self.activity.pushed;
        self.activity.notes.iter().filter(move |note| {
            note.asks() && pushed.is_none_or(|pushed| note.since() > pushed)
        })
    }

    /// Whose move its checks are: its author's where one failed, nobody's while they run; none once they are through.
    pub(crate) fn checks_mover(&self) -> Option<Mover> {
        if self.ci.red() {
            return Some(Mover::Author(Does::Mend));
        }
        let runs = self.ci.outcome().is_none();
        runs.then_some(Mover::Nobody(Comes::Checks))
    }

    /// Whether GitHub calls the PR blocked by a rule though each check that the rules of its base require passed. It answers
    /// by who asks: an App that may not write workflows hears so of a PR that changes one, where the login that merges
    /// hears that it merges.
    pub(crate) fn denies_block(&self) -> bool {
        self.merge.button() == Some(Blocked::RequiredCheck) && self.ci.passes_the_rules()
    }

    /// Whether the PR merges now, in words, with GitHub's own word.
    fn mergeable(&self) -> String {
        let status = self.merge.status;
        match (status, self.merge.blocks().next()) {
            (_, Some(base @ (Blocked::After(_) | Blocked::OtherBase))) => {
                format!("no, {base} ({status})")
            }
            (MergeStatus::Unknown, _) => {
                "not known yet, GitHub is working it out: ask again".to_owned()
            }
            (MergeStatus::Unstable, _) => {
                "yes, with a check failing or running".to_owned()
            }
            (_, Some(_)) if self.denies_block() => {
                format!(
                    "yes by its checks; GitHub tells whoever read this {status}, and the merge asks it anew"
                )
            }
            (_, Some(blocked)) => format!("no, {blocked} ({status})"),
            (_, None) => format!("yes ({status})"),
        }
    }

    /// The head's checks: the ones that failed or run by name, the ones GitHub never started apart, for billing or otherwise. Once the required
    /// ones passed, a cancelled one is named as that and fails nothing.
    pub(crate) fn checks(&self) -> String {
        let required = self.ci.required_checks();
        let through = required == RequiredChecks::Passed;
        let (cancelled, failing): (Vec<_>, Vec<_>) = self
            .ci
            .failing
            .iter()
            .partition(|name| through && self.ci.cancelled.contains(name));
        let (refused, failing): (Vec<_>, Vec<_>) = failing
            .into_iter()
            .partition(|name| self.ci.refused.contains(name));
        let (unstarted, failed): (Vec<_>, Vec<_>) = failing
            .into_iter()
            .partition(|name| self.ci.unstarted.contains(name));
        let named = |what: &str, names: Vec<&String>| {
            let names: Vec<String> =
                names.into_iter().map(|name| Ci::quoted(name)).collect();
            (!names.is_empty()).then(|| format!("{what}: {}", names.join(", ")))
        };
        let parts: Vec<String> = [
            named("failed", failed),
            named("never started", unstarted),
            named("never started, billing", refused),
        ]
        .into_iter()
        .flatten()
        .collect();
        match (parts.is_empty(), self.ci.state) {
            (true, Some(_)) if !cancelled.is_empty() => {
                let cancelled = named("cancelled", cancelled).unwrap_or_default();
                format!("{} passed; {cancelled}", self.ci.passed.len())
            }
            (false, _) => parts.join("; "),
            (true, _) if let RequiredChecks::Untested(names) = &required => {
                named("not tested yet", names.iter().collect()).unwrap_or_default()
            }
            (true, None) => "none".to_owned(),
            (true, Some(RollupState::Success)) => {
                format!("{} passed", self.ci.passed.len())
            }
            (true, Some(state)) => {
                let running = named("running", self.ci.running.iter().collect());
                [Some(state.to_string()), running]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<String>>()
                    .join("; ")
            }
        }
    }

    /// The first line of `text` that says something, without control characters and cut at [`Self::QUOTED`].
    fn opening(text: &str) -> String {
        let line = text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default();
        let shown: String = line.chars().filter(|c| !c.is_control()).collect();
        shown.beginning(Self::QUOTED)
    }
}

/// A note as a line names it: who, when, its last edit and where, then the start of its text.
pub(crate) struct Quoted<'n>(pub(crate) &'n Note);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Quoted(note) = self;
        write!(f, "- {} at {}", note.author, note.at)?;
        if let Some(edited) = note.edited {
            write!(f, ", edited {edited}")?;
        }
        writeln!(f, ", {}", note.url)?;
        match Standing::opening(&note.text) {
            opening if opening.is_empty() => Ok(()),
            opening => writeln!(f, "  > {opening}"),
        }
    }
}

impl LastVerdict {
    /// Each reviewer's last verdict on `pr` of `task`, by member and position, in the order they first spoke. One given
    /// beside the seats stands next to the member's last that counts.
    pub(crate) fn all(task: &Task, pr: &PullRequestRef) -> Vec<LastVerdict> {
        let mut last: IndexMap<(Voice<'_>, &str, bool), LastVerdict> = IndexMap::new();
        let thread = task.thread(&pr.into());
        let author = task.self_reviewer(pr);
        for entry in &thread {
            let Some(verdict) = entry.verdict() else {
                continue
            };
            let successor = entry.successor().and_then(|at| thread.get(at));
            let replaced = successor.and_then(|next| {
                let by = task.member_id(&next.event.session);
                Some(task.reviewer(by, next.verdict()?).to_owned())
            });
            let voice = task.voice(entry);
            let beside = verdict.beside.is_some();
            last.insert(
                (voice, verdict.role.as_str(), beside),
                LastVerdict {
                    role: verdict.role.clone(),
                    by: task.reviewer(voice.member, verdict).to_owned(),
                    decision: verdict.decision,
                    checks: verdict.checks.clone(),
                    sha: verdict.sha.clone(),
                    at: entry.event.at,
                    beside,
                    back: verdict.back.clone(),
                    replaced,
                    own: voice.is_authors(author),
                    given_on: verdict.given_on(),
                    basis: verdict.basis(),
                },
            );
        }
        last.into_values().collect()
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Where `pr` stands: as `github` has it, with the verdicts of the task that links it.
    pub fn state(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<State, CompanyError> {
        self.gathered(github, pr, None, || None)
    }

    /// [`Company::state`] by what was read `ahead` of it, else as `github` has it now.
    pub(crate) fn state_ahead(
        &mut self,
        github: &impl GitHub,
        ahead: &Ahead,
        pr: &PullRequestRef,
    ) -> Result<State, CompanyError> {
        self.gathered(github, pr, ahead.stood(pr), || None)
    }

    /// [`Company::state`] by what `stood` ahead, where it was read, with the pull request's `files` where they were asked
    /// for meanwhile; none where that read failed, so that whoever needs them asks again.
    fn gathered(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        stood: Option<Stood>,
        files: impl FnOnce() -> Option<Option<Vec<FileDiff>>>,
    ) -> Result<State, CompanyError> {
        let ((at, asked), (standing, joins, tips)) = match stood {
            Some(Stood { asked, ci, look }) => (asked, Standing::told(pr, ci, look)),
            None => {
                let asked = (At::from(self.store.as_ref().now()), Instant::now());
                (asked, Standing::read(github, pr)?)
            }
        };
        self.carry.told(pr, &tips, asked.elapsed());
        let Recorded {
            reviews,
            helps,
            tags,
            covers,
            is_of_several,
            is_coworkers,
            asks_owner,
        } = self.recorded(pr, &standing.ci.head)?;
        let base = &tips.base.tip;
        let task = reviews.as_ref().map(|(task, _)| task.as_str());
        let listed = Listed {
            github,
            files: files().map_or_else(OnceLock::new, OnceLock::from),
            unlisted: OnceLock::new(),
        };
        let state = State {
            at,
            tests: self.tested(&standing, base, task),
            approved: Approved::read(
                &self.store.as_ref().tasks()?,
                self.config,
                &listed,
                self.carry.as_mut(),
                (
                    (pr, &standing.ci.head),
                    standing.merge.state == PrState::Merged,
                ),
            )?,
            reviews,
            covers,
            is_of_several,
            is_coworkers,
            asks_owner,
            joins,
            helps,
            tags,
            holds: self.holds.on(pr),
            standing,
            waits: Ok(None),
            files: listed.files,
            unlisted: listed.unlisted,
            pin: OnceLock::new(),
            unfit: OnceLock::new(),
        };
        self.judge_pin(github, pr, &state);
        Ok(state)
    }

    /// Whether GitHub runs no check at the head of an open request and asks for none.
    fn is_unchecked(ci: &Ci, merge: &MergeState) -> bool {
        merge.state == PrState::Open
            && matches!(ci.required_checks(), RequiredChecks::Absent(required) if required.is_empty())
    }

    /// Whether `pr` is one of those, in a repository where the merge table asks for test runs.
    fn owes_tests(&self, pr: &PullRequestRef, ci: &Ci, merge: &MergeState) -> bool {
        let table = &self.config.approvals.merge;
        let asks = table.asks_runs(&pr.repo) || table.asks_every_test(&pr.repo);
        asks && Self::is_unchecked(ci, merge)
    }

    /// Whether the tests of the request of `standing` passed, which `task` links and whose base stands at `base`; none where
    /// GitHub's checks tell.
    fn tested(
        &self,
        Standing { pr, ci, merge, .. }: &Standing,
        base: &Sha,
        task: Option<&str>,
    ) -> Option<Tested> {
        if !Self::is_unchecked(ci, merge) {
            return None;
        }
        if !self.owes_tests(pr, ci, merge) {
            return Some(Tested::by_no_row(&pr.repo));
        }
        Some(self.tests.tested(&UncheckedHead {
            pr: pr.clone(),
            sha: ci.head.clone(),
            base: base.clone(),
            fork: ci.cross,
            task: task.map(str::to_owned),
        }))
    }

    /// Judges the pinned lines of `pr`, and the version to which it moves the company, where the store's reviews are at hand; a
    /// later read of `state` without them finds that kept.
    pub(crate) fn judge_pin(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        state: &State,
    ) {
        let config = self.config;
        let table = &config.approvals.merge;
        if table.pins.iter().any(|pin| pin.repo == pr.repo)
            && let Err(error) = state.pin(github, table, &self.stored_reviews(github))
        {
            tracing::warn!(%pr, %error, "co_review::state::Company::judge_pin: a pinned line's facts were not read");
        }
        if let Err(error) = state.unfit(github, table, &self.stored_reviews(github)) {
            tracing::warn!(%pr, %error, "co_review::state::Company::judge_pin: a version's facts were not read");
        }
    }

    /// Where `pr` stands, as [`Company::state`] has it, with the path of an open one whose merge waits for a check that
    /// no approve at its head says. Its files are asked for beside the head, so a push meanwhile may leave them those of
    /// the head before: this is to read, and no merge goes by it.
    pub fn stands(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<State, CompanyError> {
        let mut state = thread::scope(|scope| {
            let files = scope.beside(|| github.whole_files(pr));
            self.gathered(github, pr, None, || files.joined().ok())
        })?;
        if state.standing.merge.state != PrState::Open || state.reviews.is_none() {
            return Ok(state);
        }
        let ruling = self.ruling(github, pr, &state);
        if let Ok(Some(files)) = state.files(github) {
            let files: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
            if matches!(ruling, Ok(Ruling::Company))
                || !self.is_owners(pr, &files, &state)
            {
                state.covers = None;
            }
        }
        state.waits = match ruling {
            Ok(Ruling::Owner(
                why @ Critical::Path {
                    why: HeldBy::Asked { .. },
                    ..
                },
            )) => Ok(Some(why)),
            Ok(_) => Ok(None),
            Err(error) => Err(Refusal::new(format!(
                "a path may wait for a check, its files were not read: {error}"
            ))),
        };
        Ok(state)
    }

    /// Where `pr` stands by what was `kept` of GitHub's answers and by the store as it is now. None where they do not tell
    /// all of it: no list of files, a verdict nobody carried yet, a merge that GitHub was still working out or that hangs on
    /// the lines it changes.
    pub fn remembered<F: ChangedPaths, C: Carries>(
        &self,
        pr: &PullRequestRef,
        kept: Kept<'_, F, C>,
    ) -> Result<Option<State>, CompanyError> {
        let settled = kept.merge.state != PrState::Open;
        if settled || kept.merge.status == MergeStatus::Unknown {
            return Ok(None);
        }
        Ok(self.partly(pr, kept)?.whole())
    }

    /// Where `pr` stands by what was `kept` of GitHub's answers and by the store as it is now, with what they do not tell.
    pub fn partly<F: ChangedPaths, C: Carries>(
        &self,
        pr: &PullRequestRef,
        kept: Kept<'_, F, C>,
    ) -> Result<Partly, CompanyError> {
        let paths = kept.files.paths(pr)?;
        let Partly {
            mut state,
            mut gaps,
        } = self.by_kept(pr, kept)?;
        let covers = state.covers.take();
        match paths {
            None => gaps.push(Gap::Files),
            // What a path waits for hangs on what the reviews say.
            Some(_) if gaps.contains(&Gap::Reviews) => {}
            Some(paths) => {
                let files: Vec<Changed<'_>> =
                    paths.iter().map(|path| Changed::at(path)).collect();
                match self.waits(pr, &files, &state.approved.said) {
                    Some(waits) => state.waits = Ok(waits),
                    None => gaps.push(Gap::Lines),
                }
                let owners = self.is_owners(pr, &files, &state);
                state.covers = covers.filter(|_| owners);
            }
        }
        Ok(Partly { state, gaps })
    }

    /// Whether the merge of `pr`, which changes `files` and stands as `state` says, is the owner's, whatever the roles that
    /// did not approve yet say. Whoever opened one from outside merges it.
    fn is_owners(
        &self,
        pr: &PullRequestRef,
        files: &[Changed<'_>],
        state: &State,
    ) -> bool {
        let table = &self.config.approvals.merge;
        let opener = &state.standing.activity.opener;
        !opener.opened_outside(opener.is_bot())
            && state.approved.said.is_owners(table, &pr.repo, files)
    }

    /// Where `pr` stands by what was `kept`, its path that waits for a check left out; none where a verdict on it was
    /// carried by nobody yet.
    pub(crate) fn kept_state<F: ChangedPaths, C: Carries>(
        &self,
        pr: &PullRequestRef,
        kept: Kept<'_, F, C>,
    ) -> Result<Option<State>, CompanyError> {
        Ok(self.by_kept(pr, kept)?.whole())
    }

    /// The same, with what of it is not told.
    fn by_kept<F: ChangedPaths, C: Carries>(
        &self,
        pr: &PullRequestRef,
        mut kept: Kept<'_, F, C>,
    ) -> Result<Partly, CompanyError> {
        let mut gaps = Vec::new();
        let owes_tests = self.owes_tests(pr, kept.ci, kept.merge);
        if owes_tests {
            gaps.push(Gap::Tests);
        }
        let listing = self.store.as_ref().tasks()?;
        let at_head = (pr, &kept.ci.head);
        let approved = match Approved::read(
            &listing,
            self.config,
            kept.files,
            &mut kept.carry,
            (at_head, kept.merge.state == PrState::Merged),
        ) {
            Ok(approved) => approved,
            Err(MissingError::Carry(_)) => {
                gaps.push(Gap::Reviews);
                Approved {
                    missing: Some(Vec::new()),
                    ..Approved::default()
                }
            }
            Err(MissingError::GitHub(error)) => return Err(error.into()),
        };
        let Recorded {
            reviews,
            helps,
            tags,
            covers,
            is_of_several,
            is_coworkers,
            asks_owner,
        } = self.recorded(pr, &kept.ci.head)?;
        let state = State {
            at: kept.at,
            standing: Standing {
                pr: pr.clone(),
                ci: kept.ci.clone(),
                merge: kept.merge.clone(),
                activity: kept.activity.clone(),
            },
            reviews,
            covers,
            is_of_several,
            is_coworkers,
            asks_owner,
            joins: Joins::default(),
            helps,
            tags,
            approved,
            holds: self.holds.on(pr),
            tests: (!owes_tests && Company::<S>::is_unchecked(kept.ci, kept.merge))
                .then(|| Tested::by_no_row(&pr.repo)),
            waits: Ok(None),
            files: OnceLock::new(),
            unlisted: OnceLock::new(),
            pin: OnceLock::new(),
            unfit: OnceLock::new(),
        };
        Ok(Partly { state, gaps })
    }

    /// The one of `paths` that still waits for a check of a reviewer, if any. None where that hangs on the lines `pr`
    /// changes: a row that names lines, or a pinned line.
    fn waits(
        &self,
        pr: &PullRequestRef,
        files: &[Changed<'_>],
        said: &Said,
    ) -> Option<Option<Critical>> {
        let table = &self.config.approvals.merge;
        let passes =
            |role: &str, check: &str| said.passes((table, &pr.repo), role, check);
        match table.ruling(&pr.repo, files, passes) {
            Ruling::Owner(Critical::Path {
                why: HeldBy::Lines | HeldBy::Marked,
                ..
            }) => None,
            Ruling::Owner(
                path @ Critical::Path {
                    why: HeldBy::Asked { .. },
                    ..
                },
            ) => table
                .pins
                .iter()
                .all(|pin| pin.repo != pr.repo)
                .then_some(Some(path)),
            Ruling::Owner(_) | Ruling::Manager(_) | Ruling::Company => Some(None),
        }
    }

    /// The approves of the store's tasks for merged requests, carried as this company carries them.
    pub fn stored_reviews<'r, G: GitHub>(
        &'r mut self,
        github: &'r G,
    ) -> StoredReviews<'r, G> {
        StoredReviews {
            store: self.store.as_ref(),
            config: self.config,
            github,
            carry: RefCell::new(self.carry.as_mut()),
        }
    }

    /// The review groups `pr` needs with no approve that counts at `head`, its author's own left out; none while no task
    /// links it, or no approve counts there.
    pub fn empty_places(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<Option<Vec<Group>>, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let Some(task) = listing.task_of(&pr.into()) else {
            return Ok(None);
        };
        let own = OwnChecks {
            config: self.config,
            files: github,
            allowed: false,
            is_merged: false,
        };
        Ok(task.turns(self.carry.as_mut()).missing(pr, head, &own)?)
    }

    /// What `pr` lacks at `head` for its merge, in words; none where every review it needs is in, or its pinned line
    /// moves on none.
    pub fn lacks_at(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<Option<String>, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let approved = Approved::read(
            &listing,
            self.config,
            github,
            self.carry.as_mut(),
            ((pr, head), false),
        )?;
        if listing.task_of(&pr.into()).is_none() {
            return Ok(approved.lacks());
        }
        let table = &self.config.approvals.merge;
        let reviews = self.stored_reviews(github);
        let judge = Judge { table, github };
        Ok(approved
            .lacks_beside(|| judge.pin_of(&pr.repo, || github.whole_files(pr), &reviews)))
    }

    /// The task that links `pr` and each reviewer's last verdict there, as the store holds them now; none when no task
    /// links it.
    pub(crate) fn reviews(
        &self,
        pr: &PullRequestRef,
    ) -> Result<Option<(String, Vec<LastVerdict>)>, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let subject = pr.into();
        let task = listing.task_of(&subject);
        Ok(task.map(|task| (task.id.clone(), LastVerdict::all(task, pr))))
    }

    /// What `pr` of `task` lacks at `head` before the owner's decision that it names lets it merge, in words; none where it
    /// names none, where the decision links it, and where nothing is lacking.
    fn covers(
        &self,
        task: &Task,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<Option<String>, CompanyError> {
        Ok(match self.named_word(task, pr, head)? {
            None | Some((_, Word::Covers(_))) => None,
            Some((_, Word::Void(why))) => Some(why.to_string()),
            Some((id, Word::Unsaid(lacks) | Word::Denied(lacks))) => {
                Some(Self::lacking((head, id), &lacks))
            }
        })
    }

    /// Those of [`Company::reviews`], what members did for `pr` beside a review and what is told of its tags, by one read of
    /// the store.
    fn recorded(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<Recorded, CompanyError> {
        let listing = self.store.as_ref().tasks()?;
        let subject = pr.into();
        let task = listing.task_of(&subject);
        let reviews = task.map(|task| (task.id.clone(), LastVerdict::all(task, pr)));
        let notes = task.and_then(|task| Some((task, task.tag_notes.get(pr)?)));
        let tags = notes.into_iter().flat_map(|(task, notes)| {
            notes.iter().map(|(importance, note)| match note {
                TagNote::Holds(places) => {
                    format!("tagged {importance} for what it changes: {places}")
                }
                TagNote::TakenBack { by, why, .. } => {
                    let by = task.names.get(task.member_id(by)).unwrap_or(by);
                    let why = one_line(why);
                    format!("tag {importance} taken back by {by}: {why}")
                }
            })
        });
        let covers = task.map(|task| self.covers(task, pr, head)).transpose()?;
        let helps = task.into_iter().flat_map(|task| task.helps_of(pr));
        Ok(Recorded {
            reviews,
            helps: helps.map(|help| help.body.help.clone()).collect(),
            tags: tags.collect(),
            covers: covers.flatten(),
            is_of_several: self.is_of_several(&listing, pr)?,
            is_coworkers: task.is_some_and(|task| task.is_coworkers(pr)),
            asks_owner: listing.asks_owner(),
        })
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let standing = &self.standing;
        let open = standing.merge.state == PrState::Open;
        write!(f, "{}", Opening(standing))?;
        if open {
            writeln!(f, "mergeable: {}", standing.mergeable())?;
            match &self.holds {
                Ok(holds) => holds
                    .iter()
                    .try_for_each(|hold| writeln!(f, "held: {}", Held(hold)))?,
                Err(why) => writeln!(f, "held: not known: {why}")?,
            }
        }
        writeln!(f, "checks: {}", standing.checks())?;
        if let Some(tests) = &self.tests {
            writeln!(f, "tests: {tests}")?;
        }
        let reviews = Reviews {
            given: self.reviews.as_ref(),
            head: &standing.ci.head,
        };
        write!(f, "{reviews}")?;
        for help in &self.helps {
            writeln!(f, "helped by {help}")?;
        }
        self.tags
            .iter()
            .try_for_each(|told| writeln!(f, "{told}"))?;
        if open && let Some(missing) = self.missing() {
            writeln!(f, "missing: {missing}")?;
        }
        write!(f, "{}", People(standing))
    }
}

/// The lines that name a pull request, how it stands, its title and its head, and its merge.
pub(crate) struct Opening<'s>(pub(crate) &'s Standing);

impl fmt::Display for Opening<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Standing { pr, ci, merge, .. } = self.0;
        let draft = if ci.draft { ", draft" } else { "" };
        writeln!(f, "{pr}: {}{draft}", merge.state)?;
        if !ci.title.is_empty() {
            writeln!(f, "title: {}", one_line(&ci.title))?;
        }
        let (branch, base) = (one_line(&ci.branch), one_line(&ci.base));
        match branch.is_empty() {
            true => writeln!(f, "head: {} into {base}", ci.head)?,
            false => writeln!(f, "head: {}, {branch} into {base}", ci.head)?,
        }
        match &merge.landed {
            Some(MergedAs { at, commit }) => writeln!(f, "merged: at {at} as {commit}"),
            None => Ok(()),
        }
    }
}

/// The lines of the reviewers' last verdicts on a pull request at `head`.
pub(crate) struct Reviews<'s> {
    /// The task that links it, with them.
    pub(crate) given: Option<&'s (String, Vec<LastVerdict>)>,
    pub(crate) head: &'s Sha,
}

impl fmt::Display for Reviews<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let last = match self.given {
            None => return writeln!(f, "verdicts: no task links it"),
            Some((task, last)) if last.is_empty() => {
                return writeln!(f, "verdicts in {task}: none")
            }
            Some((task, last)) => {
                writeln!(f, "verdicts in {task}:")?;
                last
            }
        };
        for verdict in last {
            let LastVerdict {
                role,
                by,
                decision,
                checks,
                sha,
                beside,
                given_on,
                back,
                replaced,
                basis,
                ..
            } = verdict;
            let (role, sha) = (called(role.as_str()), sha.as_ref());
            let claims = Verdict::claims(checks);
            let place = if *beside { ", beside the seats" } else { "" };
            let back = match back.as_slice() {
                [] => String::new(),
                globs => format!("; back for {}", globs.join(", ")),
            };
            let short = sha.map_or("", ShortSha::short_sha);
            match (replaced, sha == Some(self.head)) {
                (Some(next), _) => writeln!(
                    f,
                    "- {role} {by}: {decision} at {short}, replaced by {next}{given_on}"
                )?,
                (None, true) => writeln!(
                    f,
                    "- {role} {by}: {decision} at this head{claims}{place}{basis}{given_on}{back}"
                )?,
                (None, false) => writeln!(
                    f,
                    "- {role} {by}: {decision} at {short}, not this head{claims}{place}{basis}{given_on}{back}"
                )?,
            }
        }
        Ok(())
    }
}

/// The lines of what people wrote on a pull request since its last push.
struct People<'s>(&'s Standing);

impl fmt::Display for People<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let said: Vec<&Note> = self.0.said().collect();
        if said.is_empty() {
            return writeln!(f, "people since the last push: nothing");
        }
        writeln!(f, "people since the last push:")?;
        said.into_iter()
            .try_for_each(|note| write!(f, "{}", Quoted(note)))
    }
}

/// The approves of the store's tasks, as a merge reads them: each verdict carried to a later head as `carry` says.
pub struct StoredReviews<'a, G> {
    /// The tasks and their verdicts.
    pub store: &'a ReadStore,
    /// The build's config, whose tables name the seats.
    pub config: &'a Config,
    /// What answers for the pull requests.
    pub github: &'a G,
    /// Which earlier verdicts a later head keeps.
    pub carry: RefCell<&'a mut dyn Carries<Error = CarryError>>,
}

impl<G: GitHub> StoredReviews<'_, G> {
    /// What the approves of `pr` that count at `head` come to; nothing while no task links it.
    pub fn of(&self, pr: &PullRequestRef, head: &Sha) -> Result<Approved, CompanyError> {
        let carry = &mut **self.carry.borrow_mut();
        Ok(Approved::read(
            &self.store.tasks()?,
            self.config,
            self.github,
            carry,
            ((pr, head), true),
        )?)
    }
}

impl<G: GitHub> Approvals for StoredReviews<'_, G> {
    fn approved(&self, pr: &PullRequestRef, head: &Sha) -> Result<bool, String> {
        let approved = self.of(pr, head).map_err(|error| error.to_string())?;
        Ok(approved.lacks().is_none())
    }
}

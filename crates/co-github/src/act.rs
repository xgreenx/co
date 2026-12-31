//! An act on GitHub that somebody asks for: a merge, an approval, a workflow's start, another attempt of a run, a run's
//! end, a release's publication. It is started once, by the account or the program the company names, and what became of it is
//! read from GitHub, whatever the doer said.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    path::PathBuf,
};

use co_core::{
    At,
    Doer,
    Kind,
    Lenient,
    PullRequestRef,
    Repo,
    RunRef,
    Sha,
    company::{
        APP_LOGIN,
        OWNER_LOGIN,
    },
};
use co_sys::FileLock;
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
};

use crate::{
    AskAgain,
    Gh,
    GitHubError,
    Login,
    MergeMethod,
    RequiredChecks,
    ReviewDecision,
    act::form::WorkflowRef,
    github::gh::Sign,
};

pub(crate) mod action_file;
mod comment;
pub(crate) mod doers;
pub(crate) mod folder;
pub(crate) mod form;
pub(crate) mod program;
mod pull_request;
mod release;
mod workflow;

/// What is done. Each names all that decides what runs, so nothing is looked up or filled in at its start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "does", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Merges a pull request.
    Merge {
        /// The pull request.
        pr: PullRequestRef,
        /// The commit it ends at.
        head: Sha,
        /// The branch it goes into, which whoever opened the pull request can change.
        base: String,
        /// How its commits land there.
        how: MergeMethod,
        /// Whether the owner's approval at `head` goes first.
        approves: bool,
    },
    /// Approves a pull request.
    Approve {
        /// The pull request.
        pr: PullRequestRef,
        /// The commit it ends at.
        head: Sha,
    },
    /// Writes a comment on a pull request.
    Comment {
        /// The pull request.
        pr: PullRequestRef,
        /// The commit that it speaks of.
        head: Sha,
        /// What it says.
        text: String,
    },
    /// Starts a workflow on a branch. GitHub starts it on whatever the branch ends at by then.
    StartWorkflow {
        /// The repository.
        repo: Repo,
        /// The workflow.
        workflow: WorkflowFile,
        /// The branch.
        branch: String,
        /// The commit the branch ends at.
        head: Sha,
        /// The workflow's inputs, by name.
        inputs: BTreeMap<String, String>,
    },
    /// Runs a workflow run once more.
    Rerun {
        /// The run.
        run: RunRef,
        /// The attempt that ended: a run keeps its number at each.
        attempt: u32,
        /// The commit it runs on.
        head: Sha,
    },
    /// Ends a workflow run that has not ended.
    Cancel {
        /// The run.
        run: RunRef,
        /// The attempt that runs.
        attempt: u32,
        /// The commit it runs on.
        head: Sha,
    },
    /// Lets a run go on that waits for an approval.
    ApproveRun {
        /// The run.
        run: RunRef,
        /// The attempt that waits.
        attempt: u32,
        /// The environment it waits for.
        environment: String,
        /// The commit it runs on.
        head: Sha,
    },
    /// Publishes the draft of a release.
    PublishRelease {
        /// The repository.
        repo: Repo,
        /// GitHub's number of the draft.
        release: u64,
        /// The tag it gets.
        tag: String,
        /// The commit the tag names.
        head: Sha,
        /// Its title.
        #[serde(default)]
        title: String,
        /// Whether it is marked as not ready for production.
        prerelease: bool,
        /// What it says of itself.
        text: String,
        /// The digest GitHub gives of each of its files, by name.
        files: BTreeMap<String, String>,
    },
}

/// The file of a workflow in `.github/workflows`: a bare name, so it stays one part of an address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WorkflowFile(String);

/// A text that is no workflow's file name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "not a workflow's file: letters, digits, `-`, `_` and `.`, ending in `.yml` or `.yaml`"
)]
pub struct NotAWorkflowFile;

co_core::checked_text!(
    WorkflowFile,
    |name| {
        let stem = name
            .strip_suffix(".yml")
            .or_else(|| name.strip_suffix(".yaml"));
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        stem.is_some_and(|stem| {
            stem.starts_with(|c: char| c.is_ascii_alphanumeric())
                && stem.chars().all(plain)
        })
    },
    NotAWorkflowFile,
    |_| NotAWorkflowFile
);

impl Act {
    /// The act a stored field holds; none for one of another shape, as a newer `co` may write, so that its item still
    /// reads and has no button. It is for `deserialize_with`.
    pub fn known<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Act>, D::Error> {
        Lenient::deserialize(deserializer).map(Lenient::into_option)
    }

    /// Its kind, which says who does it.
    pub fn kind(&self) -> Kind {
        match self {
            Act::Merge { .. } => Kind::Merge,
            Act::Approve { .. } | Act::ApproveRun { .. } => Kind::Approve,
            Act::StartWorkflow { .. } | Act::Rerun { .. } | Act::Cancel { .. } => {
                Kind::Apply
            }
            Act::PublishRelease { .. } => Kind::Release,
            // The App writes it, whoever does the other acts of the kind.
            Act::Comment { .. } => Kind::Approve,
        }
    }

    /// The repository it is done in.
    pub fn repo(&self) -> &Repo {
        match self {
            Act::Merge { pr, .. } | Act::Approve { pr, .. } | Act::Comment { pr, .. } => {
                &pr.repo
            }
            Act::StartWorkflow { repo, .. } | Act::PublishRelease { repo, .. } => repo,
            Act::Rerun { run, .. }
            | Act::Cancel { run, .. }
            | Act::ApproveRun { run, .. } => &run.repo,
        }
    }

    /// The pull request it is about; none for a run's, a workflow's or a release's.
    pub fn pr(&self) -> Option<&PullRequestRef> {
        match self {
            Act::Merge { pr, .. } | Act::Approve { pr, .. } | Act::Comment { pr, .. } => {
                Some(pr)
            }
            Act::StartWorkflow { .. }
            | Act::Rerun { .. }
            | Act::Cancel { .. }
            | Act::ApproveRun { .. }
            | Act::PublishRelease { .. } => None,
        }
    }

    /// The commit it is done at.
    pub fn head(&self) -> &Sha {
        match self {
            Act::Merge { head, .. }
            | Act::Approve { head, .. }
            | Act::Comment { head, .. }
            | Act::StartWorkflow { head, .. }
            | Act::Rerun { head, .. }
            | Act::Cancel { head, .. }
            | Act::ApproveRun { head, .. }
            | Act::PublishRelease { head, .. } => head,
        }
    }

    /// The same act at `head`.
    pub fn at(&self, head: &Sha) -> Act {
        let mut act = self.clone();
        match &mut act {
            Act::Merge { head: at, .. }
            | Act::Approve { head: at, .. }
            | Act::Comment { head: at, .. }
            | Act::StartWorkflow { head: at, .. }
            | Act::Rerun { head: at, .. }
            | Act::Cancel { head: at, .. }
            | Act::ApproveRun { head: at, .. }
            | Act::PublishRelease { head: at, .. } => head.clone_into(at),
        }
        act
    }

    /// The page on GitHub to look at where nothing gave a link to what became of it: the pull request, the run, the
    /// workflow's runs, the repository's releases.
    pub fn page(&self) -> String {
        match self {
            Act::Merge { pr, .. } | Act::Approve { pr, .. } | Act::Comment { pr, .. } => {
                pr.to_string()
            }
            Act::Rerun { run, .. }
            | Act::Cancel { run, .. }
            | Act::ApproveRun { run, .. } => run.to_string(),
            Act::StartWorkflow { repo, workflow, .. } => {
                let (repo, file) = (repo.clone(), workflow.clone());
                WorkflowRef { repo, file }.to_string()
            }
            Act::PublishRelease { repo, .. } => {
                format!("https://github.com/{repo}/releases")
            }
        }
    }

    /// What is started for it, one after the other: a merge with an approval is two acts, each with a doer of its own.
    pub fn steps(&self) -> Vec<Act> {
        match self {
            Act::Merge {
                pr,
                head,
                base,
                how,
                approves: true,
            } => vec![
                Act::Approve {
                    pr: pr.clone(),
                    head: head.clone(),
                },
                Act::Merge {
                    pr: pr.clone(),
                    head: head.clone(),
                    base: base.clone(),
                    how: *how,
                    approves: false,
                },
            ],
            act => vec![act.clone()],
        }
    }
}

/// What stood on GitHub before an act's start, which tells its trace from an older one. It is stored with the start, and
/// a part that an older `co` did not write reads as none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    /// When it was read.
    pub at: At,
    /// The login GitHub shows for what the doer does; none for a program whose login the company doesn't name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Whether a program does it. GitHub doesn't show what inputs it starts a workflow with.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub program: bool,
    /// GitHub's number of the newest one there of what the act makes: a run of the workflow, a review of the pull
    /// request, a comment on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newest: Option<u64>,
    /// The approvals the run has that waits for one more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approvals: Vec<RunApproval>,
    /// The branch the pull request is merged into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Whether the pull request was a draft. One that became a draft since is held back, and no start marks it ready.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// Whether the owner pressed a button for it, or has a merge taken back by their recorded word, rather than the
    /// company starting it by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pressed: bool,
}

impl Before {
    /// What stood on a pull request at `at`, whose newest comment was `newest`, before the App wrote another one.
    pub fn comment(at: At, newest: Option<u64>) -> Before {
        Before {
            at,
            by: APP_LOGIN.get().map(str::to_owned),
            program: false,
            newest,
            approvals: Vec::new(),
            base: None,
            draft: false,
            pressed: false,
        }
    }

    /// Whether the owner's account does it; never where the company names none.
    fn by_owner(&self) -> bool {
        self.by.as_deref().is_some_and(|by| by == OWNER_LOGIN)
    }

    /// Whether it is done from the owner's account, and they pressed nothing for it.
    fn by_agent(&self) -> bool {
        !self.pressed && self.by_owner()
    }

    /// Whether a rule of the branch is GitHub's to judge: the owner decided the merge, and it runs on their account.
    /// Any other merge stops at the rule here, since GitHub's call lets an account pass that the rule doesn't bind.
    fn passes_rules(&self) -> bool {
        self.pressed && !self.program && self.by_owner()
    }

    /// Whether `login` is the doer's, as far as the company names it.
    fn names(&self, login: &str) -> bool {
        self.by
            .as_deref()
            .is_none_or(|by| Login::from(by) == Login::from(login))
    }

    /// Whether `login` is the doer's or another one that the company acts by: a member, the daemon and the owner may press one
    /// merge in the same seconds.
    fn is_ours(&self, login: &str) -> bool {
        self.names(login) || Login::from(login).opened_by_us()
    }
}

/// An answer to a run that waited for an approval.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunApproval {
    /// The environment it let the run into, or kept it out of.
    pub environment: String,
    /// Whose login gave it.
    pub by: String,
    /// Whether it was a yes.
    pub approved: bool,
}

/// What GitHub shows of an act after its start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Seen {
    /// It is done.
    Done {
        /// The page that shows it.
        link: Option<String>,
        /// Whose login GitHub shows for it.
        by: Option<String>,
    },
    /// It started a run, which hasn't ended.
    Runs {
        /// The run's page.
        link: String,
        /// Whether the run waits for somebody's approval.
        waits: bool,
    },
    /// The owner pressed it, and it is started once what stands in its way is gone.
    Waits {
        /// What it waits for.
        on: WaitsOn,
        /// The same as GitHub tells it.
        why: String,
    },
    /// It is not done.
    NotDone {
        /// What stands there instead.
        why: String,
    },
    /// Nobody can tell. It is not started again by itself: a second start may be a second act.
    Unknown {
        /// Why.
        why: String,
        /// How long it is worth another read; none where none will tell.
        until: Option<At>,
    },
}

/// What a merge that the owner pressed waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitsOn {
    /// Its conflict with the base is mended.
    Conflict,
    /// A rule that GitHub lets the owner's account pass neither is met, such as a check that runs.
    Rule,
    /// GitHub answers.
    Github,
}

/// What holds back a merge that the owner pressed, as read at one time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldBack {
    /// What the merge waits for.
    pub on: WaitsOn,
    /// The same as GitHub tells it.
    pub why: String,
    /// How the rules of the branch stood, where one holds it back and they were read.
    pub rules: Option<Rules>,
}

/// How a pull request stands before the rules of its branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rules {
    /// The checks they ask for.
    pub checks: RequiredChecks,
    /// The approvals.
    pub decision: Option<ReviewDecision>,
}

impl HeldBack {
    /// Whether the merge may go through all the same: its account may pass what is left of the rules, since no check they
    /// ask for is open, and something changed since the start that met `tried`.
    pub fn may_pass(&self, tried: Option<&HeldBack>) -> bool {
        let passed = |rules: &Rules| rules.checks == RequiredChecks::Passed;
        self.rules.as_ref().is_some_and(passed) && tried != Some(self)
    }

    /// It as the end of a start.
    pub fn seen(&self) -> Seen {
        Seen::Waits {
            on: self.on,
            why: self.why.clone(),
        }
    }
}

/// An act as GitHub takes it and shows it.
pub(crate) trait OnGitHub {
    /// Fills into `before` what stands there; an error where the act can't be done on it. What GitHub still works out
    /// is asked for `again`.
    fn before(
        &self,
        github: &Gh,
        again: AskAgain,
        before: Before,
    ) -> Result<Before, ActError>;

    /// Brings what the act is done on from what stood there `before` to where GitHub takes it, on the account of `sign`,
    /// right before [`OnGitHub::send`].
    fn prepare(
        &self,
        _: &Gh,
        _: AskAgain,
        _: Sign<'_>,
        _: &Before,
    ) -> Result<Prepared, GitHubError> {
        Ok(Prepared::Goes { text: None })
    }

    /// What GitHub shows of the act since `before`. `link` is the run that its start gave.
    fn stood(
        &self,
        github: &Gh,
        before: &Before,
        link: Option<&str>,
    ) -> Result<Stood, GitHubError>;

    /// Whether it waits, after the look `before` its start, for what can pass.
    fn may_wait(&self, _: &Before) -> bool {
        false
    }

    /// What holds it back for a time only, where the owner pressed it, and how GitHub tells it.
    fn waits(&self, _: &Gh, _: &Before) -> Option<HeldBack> {
        None
    }

    /// Why the checks that the branch requires keep it from starting, after the look `before` it: one that hasn't passed,
    /// on a merge that the owner didn't press.
    fn unpassed(&self, _: &Gh, _: &Before) -> Result<Option<String>, GitHubError> {
        Ok(None)
    }

    /// The pull request whose rules hold it back; none for an act on none.
    fn ruled(&self) -> Option<&PullRequestRef> {
        None
    }

    /// Asks GitHub to do it, on the account of `sign`, and gives the run it started, where it starts one.
    /// A run it has just made is asked for `again`.
    fn send(
        &self,
        github: &Gh,
        again: AskAgain,
        sign: Sign<'_>,
        ready: Ready<'_>,
    ) -> Result<Option<String>, GitHubError>;
}

/// What an act is sent with.
pub(crate) struct Ready<'a> {
    /// The look ahead of its start.
    before: &'a Before,
    /// What [`OnGitHub::prepare`] gave for it.
    text: Option<String>,
}

/// Whether an act can be sent.
pub(crate) enum Prepared {
    /// It can.
    Goes {
        /// What a merge writes below the title of its commit; none where GitHub's own text stands.
        text: Option<String>,
    },
    /// It can't, and why.
    Stopped(String),
}

/// What GitHub shows of an act on what was there before.
pub(crate) enum Stood {
    /// It is done.
    Done {
        /// The page that shows it.
        link: String,
        /// Whose login GitHub shows for it, where it shows one.
        by: Option<String>,
    },
    /// It started a run, which hasn't ended.
    Runs {
        /// The run's page.
        link: String,
        /// Whether the run waits for somebody's approval.
        waits: bool,
    },
    /// What GitHub shows doesn't tell.
    Unclear {
        /// Why.
        why: String,
        /// Whether a later read may tell.
        again: bool,
    },
    /// It isn't done and can't be any more, and why.
    Never(String),
    /// It isn't done yet; with why it can't be started now, where something stops it.
    Waits(Option<String>),
}

/// How a doer ended.
pub(crate) enum Ended {
    /// GitHub took it, and gave the run it started or none.
    Took {
        /// The run's page.
        link: Option<String>,
    },
    /// Nothing was started, or GitHub said no, and why.
    Refused(String),
    /// GitHub didn't take it as it stands now, and why: that can pass.
    HeldBack(String),
    /// Nothing was started, as GitHub takes no call for a while, and how it says so.
    Limited(String),
    /// Nobody can tell from its end alone, and why.
    Open(String),
}

/// Why an act can't be started. Nothing was.
#[derive(Debug, thiserror::Error)]
pub enum ActError {
    /// GitHub shows something else than the act names.
    #[error("{0}")]
    Stands(String),
    /// The account that does it can't sign in.
    #[error("no sign-in for it: {0}")]
    SignIn(#[source] Box<dyn Error + Send + Sync>),
    /// It is done from the owner's account, and the settings name none.
    #[error(
        "it is done from the owner's GitHub account, and the settings name none: write `login = \"<it>\"` under `[owner]` in \
         build/company.toml"
    )]
    NoOwnerLogin,
    /// GitHub did not answer as the account signed in.
    #[error("GitHub did not answer the sign-in: {0}")]
    Unanswered(#[source] Box<dyn Error + Send + Sync>),
    /// No doer can start it, or it is several acts, each with a doer of its own.
    #[error("no single start does it")]
    NoStart,
    /// The company's program for it is not there, or is no plain file of its own account.
    #[error("{} can't be run: {why}", .file.display())]
    Program {
        /// Where it should stand.
        file: PathBuf,
        /// What is wrong with it.
        why: String,
    },
    /// GitHub did not say what stands there.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

impl ActError {
    /// Whether GitHub said no to the call itself, so that the same call gets the same answer.
    pub fn refused(&self) -> bool {
        let ActError::GitHub(error) = self else {
            return false;
        };
        !error.limited() && error.refused(|status| (400..500).contains(&status))
    }
}

/// What the company's approval of a pull request comes to at its head, by its review round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Approval {
    /// Every review that the change needs approves it.
    Due {
        /// The head.
        head: Sha,
        /// When the newest of the reviews was given.
        since: At,
    },
    /// Somebody asks for changes there or holds it, so none may stand.
    Undue {
        /// The head.
        head: Sha,
    },
    /// Something is still to come: none is given, and one that stands stays.
    Open,
}

/// The taking back of a merged pull request by the owner's recorded word.
#[derive(Clone, Copy, Debug)]
pub struct TakenBack<'a> {
    /// The pull request.
    pub undone: &'a PullRequestRef,
    /// When the word was recorded, where it links `undone` alone: before that merged, it was the yes to the merge.
    pub said: Option<At>,
}

/// Starts acts and tells what became of them. The caller stores what [`Acting::before`] gives, and only then calls
/// [`Acting::start`]; after a stop in between it calls [`Acting::seen`], never `start` again.
pub trait Acting {
    /// Reads what stands there, and that `doer` can start `act`, which the owner `pressed` or not: their recorded word for
    /// a revert counts as a press. It changes nothing.
    fn before(&self, act: &Act, doer: &Doer, pressed: bool) -> Result<Before, ActError>;

    /// Refuses `act` where it merges anything but `back`, as far as git tells here.
    fn takes_back(&self, _: &Act, back: &TakenBack<'_>) -> Result<(), ActError> {
        let why = format!(
            "whether it only takes back {} is not known here",
            back.undone
        );
        Err(ActError::Stands(why))
    }

    /// Has `doer` start `act` once, then reads what became of it.
    fn start(&self, act: &Act, doer: &Doer, before: &Before) -> Seen;

    /// Reads what became of `act`. `link` is the run its start gave, where that was stored.
    fn seen(&self, act: &Act, before: &Before, link: Option<&str>) -> Seen;

    /// What holds back `act`, which the owner pressed, for a time only; none where nothing does, and where it can't be
    /// done any more.
    fn waits(&self, act: &Act, before: &Before) -> Option<HeldBack>;

    /// Keeps `pr` from being approved from the owner's account by another run until this is dropped; refused while one
    /// does.
    fn reserve(&self, pr: &PullRequestRef) -> Result<FileLock, ActError> {
        Err(ActError::Stands(format!(
            "nobody here approves {pr} from the owner's account"
        )))
    }

    /// Takes back the approval that a start of `act` gave of its commit, where GitHub still shows one. One that the
    /// owner gave himself stays.
    fn withdraw(&self, act: &Act) -> Result<(), ActError> {
        Err(ActError::Stands(format!(
            "no approval of {} can be taken back here",
            act.page()
        )))
    }

    /// Has the App approve `head` of the open `pr`. GitHub's own no is an [`ActError::refused`]; any other error may pass,
    /// and after one that is no answer the approval may stand all the same.
    fn approve(&self, pr: &PullRequestRef, _head: &Sha) -> Result<(), ActError> {
        Err(ActError::Stands(format!(
            "the App can't approve {pr} from here"
        )))
    }

    /// Takes back those of the App's `approvals`, by GitHub's numbers, that still stand on the open `pr`, whatever commit
    /// each was given for, while `head` is its newest commit; whether it is. One that anybody else gave stays.
    fn retract(
        &self,
        pr: &PullRequestRef,
        _head: &Sha,
        _approvals: &BTreeSet<u64>,
    ) -> Result<bool, ActError> {
        Err(ActError::Stands(format!(
            "no approval of {pr} can be taken back here"
        )))
    }

    /// Takes back each approval of the company's from the owner's account that still stands on the open `pr` while no run
    /// approves it, as after a run that died, and answers their commits.
    fn take_back_left(&self, _: &PullRequestRef) -> Result<Vec<Sha>, ActError> {
        Ok(Vec::new())
    }
}

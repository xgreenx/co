//! What GitHub itself records of a pull request's head: who signed in to push it, and which app's checks ran there. A
//! commit's author is only a text, and any app may name its check like another's.

use co_core::{Conclusion, PullRequestRef, Repo, Sha, UrlPath, UrlWord};
use serde::Deserialize;
use serde::de::IgnoredAny;
use thiserror::Error;

use crate::github::Result;
use crate::github::error::GitHubError;
use crate::github::graphql::Author;
use crate::github::login::Login;
use crate::github::reader::Calls;
use crate::github::rest::BaseName;

/// What GitHub records of a pull request's head.
#[derive(Clone, Debug)]
pub struct HeadRecord {
    /// The commit it ends at.
    pub head: Sha,
    /// Whether its branch lies in the repository it goes into.
    pub own: bool,
    /// Whether GitHub merges it by itself once its rules are met.
    pub by_itself: bool,
    /// Each move of its branch, the newest first.
    pub pushes: Vec<Push>,
    /// The checks the rules of its base require.
    pub required: Vec<RequiredRun>,
    /// The checks that ran at `head`, the newest of each.
    pub runs: Vec<HeadRun>,
}

/// One move of a branch.
#[derive(Clone, Debug)]
pub struct Push {
    /// How it moved.
    pub kind: PushKind,
    /// Who was signed in; none for a deleted account.
    pub by: Option<Login>,
    /// The commit it ended at before; of zeros for a new branch.
    pub before: Sha,
    /// The commit it ends at since.
    pub after: Sha,
}

/// How a branch moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushKind {
    /// It was made.
    BranchCreation,
    /// Any other move of it.
    #[serde(other)]
    Moved,
}

/// A check that a rule requires.
#[derive(Clone, Debug, Deserialize)]
pub struct RequiredRun {
    /// Its name.
    #[serde(rename = "context")]
    pub name: String,
    /// The app it has to come from; none where the rule takes it from any.
    #[serde(rename = "integration_id")]
    pub app: Option<u64>,
}

/// A check that ran.
#[derive(Clone, Debug)]
pub struct HeadRun {
    /// Its name.
    pub name: String,
    /// The app that ran it.
    pub app: Option<u64>,
    /// How it ended; none while it runs.
    pub conclusion: Option<Conclusion>,
}

/// What of a head GitHub's own record doesn't bear out.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Unproven {
    /// It is not the newest commit any more.
    #[error("its newest commit is {0} now")]
    Moved(Sha),
    /// Its branch is a fork's.
    #[error("its branch lies in another repository")]
    Fork,
    /// An approval would merge it at GitHub, without another look.
    #[error("GitHub merges it by itself once it is approved")]
    ByItself,
    /// A commit of the branch that no push in the record brought.
    #[error("GitHub's record of pushes doesn't tell who pushed {0}")]
    Unrecorded(Sha),
    /// Somebody else pushed to it.
    #[error("{by} pushed {after}")]
    PushedBy {
        /// Who.
        by: Login,
        /// The commit.
        after: Sha,
    },
    /// No rule of its base requires a check.
    #[error("the rules of its base require no check")]
    NoCheck,
    /// A rule takes this check from any app.
    #[error("the rules of its base take the check {0:?} from any app")]
    AnyApp(String),
    /// This check hasn't passed as the rule asks.
    #[error("the check {0:?} hasn't passed there from the app that the rules name")]
    Unpassed(String),
}

impl HeadRecord {
    /// Whether the record bears out that `head` is the newest commit, that the company's own accounts alone pushed the
    /// branch from its making on, and that each required check passed there, from the app that its rule names.
    pub fn proves(&self, head: &Sha) -> Result<(), Unproven> {
        if self.head != *head {
            return Err(Unproven::Moved(self.head.clone()));
        }
        if !self.own {
            return Err(Unproven::Fork);
        }
        if self.by_itself {
            return Err(Unproven::ByItself);
        }
        self.pushed()?;
        self.checked()
    }

    /// Each push begins where the one before it ended, back to the branch's making.
    fn pushed(&self) -> Result<(), Unproven> {
        let mut ends = &self.head;
        for push in &self.pushes {
            if push.after != *ends {
                break;
            }
            let by = push.by.clone().unwrap_or_else(Login::ghost);
            if !by.opened_by_us() {
                let after = push.after.clone();
                return Err(Unproven::PushedBy { by, after });
            }
            if push.kind == PushKind::BranchCreation {
                return Ok(());
            }
            ends = &push.before;
        }
        Err(Unproven::Unrecorded(ends.clone()))
    }

    fn checked(&self) -> Result<(), Unproven> {
        if self.required.is_empty() {
            return Err(Unproven::NoCheck);
        }
        for RequiredRun { name, app } in &self.required {
            if app.is_none() {
                return Err(Unproven::AnyApp(name.clone()));
            }
            let mut runs = self
                .runs
                .iter()
                .filter(|run| run.name == *name && run.app == *app)
                .peekable();
            let ran = runs.peek().is_some();
            if !ran || !runs.all(|run| run.conclusion == Some(Conclusion::Success)) {
                return Err(Unproven::Unpassed(name.clone()));
            }
        }
        Ok(())
    }
}

/// A pull request, by what its record starts from.
#[derive(Debug, Deserialize)]
struct Recorded {
    head: RecordedHead,
    base: BaseName,
    auto_merge: Option<IgnoredAny>,
}

/// The branch a pull request comes from.
#[derive(Debug, Deserialize)]
struct RecordedHead {
    sha: Sha,
    #[serde(rename = "ref")]
    branch: String,
    /// None once a fork is deleted.
    repo: Option<RecordedRepo>,
}

#[derive(Debug, Deserialize)]
struct RecordedRepo {
    full_name: Repo,
}

/// A move of a branch, whose account GitHub gives with all its fields.
#[derive(Debug, Deserialize)]
struct Moved {
    activity_type: PushKind,
    actor: Option<Author>,
    before: Sha,
    after: Sha,
}

impl From<Moved> for Push {
    fn from(moved: Moved) -> Push {
        Push {
            kind: moved.activity_type,
            by: moved.actor.map(|actor| actor.login),
            before: moved.before,
            after: moved.after,
        }
    }
}

/// A rule of a branch.
#[derive(Debug, Deserialize)]
struct BranchRule {
    parameters: Option<RuleAsks>,
}

/// The checks a rule requires; none on a rule of another kind.
#[derive(Debug, Deserialize)]
struct RuleAsks {
    #[serde(default)]
    required_status_checks: Vec<RequiredRun>,
}

/// A page of the checks at a commit.
#[derive(Debug, Deserialize)]
struct RunsPage {
    check_runs: Vec<ListedRun>,
}

#[derive(Debug, Deserialize)]
struct ListedRun {
    name: String,
    app: Option<RunApp>,
    conclusion: Option<Conclusion>,
}

#[derive(Debug, Deserialize)]
struct RunApp {
    id: u64,
}

impl From<ListedRun> for HeadRun {
    fn from(run: ListedRun) -> HeadRun {
        HeadRun {
            name: run.name,
            app: run.app.map(|app| app.id),
            conclusion: run.conclusion,
        }
    }
}

impl Calls<'_> {
    /// GitHub's record of the head of `pr`.
    pub(crate) fn head_record(&self, pr: &PullRequestRef) -> Result<HeadRecord, GitHubError> {
        let repo = &pr.repo;
        let Recorded { head, base, auto_merge } = self.rest(&format!("repos/{repo}/pulls/{}", pr.number))?;
        let branch = format!("refs/heads/{}", head.branch);
        let moves: Vec<Moved> = self.list(&format!("repos/{repo}/activity?ref={}&per_page=100", UrlWord(&branch)))?;
        let rules: Vec<BranchRule> = self.list(&format!(
            "repos/{repo}/rules/branches/{}?per_page=100",
            UrlPath(&base.name)
        ))?;
        let runs: Vec<RunsPage> = self.pages(&format!("repos/{repo}/commits/{}/check-runs?per_page=100", head.sha))?;
        Ok(HeadRecord {
            own: head.repo.is_some_and(|from| from.full_name == *repo),
            head: head.sha,
            by_itself: auto_merge.is_some(),
            pushes: moves.into_iter().map(Push::from).collect(),
            required: rules
                .into_iter()
                .filter_map(|rule| rule.parameters)
                .flat_map(|asks| asks.required_status_checks)
                .collect(),
            runs: runs
                .into_iter()
                .flat_map(|page| page.check_runs)
                .map(HeadRun::from)
                .collect(),
        })
    }
}

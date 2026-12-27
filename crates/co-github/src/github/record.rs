//! What GitHub itself records of a pull request's head: who signed in to push it, and which app's checks ran there. A
//! commit's author is only a text, and any app may name its check like another's.

use co_core::{
    Conclusion,
    PullRequestRef,
    Repo,
    Sha,
    UrlPath,
    UrlWord,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};
use thiserror::Error;

use crate::github::{
    Result,
    error::GitHubError,
    graphql::Author,
    login::Login,
    reader::Calls,
    rest::BaseName,
};

/// GitHub Actions, among the apps that run checks.
const ACTIONS: u64 = 15368;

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
    /// No rule of its base requires a check, and the company names none.
    #[error(
        "the rules of its base require no check, and `[act.passed_checks]` names none"
    )]
    NoCheck,
    /// A rule takes this check from any app.
    #[error("the rules of its base take the check {0:?} from any app")]
    AnyApp(String),
    /// A check that a rule requires hasn't passed from the rule's app.
    #[error(
        "the check {name:?} hasn't passed there from the app that the rules name: {found}"
    )]
    Unpassed {
        /// Its name.
        name: String,
        /// What its app did there.
        found: Found,
    },
    /// One that the company names hasn't passed.
    #[error(
        "the check {name:?}, which `[act.passed_checks]` names, hasn't passed there from GitHub Actions: {found}. If \
         the job has a new name, that row needs it"
    )]
    NamedUnpassed {
        /// Its name.
        name: String,
        /// What GitHub Actions did there.
        found: Found,
    },
}

/// What an app did with a check that hasn't passed.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Found {
    /// No run of it.
    #[error("it didn't run")]
    None,
    /// A run without an end.
    #[error("it still runs")]
    Running,
    /// A run that ended otherwise.
    #[error("it ended as {0}")]
    Ended(Conclusion),
}

impl HeadRecord {
    /// Whether the record bears out that `head` is the newest commit, that the company's own accounts alone pushed the
    /// branch from its making on, that each required check passed there, from the app that its rule names, and each that
    /// the company `named`, from GitHub Actions.
    pub fn proves(&self, head: &Sha, named: &[String]) -> Result<(), Unproven> {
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
        self.checked(named)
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

    fn checked(&self, named: &[String]) -> Result<(), Unproven> {
        if self.required.is_empty() && named.is_empty() {
            return Err(Unproven::NoCheck);
        }
        let success = |how: &Conclusion| *how == Conclusion::Success;
        for name in named {
            if let Some(found) = self.unpassed(name, ACTIONS, success) {
                let name = name.clone();
                return Err(Unproven::NamedUnpassed { name, found });
            }
        }
        for RequiredRun { name, app } in &self.required {
            let app = app.ok_or_else(|| Unproven::AnyApp(name.clone()))?;
            // GitHub takes a skipped one for passed. So does this look where the company named what may not be skipped.
            let skipped =
                |how: &Conclusion| !named.is_empty() && *how == Conclusion::Skipped;
            if let Some(found) =
                self.unpassed(name, app, |how| success(how) || skipped(how))
            {
                let name = name.clone();
                return Err(Unproven::Unpassed { name, found });
            }
        }
        Ok(())
    }

    /// What `app` did here with the check `name`, unless it ran and each of its runs ended as `passed` takes it.
    fn unpassed(
        &self,
        name: &str,
        app: u64,
        passed: impl Fn(&Conclusion) -> bool,
    ) -> Option<Found> {
        let mut runs = self
            .runs
            .iter()
            .filter(|run| run.name == name && run.app == Some(app))
            .peekable();
        if runs.peek().is_none() {
            return Some(Found::None);
        }
        runs.find_map(|run| match &run.conclusion {
            None => Some(Found::Running),
            Some(how) => (!passed(how)).then(|| Found::Ended(how.clone())),
        })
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
    pub(crate) fn head_record(
        &self,
        pr: &PullRequestRef,
    ) -> Result<HeadRecord, GitHubError> {
        let repo = &pr.repo;
        let Recorded {
            head,
            base,
            auto_merge,
        } = self.rest(&format!("repos/{repo}/pulls/{}", pr.number))?;
        let branch = format!("refs/heads/{}", head.branch);
        let moves: Vec<Moved> = self.list(&format!(
            "repos/{repo}/activity?ref={}&per_page=100",
            UrlWord(&branch)
        ))?;
        let rules: Vec<BranchRule> = self.list(&format!(
            "repos/{repo}/rules/branches/{}?per_page=100",
            UrlPath(&base.name)
        ))?;
        let runs: Vec<RunsPage> = self.pages(&format!(
            "repos/{repo}/commits/{}/check-runs?per_page=100",
            head.sha
        ))?;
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

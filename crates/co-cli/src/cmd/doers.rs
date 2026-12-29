//! Who does the company's acts on GitHub, for the page's buttons and for a member's command alike: both hold the same
//! lock on a page while they start one.

use std::{
    collections::BTreeSet,
    env,
    fs,
    path::PathBuf,
    sync::Arc,
};

use co_command::{
    ghapp::{
        AppConfig,
        AppError,
        Mint,
        Scope,
    },
    git::GitValue,
};
use co_core::{
    Acts,
    ActsError,
    Build,
    Doer,
    Home,
    ProgramSetup,
    PullRequestRef,
    Repo,
    Sha,
    SystemClock,
    daemon::StoreId,
};
use co_github::{
    Act,
    ActError,
    Acting,
    AppSignIn,
    AskAgain,
    Before,
    Doers,
    FetchLogin,
    Gh,
    HeldBack,
    Mirrors,
    Programs,
    Seen,
    Source,
    TakenBack,
};
use co_store::settings::Settings;
use co_sys::FileLock;

use crate::cmd::daemon::copies::{
    CopyUse,
    StateCopies,
};

/// The folder of the acts' locks in [`Home::acts_dir`].
const LOCKS: &str = "locks";

/// git's credential helper that signs in as `gh` does.
pub(crate) const GH_HELPER: &str = "!gh auth git-credential";

/// Who signs in for the copies of the repositories that a company's daemon and commands keep.
pub(crate) trait FetchesAs {
    /// The App where the company has one, else the login `gh` holds. git reads the home folder's `.netrc` before it asks.
    fn fetches_as(&self) -> FetchLogin;
}

impl FetchesAs for Build {
    fn fetches_as(&self) -> FetchLogin {
        match AppConfig::named(self) {
            true => FetchLogin::Helper(GitValue::AppHelper.to_string()),
            false => FetchLogin::Helper(GH_HELPER.to_owned()),
        }
    }
}

/// The App, whose token each act has by itself.
struct Signs(Arc<dyn Mint + Send + Sync>);

impl AppSignIn for Signs {
    type Error = AppError;

    fn token(&self, repo: &Repo) -> Result<String, AppError> {
        self.0.token(&repo.to_string(), Scope::Everything)
    }

    fn unanswered(error: &AppError) -> bool {
        error.unanswered()
    }
}

/// The company's doers, over the `gh` that whoever starts an act holds.
pub struct CompanyDoers {
    github: Arc<Gh>,
    app: Arc<dyn Mint + Send + Sync>,
    settings: Settings,
    /// The folder of the company's own programs.
    programs: PathBuf,
    /// How each of them runs.
    setup: ProgramSetup,
    home: PathBuf,
    locks: PathBuf,
    copies: Mirrors,
}

impl CompanyDoers {
    /// Those of the installed `co` that runs, for the account of `home`, whose daemon keeps its files in `state`. They
    /// mint the App's tokens themselves.
    pub fn installed(
        github: &Arc<Gh>,
        build: &Build,
        settings: &Settings,
        home: &Home,
        store: &StoreId,
    ) -> Result<CompanyDoers, ActsError> {
        let program = env::current_exe()
            .and_then(fs::canonicalize)
            .map_err(ActsError::Program)?;
        let shared = home.acts_dir(store);
        Ok(CompanyDoers {
            github: Arc::clone(github),
            app: Arc::new(build.clone()),
            settings: settings.clone(),
            programs: Acts::beside(&program),
            setup: Acts::installed(build)?.program().clone(),
            home: home.path().to_owned(),
            locks: shared.join(LOCKS),
            copies: Mirrors {
                folder: StateCopies::of(shared).at(CopyUse::Reverts),
                source: Source::github(build.fetches_as()),
                forks: Arc::default(),
            },
        })
    }

    /// These doers, with the App's tokens from `app`.
    pub fn signed_by(self, app: impl Mint + Send + Sync + 'static) -> CompanyDoers {
        CompanyDoers {
            app: Arc::new(app),
            ..self
        }
    }

    fn doers(&self) -> Doers<'_, Signs, SystemClock> {
        Doers {
            github: &self.github,
            app: Signs(Arc::clone(&self.app)),
            programs: Programs {
                folder: self.programs.clone(),
                home: self.home.clone(),
                setup: self.setup.clone(),
                approvals: self.settings.now().config.approvals.clone(),
            },
            locks: self.locks.clone(),
            again: AskAgain::default(),
            clock: SystemClock,
        }
    }
}

impl Acting for CompanyDoers {
    fn before(&self, act: &Act, doer: &Doer, pressed: bool) -> Result<Before, ActError> {
        self.doers().before(act, doer, pressed)
    }

    fn takes_back(&self, act: &Act, back: &TakenBack<'_>) -> Result<(), ActError> {
        let Act::Merge { pr, head, base, .. } = act else {
            return Err(ActError::NoStart);
        };
        match self
            .copies
            .takes_back(&self.github, (pr, head), base, *back)?
        {
            None => Ok(()),
            Some(why) => Err(ActError::Stands(why)),
        }
    }

    fn start(&self, act: &Act, doer: &Doer, before: &Before) -> Seen {
        self.doers().start(act, doer, before)
    }

    fn seen(&self, act: &Act, before: &Before, link: Option<&str>) -> Seen {
        self.doers().seen(act, before, link)
    }

    fn waits(&self, act: &Act, before: &Before) -> Option<HeldBack> {
        self.doers().waits(act, before)
    }

    fn reserve(&self, pr: &PullRequestRef) -> Result<FileLock, ActError> {
        self.doers().reserve(pr)
    }

    fn approve(&self, pr: &PullRequestRef, head: &Sha) -> Result<(), ActError> {
        self.doers().approve(pr, head)
    }

    fn retract(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
        approvals: &BTreeSet<u64>,
    ) -> Result<bool, ActError> {
        self.doers().retract(pr, head, approvals)
    }

    fn withdraw(&self, act: &Act) -> Result<(), ActError> {
        self.doers().withdraw(act)
    }

    fn take_back_left(&self, pr: &PullRequestRef) -> Result<Vec<Sha>, ActError> {
        self.doers().take_back_left(pr)
    }
}

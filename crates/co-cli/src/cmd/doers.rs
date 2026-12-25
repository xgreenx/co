//! Who does the company's acts on GitHub, for the page's buttons and for a member's command alike: both hold the same
//! lock on a page while they start one.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{env, fs};

use co_command::ghapp::{AppError, Mint as _};
use co_core::{Acts, ActsError, Approvals, Build, Doer, Home, Repo, SystemClock};
use co_github::{Act, ActError, Acting, AppSignIn, AskAgain, Before, Doers, Gh, HeldBack, Programs, Seen};

/// The folder of the acts' locks in the daemon's state folder.
const LOCKS: &str = "acts";

/// The App `app.toml` of this build names, read at each act.
struct Signs(Build);

impl AppSignIn for Signs {
    type Error = AppError;

    fn token(&self, repo: &Repo) -> Result<String, AppError> {
        self.0.token(&repo.to_string())
    }
}

/// The company's doers, over the `gh` that whoever starts an act holds.
pub struct CompanyDoers {
    github: Arc<Gh>,
    build: Build,
    approvals: Approvals,
    /// The folder of the company's own programs.
    programs: PathBuf,
    home: PathBuf,
    locks: PathBuf,
}

impl CompanyDoers {
    /// Those of the installed `co` that runs, for the account of `home`, whose daemon keeps its files in `state`.
    pub fn installed(
        github: &Arc<Gh>,
        build: &Build,
        approvals: &Approvals,
        home: &Home,
        state: &Path,
    ) -> Result<CompanyDoers, ActsError> {
        let program = env::current_exe()
            .and_then(fs::canonicalize)
            .map_err(ActsError::Program)?;
        Ok(CompanyDoers {
            github: Arc::clone(github),
            build: build.clone(),
            approvals: approvals.clone(),
            programs: Acts::beside(&program),
            home: home.path().to_owned(),
            locks: state.join(LOCKS),
        })
    }

    fn doers(&self) -> Doers<'_, Signs, SystemClock> {
        Doers {
            github: &self.github,
            app: Signs(self.build.clone()),
            programs: Programs {
                folder: self.programs.clone(),
                home: self.home.clone(),
                approvals: &self.approvals,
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

    fn start(&self, act: &Act, doer: &Doer, before: &Before) -> Seen {
        self.doers().start(act, doer, before)
    }

    fn seen(&self, act: &Act, before: &Before, link: Option<&str>) -> Seen {
        self.doers().seen(act, before, link)
    }

    fn waits(&self, act: &Act, before: &Before) -> Option<HeldBack> {
        self.doers().waits(act, before)
    }
}

//! What a daemon serves, and what it may reach from there.

use std::{
    collections::BTreeMap,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
};

use co_command::ghapp::{
    Age,
    AppError,
    Mint,
    Scope,
};
use co_core::{
    Build,
    Env,
    Home,
    Live,
    Refusal,
    company::places,
};
use co_github::{
    Connections,
    Copies,
    Counts,
    FetchLogin,
    Gh,
    Reach,
    Source,
    TellsCompares,
};
use co_watch::{
    ownlogin::Refused,
    watched::WatchedRows,
};

use super::BUILD;
use crate::cmd::reading::AppReads;

/// Where a rehearsal looks for `gh`: no program can stand there.
const NO_GH: &str = "/dev/null/gh";
/// Where a rehearsal fetches from: no repository can stand there.
const NO_REPOSITORY: &str = "file:///dev/null/";

/// What a daemon's reads of GitHub tell and ask on their way.
pub struct GitHubParts<'a> {
    /// The jobs a head is tested by.
    pub watched: &'a Live<WatchedRows>,
    /// Hears of each account the App gives no token for.
    pub refused: &'a Refused,
    /// Hears of each call.
    pub asked: &'a Counts,
    /// Tell what git itself holds.
    pub copies: &'a Arc<Copies>,
}

/// What a daemon serves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Serves {
    /// The company's own store, with everything a daemon does.
    Company,
    /// A copy of a store, for a test: it takes the owner's words, tells nobody and runs no duty.
    Copy(PathBuf),
    /// A copy that the watcher's duties run over, before the program serves the company.
    Rehearsal(Rehearsal),
}

impl Serves {
    /// The copy `tasks`, the company's own store without one. Refused where this binary may not open that.
    pub fn of(tasks: Option<PathBuf>) -> Result<Serves, Refusal> {
        match tasks {
            Some(tasks) => Ok(Serves::Copy(tasks)),
            None => crate::Company::serves_one().map(|()| Serves::Company),
        }
    }

    /// The copy `tasks` with the watcher's duties, under `home`. Refused where [`Rehearsal::of`] refuses it.
    pub fn rehearsal(
        build: &Build,
        home: &Home,
        tasks: PathBuf,
    ) -> Result<Serves, Refusal> {
        let main = crate::Company::main_checkout_of(build)?;
        Rehearsal::of(tasks, home, &main).map(Serves::Rehearsal)
    }

    /// The copy; none for the company's own store.
    pub fn copy(&self) -> Option<&Path> {
        match self {
            Serves::Company => None,
            Serves::Copy(tasks) => Some(tasks),
            Serves::Rehearsal(rehearsal) => Some(&rehearsal.0),
        }
    }

    /// GitHub through the real `gh` of the main checkout `main`, past the shims, read as the App where it is installed;
    /// over connections of the daemon's own where they can be had; for a rehearsal a `gh` that never starts. For the company a head counts as tested by the jobs that are watched then.
    pub fn github(
        &self,
        main: &Path,
        GitHubParts {
            watched,
            refused,
            asked,
            copies,
        }: GitHubParts<'_>,
    ) -> Gh {
        match self {
            Serves::Company | Serves::Copy(_) => {
                let build = Build::at(main.join(BUILD));
                let reads = AppReads {
                    app: Arc::new(build.clone()),
                    build,
                    refused: refused.clone(),
                };
                let env = Env::current();
                let gh = env.real_tool("gh", main);
                let github = match self {
                    Serves::Company => reads.github_as_it_runs(gh, watched.clone()),
                    // Nothing takes new settings there.
                    Serves::Copy(_) | Serves::Rehearsal(_) => reads.github(gh),
                };
                let github = github
                    .counted_in(asked.clone())
                    .hearing_limits()
                    .copied_in(Arc::clone(copies) as Arc<dyn TellsCompares>);
                match Reach::github(&env).and_then(Connections::to) {
                    Ok(connections) => github.over(connections),
                    Err(error) => {
                        tracing::warn!(%error, "gh carries every read of GitHub");
                        github
                    }
                }
            }
            Serves::Rehearsal(_) => Gh::new(NO_GH),
        }
    }

    /// What mints the App's tokens for the callers of the daemon; for a rehearsal nothing does.
    pub fn app(&self, build: &Build) -> Arc<dyn Mint + Send + Sync> {
        match self {
            Serves::Company | Serves::Copy(_) => Arc::new(build.clone()),
            Serves::Rehearsal(_) => Arc::new(NoApp),
        }
    }

    /// Where git fetches from: a repository of this computer from its checkout below `home`, any other from GitHub, signed
    /// in as `login`. A rehearsal has the first alone, below its own home, and nobody signs in.
    pub fn source(&self, login: FetchLogin, home: &Home) -> Source {
        match self {
            Serves::Company | Serves::Copy(_) => {
                Source::github(login).with_places(places(), home)
            }
            Serves::Rehearsal(_) => Source {
                address: NO_REPOSITORY.to_owned(),
                protocol: "file",
                login: FetchLogin::Nobody,
                checkouts: BTreeMap::new(),
            }
            .with_places(places(), home),
        }
    }
}

/// The App of a rehearsal, which mints nothing.
struct NoApp;

impl NoApp {
    fn refuses<T>() -> Result<T, AppError> {
        Err(AppError::NotHanded("a rehearsal has no App".to_owned()))
    }
}

impl Mint for NoApp {
    fn token(&self, _: &str, _: Scope) -> Result<String, AppError> {
        NoApp::refuses()
    }

    fn reading(&self, _: &str, _: Age) -> Result<String, AppError> {
        NoApp::refuses()
    }

    fn forget(&self, _: &str, _: &str) -> Result<(), AppError> {
        NoApp::refuses()
    }
}

/// A copy of a store that stands by itself, in a home that the company does not live in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rehearsal(PathBuf);

impl Rehearsal {
    /// The copy `tasks`, whose daemon keeps its folders under `home`. Refused where it lies in the main checkout `main`,
    /// where `main` lies under `home`, which then holds the company's sessions and sign-ins, and where the copy is a work
    /// tree of another repository or a link in it leads outside it.
    pub fn of(tasks: PathBuf, home: &Home, main: &Path) -> Result<Rehearsal, Refusal> {
        let (copy, home, main) =
            (Real::of(&tasks)?, Real::of(home.path())?, Real::of(main)?);
        // The store may lie elsewhere, behind a link; a checkout that has none yet is a company without one.
        let store = main.0.join(STORE);
        let store = if store.try_exists().is_ok_and(|there| !there) {
            main.0.clone()
        } else {
            Real::of(&store)?.0
        };
        if copy.0.starts_with(&main.0)
            || copy.0.starts_with(&store)
            || store.starts_with(&copy.0)
        {
            return Err(refused(
                &tasks,
                "holds the company's own store, or lies in its checkout",
            ));
        }
        if main.0.starts_with(&home.0) {
            return Err(refused(
                &home.0,
                "is the home that the company's checkout stands in",
            ));
        }
        if !copy
            .0
            .join(".git")
            .symlink_metadata()
            .is_ok_and(|git| git.is_dir())
        {
            return Err(refused(&tasks, "has no repository of its own"));
        }
        if let Some(link) = copy.link_out(&copy.0)? {
            return Err(refused(&link, "is a link that leads out of the copy"));
        }
        Ok(Rehearsal(tasks))
    }
}

/// The store's folder in the main checkout.
const STORE: &str = ".tasks";

/// Why `path` ends a rehearsal before it begins.
fn refused(path: &Path, why: &str) -> Refusal {
    Refusal::new(format!("co daemon --rehearse: {} {why}", path.display()))
}

/// A path with every link in it followed.
struct Real(PathBuf);

impl Real {
    fn of(path: &Path) -> Result<Real, Refusal> {
        let real = fs::canonicalize(path)
            .map_err(|error| refused(path, &format!("does not read: {error}")))?;
        Ok(Real(real))
    }

    /// The first link in `folder` that leads out of this folder, or nowhere.
    fn link_out(&self, folder: &Path) -> Result<Option<PathBuf>, Refusal> {
        let unread =
            |error: io::Error| refused(folder, &format!("does not read: {error}"));
        for entry in fs::read_dir(folder).map_err(unread)? {
            let entry = entry.map_err(unread)?;
            let (path, kind) = (entry.path(), entry.file_type().map_err(unread)?);
            if kind.is_symlink()
                && !fs::canonicalize(&path).is_ok_and(|to| to.starts_with(&self.0))
            {
                return Ok(Some(path));
            }
            if kind.is_dir()
                && let Some(link) = self.link_out(&path)?
            {
                return Ok(Some(link));
            }
        }
        Ok(None)
    }
}

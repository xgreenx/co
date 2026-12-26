//! The files that a review path of `routing.toml` names, against what their repositories hold.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    Config,
    Repo,
};
use co_github::{
    Mirror,
    Mirrors,
};

use crate::cmd::daemon::copies::{
    CopyUse,
    StateCopies,
};

/// The daemon's copies of the newest main of the repositories.
#[derive(Clone, Debug)]
pub struct NewestMains {
    folder: PathBuf,
}

/// The company's own repository, whose files stand in a checkout.
#[derive(Clone, Copy, Debug)]
pub struct Own<'a> {
    /// Its name, as `owner/name`.
    pub repository: &'a str,
    /// The checkout.
    pub root: &'a Path,
}

impl NewestMains {
    /// Those below the daemon's folder `state`.
    pub fn of(state: PathBuf) -> NewestMains {
        NewestMains {
            folder: StateCopies::of(state).at(CopyUse::Names),
        }
    }

    /// Each path that `routing.toml` in the settings of `own` names alone, where its repository has no such file: a file
    /// renamed, split or gone leaves its reviewers behind. A repository without a copy is not asked, nor are paths with a
    /// `*`.
    pub(crate) fn lacking(&self, own: Own<'_>) -> Vec<String> {
        // Settings that do not load are a fault of the check, told there.
        let Ok(config) = Config::load(&Build::at(own.root.join("build"))) else {
            return Vec::new();
        };
        let mut named: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for rule in &config.routing.paths {
            named
                .entry(&rule.repo)
                .or_default()
                .extend(rule.globs.plain());
        }
        let mut lacking = Vec::new();
        for (repo, mut paths) in named {
            if repo == own.repository {
                paths.retain(|path| !own.root.join(path).is_file());
            } else {
                let Some(files) = self.files(repo) else {
                    continue;
                };
                paths.retain(|path| !files.contains(*path));
            }
            lacking.extend(paths.into_iter().map(|path| {
                format!(
                    "build/routing.toml: {path} is no file on the main of {repo}, so nobody is asked to review it"
                )
            }));
        }
        lacking
    }

    /// The files on the newest main of `repo`; none where no copy tells.
    fn files(&self, repo: &str) -> Option<BTreeSet<String>> {
        let repo: Repo = repo.parse().ok()?;
        Mirror::newest_files(&Mirrors::git_dir(&self.folder, &repo))
    }
}

//! The files a run tests, fixed as one tree of git when it is asked for: the clone may change while the run waits.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use crate::entry::What;
use co_core::{Command, CommandRunner, Env, GitDir, NotASha, Refuses, Repo, RunError, Sha, System};

/// How long git has for each step.
const DEADLINE: Duration = Duration::from_secs(120);

/// A clone's files at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    /// The clone's top folder.
    pub clone: PathBuf,
    /// The folder the files were asked in, within the clone; empty at its top.
    pub folder: PathBuf,
    /// The repository its `origin` names.
    pub repo: Option<Repo>,
    /// Its commit; none before the first.
    pub commit: Option<Sha>,
    /// The tree of its files: tracked ones as they stand, and new ones git does not ignore.
    pub tree: Sha,
}

/// Why a clone's files were not read.
#[derive(Debug, thiserror::Error)]
pub enum TreeError {
    /// The folder is in no clone.
    #[error("{0} is in no git clone")]
    NoClone(PathBuf),
    /// Git did not answer.
    #[error(transparent)]
    Git(#[from] RunError),
    /// Git printed no id.
    #[error("git named no tree: {0}")]
    Id(#[from] NotASha),
    /// The index of its own was not made.
    #[error("no index for the files: {0}")]
    Io(#[from] io::Error),
}

impl Refuses for TreeError {}

impl What {
    /// The commit whose files these are; none when some are not committed.
    pub fn committed(&self) -> Result<Option<&Sha>, TreeError> {
        let (Some(commit), Some(tree)) = (&self.commit, &self.tree) else {
            return Ok(None);
        };
        let of = Files::git(
            &self.clone,
            None,
            &["rev-parse", "--verify", &format!("{commit}^{{tree}}")],
        )?;
        Ok((of.trim() == tree.as_str()).then_some(commit))
    }

    /// Whether these are the files of a commit that a branch at `origin` ends in, as the clone's last push or fetch
    /// left it. Another machine gets no other commit.
    pub fn pushed(&self) -> Result<bool, TreeError> {
        let Some(commit) = self.committed()? else {
            return Ok(false);
        };
        let heads = ["for-each-ref", "--points-at", commit.as_str(), "refs/remotes/origin"];
        Ok(!Files::git(&self.clone, None, &heads)?.is_empty())
    }
}

impl Files {
    /// The files of the clone `folder` is in. The clone's own index stays as it is.
    pub fn of(folder: &Path) -> Result<Files, TreeError> {
        let git = GitDir::of(folder).ok_or_else(|| TreeError::NoClone(folder.to_owned()))?;
        let clone = git.checkout().to_owned();
        let spare = tempfile::tempdir()?;
        let index = spare.path().join("index");
        let own = Files::git(&clone, None, &["rev-parse", "--git-path", "index"])?;
        let own = clone.join(own.trim());
        if own.exists() {
            // A copy keeps what git knows of unchanged files, so it reads only the others.
            fs::copy(&own, &index)?;
        }
        Files::git(&clone, Some(index.as_os_str()), &["add", "-A"])?;
        let tree = Files::git(&clone, Some(index.as_os_str()), &["write-tree"])?
            .trim()
            .parse()?;
        let within = Files::git(folder, None, &["rev-parse", "--show-prefix"])?;
        Ok(Files {
            folder: PathBuf::from(within.trim_end_matches(['\n', '/'])),
            repo: git.origin(),
            commit: Files::git(&clone, None, &["rev-parse", "--verify", "HEAD^{commit}"])
                .ok()
                .and_then(|id| id.trim().parse().ok()),
            clone,
            tree,
        })
    }

    fn git(clone: &Path, index: Option<&OsStr>, args: &[&str]) -> Result<String, TreeError> {
        let mut env = Env::current().real().for_repo();
        if let Some(index) = index {
            env.0.insert("GIT_INDEX_FILE".into(), index.to_owned());
        }
        let argv = ["git"].iter().chain(args).map(|word| (*word).to_owned());
        let done = System::default()
            .run(&Command::new(argv, DEADLINE).cwd(clone).env(env))?
            .checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}

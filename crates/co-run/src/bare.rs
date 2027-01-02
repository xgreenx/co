//! A bare copy of a repository that `co` may read and not write.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    IfThere as _,
    RunError,
    Sha,
};
use tempfile::TempDir;

/// How long git may take for an answer about it.
const GIT: Duration = Duration::from_secs(60);

/// A bare repository, such as the daemon's copy of one. Its branches are those of the repository that it is a copy of.
pub struct BareCopy<'a> {
    folder: &'a Path,
    runner: &'a dyn CommandRunner,
}

/// Why there is no clone over it.
#[derive(Debug, thiserror::Error)]
pub enum BareError {
    /// Its folder is not written.
    #[error("no clone over a bare copy: {0}")]
    Folder(#[from] io::Error),
    /// Git does not answer.
    #[error(transparent)]
    Git(#[from] RunError),
}

impl<'a> BareCopy<'a> {
    /// The one at `folder`; none where a clone with files stands there.
    pub fn at(folder: &'a Path, runner: &'a dyn CommandRunner) -> Option<BareCopy<'a>> {
        let is_bare = !folder.join(".git").exists();
        is_bare.then_some(BareCopy { folder, runner })
    }

    /// Whether its branches hold each of `commits`.
    pub fn holds(&self, commits: &[&Sha]) -> Result<bool, BareError> {
        let commits = commits.iter().map(|commit| commit.as_str());
        let words = ["rev-list", "--max-count=1"].into_iter().chain(commits);
        let words: Vec<&str> = words.chain(["--not", "--branches"]).collect();
        let beyond = self.git(self.folder, &words)?.checked()?.stdout;
        Ok(beyond.is_empty())
    }

    /// A clone of `co`'s own that reads its objects: what git fetches for it goes there. What its newest branch
    /// holds counts there as held by origin's default branch: each branch is the repository's own. It goes with the value.
    pub fn cloned(&self) -> Result<TempDir, BareError> {
        let own = tempfile::tempdir()?;
        self.git(own.path(), &["init", "--quiet", "--template="])?
            .checked()?;
        let git = own.path().join(".git");
        let objects: PathBuf = fs::canonicalize(self.folder.join("objects"))?;
        let mut line = objects.into_os_string();
        line.push("\n");
        let about = git.join("objects/info");
        fs::create_dir_all(&about)?;
        fs::write(about.join("alternates"), line.as_encoded_bytes())?;
        // It names the commits at which the history of a copy with a part of it begins.
        if let Some(shallow) = fs::read(self.folder.join("shallow")).if_there()? {
            fs::write(git.join("shallow"), shallow)?;
        }
        if let Some(newest) = self.newest()? {
            let named = "refs/remotes/origin/newest";
            self.git(own.path(), &["update-ref", named, &newest])?
                .checked()?;
            let head = ["symbolic-ref", "refs/remotes/origin/HEAD", named];
            self.git(own.path(), &head)?.checked()?;
        }
        Ok(own)
    }

    /// The last commit of the branch that was written to last; none where it has no branch.
    fn newest(&self) -> Result<Option<String>, BareError> {
        let words = [
            "for-each-ref",
            "--count=1",
            "--sort=-committerdate",
            "--format=%(objectname)",
            "refs/heads",
        ];
        let told = self.git(self.folder, &words)?.checked()?.stdout;
        let told = String::from_utf8_lossy(&told).trim().to_owned();
        Ok((!told.is_empty()).then_some(told))
    }

    fn git(&self, folder: &Path, words: &[&str]) -> Result<Done, RunError> {
        let git = Command::steady_git(words, GIT)
            .cwd(folder)
            .env(Env::current().real().own_git());
        self.runner.run(&git)
    }
}

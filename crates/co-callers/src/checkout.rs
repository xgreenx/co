//! The files of a commit on the disk, in a folder that is kept from one commit to the next.

use crate::{
    Files,
    Whose,
    submodules::Submodule,
};
use co_core::{
    Command,
    Env,
    IfThere as _,
    Refusal,
    Refuses,
    RunError,
};
use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

/// The folder of the checkout, in that of a build. Nothing of the project runs in it.
pub(crate) const CHECKOUT: &str = "checkout";

/// How long git may take for a step.
pub(crate) const GIT: Duration = Duration::from_secs(60);

/// What git holds while it writes its settings, the list of files and the commit.
const LOCKS: [&str; 3] = ["config.lock", "index.lock", "HEAD.lock"];

/// The file in the checkout's git folder that names the submodules laid in it, a line each.
const LAID: &str = "submodules-laid";

/// Why the files of a commit do not lie there.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CheckoutError {
    /// Git gave no answer.
    #[error(transparent)]
    Git(#[from] RunError),
    /// A file or the folder did not write.
    #[error("{}: {source}", path.display())]
    Io {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl Refuses for CheckoutError {}

impl CheckoutError {
    /// Of a path, the error that names it.
    pub(crate) fn at(path: &Path) -> impl FnOnce(io::Error) -> CheckoutError + use<> {
        let path = path.to_owned();
        move |source| CheckoutError::Io { path, source }
    }
}

impl Files<'_> {
    /// Brings the checkout in `folder` to them: git writes only what differs from the commit before. The clone stays as it
    /// is, with its edits. The checkout holds no commit itself: it reads them from the clone.
    pub(crate) fn lay(&self, folder: &Path, whose: Whose) -> Result<(), CheckoutError> {
        self.fit_the_disk(&[])?;
        self.lay_own(folder, whose)
    }

    /// Writes them into the empty `folder` for a reader that runs nothing. A link of the commit becomes a file that holds
    /// where it leads, so that none of them shows what stands outside the folder.
    pub fn lay_to_read(&self, folder: &Path) -> Result<(), Refusal> {
        self.fit_the_disk(&[]).map_err(Refusal::of)?;
        let env = Env::current().real().own_git();
        self.lay_by(folder, &env, false).map_err(Refusal::of)
    }

    /// Lays them without a look at how much they take.
    fn lay_own(&self, folder: &Path, whose: Whose) -> Result<(), CheckoutError> {
        // A git hook hands on the names of its own repository, which would otherwise be the one written to.
        let env = Env::current().real().for_repo();
        let env = match whose.is_others() {
            false => env,
            // The files of others name filters, of which only this user's settings could make programs.
            true => env.own_git(),
        };
        self.lay_by(folder, &env, true)
    }

    /// The same with `submodules` among them, each at its own commit, and without any other that a checkout before had.
    pub(crate) fn lay_with(
        &self,
        folder: &Path,
        whose: Whose,
        submodules: &[Submodule],
    ) -> Result<(), CheckoutError> {
        let beside = submodules.iter().map(|one| Files {
            clone: &one.git_dir,
            commit: &one.commit,
            runner: self.runner,
        });
        let beside: Vec<_> = beside.collect();
        self.fit_the_disk(&beside)?;
        // Git leaves the files of a submodule that the commit names no more, and cargo would find them.
        let laid = folder.join(".git").join(LAID);
        let before = fs::read_to_string(&laid)
            .if_there()
            .map_err(CheckoutError::at(&laid))?;
        let before = before.iter().flat_map(|paths| paths.lines());
        for path in before.filter(|path| Submodule::may_lie_at(path)) {
            let is_named = submodules.iter().any(|one| one.path() == path);
            if !is_named
                && !leads_away(folder, path).map_err(CheckoutError::at(folder))?
            {
                let gone = folder.join(path);
                fs::remove_dir_all(&gone)
                    .if_there()
                    .map_err(CheckoutError::at(&gone))?;
            }
        }
        self.lay_own(folder, whose)?;
        let paths = submodules.iter().map(|one| format!("{}\n", one.path()));
        // Before their files, so that a build which is cut leaves none unknown.
        fs::write(&laid, paths.collect::<String>()).map_err(CheckoutError::at(&laid))?;
        for (one, files) in submodules.iter().zip(&beside) {
            let at = folder.join(one.path());
            if leads_away(folder, one.path()).map_err(CheckoutError::at(&at))? {
                let out = io::Error::other("a link of the commit leads out of its files");
                return Err(CheckoutError::at(&at)(out));
            }
            files.lay_by(&at, &Env::current().real().own_git(), false)?;
        }
        Ok(())
    }

    /// Brings the checkout in `folder` to them by a git of `env`. A link of the commit is one on the disk too where it has
    /// `links`; else it is a file that holds where it leads.
    fn lay_by(&self, folder: &Path, env: &Env, links: bool) -> Result<(), CheckoutError> {
        let failed = CheckoutError::at;
        fs::create_dir_all(folder).map_err(failed(folder))?;
        let links = format!("core.symlinks={links}");
        let git = |args: &[&str], at: &Path| {
            let args = [&["-c", &links], args].concat();
            self.runner
                .run(&Command::git(&args, GIT).cwd(at).env(env.clone()))
        };
        let objects = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ];
        let objects = git(&objects, self.clone)?.checked()?.stdout;
        // A git that was killed leaves its locks there, which stop each later one. Nobody else writes to this folder now.
        for lock in LOCKS {
            let lock = folder.join(".git").join(lock);
            fs::remove_file(&lock).if_there().map_err(failed(&lock))?;
        }
        git(&["init", "--quiet"], folder)?.checked()?;
        let from = folder.join(".git/objects/info/alternates");
        fs::write(&from, objects).map_err(failed(&from))?;
        // It answers with a failure where a file differs, which the next one mends. Without it, git writes each file anew
        // in a folder that was copied, and all would compile again.
        git(&["update-index", "-q", "--refresh"], folder)?;
        let commit = self.commit.to_string();
        git(&["read-tree", "--reset", "-u", &commit], folder)?.checked()?;
        // For a build script that asks which commit it is.
        git(&["update-ref", "--no-deref", "HEAD", &commit], folder)?.checked()?;
        Ok(())
    }
}

/// Whether a link stands on the way from `code` to `path` below it, or at its end.
fn leads_away(code: &Path, path: &str) -> io::Result<bool> {
    let mut at = code.to_owned();
    for part in Path::new(path) {
        at.push(part);
        match fs::symlink_metadata(&at).if_there()? {
            Some(found) if found.is_symlink() => return Ok(true),
            Some(_) => {}
            None => break,
        }
    }
    Ok(false)
}

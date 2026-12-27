//! The files of a commit on the disk, in a folder that is kept from one commit to the next.

use crate::{
    Files,
    Whose,
};
use co_core::{
    Command,
    Env,
    IfThere as _,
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

/// How long git may take for a step.
const GIT: Duration = Duration::from_secs(60);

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

impl Files<'_> {
    /// Brings the checkout in `folder` to them: git writes only what differs from the commit before. The clone stays as it
    /// is, with its edits. The checkout holds no commit itself: it reads them from the clone.
    pub(crate) fn lay(&self, folder: &Path, whose: Whose) -> Result<(), CheckoutError> {
        if self.fill(folder, whose).is_ok() {
            return Ok(());
        }
        // A git that was killed leaves its lock there, which stops each later one. What fails in a new folder too is told.
        fs::remove_dir_all(folder)
            .if_there()
            .map_err(|source| CheckoutError::Io {
                path: folder.to_owned(),
                source,
            })?;
        self.fill(folder, whose)
    }

    fn fill(&self, folder: &Path, whose: Whose) -> Result<(), CheckoutError> {
        let failed = |path: &Path| {
            let path = path.to_owned();
            move |source| CheckoutError::Io { path, source }
        };
        fs::create_dir_all(folder).map_err(failed(folder))?;
        // A git hook hands on the names of its own repository, which would otherwise be the one written to.
        let env = Env::current().real().for_repo();
        let env = match whose.is_others() {
            false => env,
            // The files of others name filters, of which only this user's settings could make programs.
            true => env.own_git(),
        };
        let git = |args: &[&str], at: &Path| {
            self.runner
                .run(&Command::git(args, GIT).cwd(at).env(env.clone()))
        };
        let objects = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ];
        let objects = git(&objects, self.clone)?.checked()?.stdout;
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

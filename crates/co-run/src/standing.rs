//! The folder in which a run of a commit finds what the run before it on the same work compiled. There is one for the main
//! branch and one for each request, which begins as a copy of main's. Each is built in at the one path of its lane's place,
//! and rests beside the copies under its own name.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    BeginsAnother as _,
    IfThere as _,
    Repo,
    Stand,
};
use co_sys::{
    OwnFolder as _,
    Process,
};
use rustix::process::{
    Pid,
    Signal,
    kill_process,
};

use crate::{
    copies::{
        CopyError,
        OF_COMMIT,
    },
    line::Line,
};

/// The folder of those that rest, beside the copies. The lock keeps it as it does each name with this ending.
pub(crate) const KEPT: &str = "kept-commit";
/// The build output and the packages stay from run to run, and the files, of which git writes those that differ.
const STAYS: &[&str] = &["files", "target", PACKAGES];
/// Cargo's own folder of a run, of which the packages alone stay: its settings there would hold for the next run.
pub(crate) const PACKAGES: &str = "cargo";
const FETCHED: &[&str] = &["registry", "git"];
/// How long a program that was killed has to be gone, and how often that is looked at: the system tells nobody but its
/// parent.
const GONE: Duration = Duration::from_secs(10);
const LOOKS: Duration = Duration::from_millis(20);

/// Where the runs of a commit at one place of a lane build.
#[derive(Clone, Debug)]
pub(crate) struct Standing {
    stand: Stand,
}

/// The folder of one line of work, for the runs of one repository at one place of a lane.
#[derive(Debug)]
pub(crate) struct OfLine {
    standing: Standing,
    of_repo: PathBuf,
    repo: Repo,
    line: Line,
}

impl Standing {
    /// That of the copy `name` in `copies`.
    pub(crate) fn of(copies: &Path, name: &str) -> Standing {
        let place = name.strip_suffix(OF_COMMIT).unwrap_or(name);
        let of = copies.join(KEPT).join(place);
        Standing {
            stand: Stand {
                at: copies.join(name),
                link: of.join("stands"),
                of,
            },
        }
    }

    /// Whether a kept folder stands there.
    pub(crate) fn is_of_line(&self) -> bool {
        self.stand.link.is_symlink()
    }

    /// The folder of `line` of `repo`.
    pub(crate) fn line(self, repo: &Repo, line: Line) -> OfLine {
        OfLine {
            of_repo: self.stand.of.join(repo.to_string()),
            repo: repo.clone(),
            line,
            standing: self,
        }
    }

    /// Gives the folder that stands there its own name again, once nothing runs in it. Whoever calls this has the place for
    /// itself.
    pub(crate) fn leave(&self) -> io::Result<()> {
        self.stand.at.end_programs()?;
        self.stand.leave()
    }
}

impl OfLine {
    /// The folder by its own name.
    pub(crate) fn own(&self) -> PathBuf {
        self.folder(self.line)
    }

    fn folder(&self, line: Line) -> PathBuf {
        self.of_repo.join(line.name())
    }

    /// Has it stand at the place with what stays of the run before, and tells what the run finds there.
    pub(crate) fn begin(&self) -> Result<String, CopyError> {
        let at = &self.standing.stand.at;
        self.standing.leave().map_err(CopyError::io(at))?;
        let (own, main) = (self.own(), self.folder(Line::Main));
        if self.line == Line::Other {
            own.remove_own().map_err(CopyError::io(&own))?;
        }
        fs::create_dir_all(&self.of_repo).map_err(CopyError::io(&self.of_repo))?;
        let finds = match (own.exists(), main.exists()) {
            (true, _) => "what the run before on this work compiled",
            (false, true) => {
                main.begin(&own)?;
                "a copy of what the last run of the main branch compiled"
            }
            (false, false) => {
                fs::create_dir(&own).map_err(CopyError::io(&own))?;
                "nothing compiled"
            }
        };
        let named = own.with_extension("line");
        self.standing
            .stand
            .take(&own, &named)
            .map_err(CopyError::io(at))?;
        let files = at.join("files");
        let owner = files.join(self.repo.owner());
        for (folder, stays) in [
            (at.as_path(), STAYS),
            (&at.join(PACKAGES), FETCHED),
            (&files, &[self.repo.owner()]),
            (&owner, &[self.repo.name()]),
        ] {
            folder.keep_only(stays).map_err(CopyError::io(folder))?;
        }
        Ok(format!("it finds {finds}"))
    }

    /// Has it rest again after the run; that of a commit that is nobody's goes.
    pub(crate) fn end(&self) -> Result<(), CopyError> {
        let at = &self.standing.stand.at;
        self.standing.leave().map_err(CopyError::io(at))?;
        let own = self.own();
        match self.line {
            Line::Other => own.remove_own().map_err(CopyError::io(&own)),
            Line::Main | Line::Request(_) => Ok(()),
        }
    }
}

/// What a run leaves in its folder.
trait LeftBehind {
    /// Ends each program of this user that was started from a file in it, and waits until it is gone.
    fn end_programs(&self) -> io::Result<()>;

    /// Removes all in it but what `stays` names. One that is not there holds nothing; a link or a file in its place goes.
    fn keep_only(&self, stays: &[&str]) -> io::Result<()>;
}

impl LeftBehind for Path {
    #[expect(
        clippy::disallowed_methods,
        reason = "the system tells nobody but its parent when a process is gone"
    )]
    fn end_programs(&self) -> io::Result<()> {
        let Some(real) = self.canonicalize().if_there()? else {
            return Ok(());
        };
        let until = Instant::now() + GONE;
        loop {
            let users = Process::of_user()?;
            let left: Vec<Process> = users
                .into_iter()
                .filter(|one| one.file().is_some_and(|file| file.starts_with(&real)))
                .collect();
            if left.is_empty() {
                return Ok(());
            }
            if Instant::now() >= until {
                let left = left.iter().map(|one| one.0.to_string());
                let left = left.collect::<Vec<_>>().join(", ");
                return Err(io::Error::other(format!(
                    "programs of a run before go on there: {left}"
                )));
            }
            for one in left.iter().filter_map(|one| Pid::from_raw(one.0)) {
                // One that ended meanwhile is gone.
                let _ = kill_process(one, Signal::KILL);
            }
            thread::sleep(LOOKS);
        }
    }

    fn keep_only(&self, stays: &[&str]) -> io::Result<()> {
        let Some(is) = fs::symlink_metadata(self).if_there()? else {
            return Ok(());
        };
        if !is.is_dir() {
            return fs::remove_file(self);
        }
        for one in fs::read_dir(self)? {
            let one = one?;
            if stays.iter().any(|name| one.file_name() == *name) {
                continue;
            }
            match one.file_type()?.is_dir() {
                true => one.path().remove_own()?,
                false => fs::remove_file(one.path())?,
            }
        }
        Ok(())
    }
}

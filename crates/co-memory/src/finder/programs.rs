//! The programs of the looks that run, each noted by its process: a daemon that ends leaves them running, and whoever finds the
//! notes ends them.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    Pid,
    ProcessStart,
    Replace as _,
};
use co_sys::OwnFolder as _;

/// The folder of the notes in the daemon's state folder.
const FOLDER: &str = "memory-looks";

/// The notes of one store's daemon.
#[derive(Clone, Debug)]
pub struct LookPrograms {
    folder: PathBuf,
}

impl LookPrograms {
    /// Those below the daemon's state folder `state`.
    pub fn below(state: &Path) -> LookPrograms {
        LookPrograms {
            folder: state.join(FOLDER),
        }
    }

    fn note(&self, pid: Pid) -> PathBuf {
        self.folder.join(pid.0.to_string())
    }

    /// Notes the program that runs as `pid`. One that is not noted runs on, and only the daemon ends it then.
    pub(crate) fn began(&self, pid: Pid) {
        let Some(process) = pid.read() else {
            return;
        };
        let noted = self.folder.make_own().and_then(|()| {
            let start = serde_json::to_vec(&process.start()).map_err(io::Error::other)?;
            self.note(pid).replace_with(&start)
        });
        if let Err(error) = noted {
            tracing::warn!(%error, "co memory: a look's program is not noted");
        }
    }

    /// Forgets the one that ran as `pid`.
    pub(crate) fn ended(&self, pid: Pid) {
        if let Err(error) = fs::remove_file(self.note(pid)).if_there() {
            tracing::warn!(%error, "co memory: the note of a look's program stays");
        }
    }

    /// Ends each noted program with its group: what a daemon that is gone has left, or this one at its end.
    pub fn end(&self) -> io::Result<()> {
        for noted in fs::read_dir(&self.folder).if_there()?.into_iter().flatten() {
            let path = noted?.path();
            let start = fs::read(&path).if_there()?;
            let start = start.map(|start| serde_json::from_slice::<ProcessStart>(&start));
            if let Some(Ok(start)) = start {
                start.kill_group();
            }
            fs::remove_file(path).if_there()?;
        }
        Ok(())
    }
}

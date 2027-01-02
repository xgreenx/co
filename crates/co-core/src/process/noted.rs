//! Programs that lead a group of their own, each noted by its process while it runs: a daemon that ends leaves them running,
//! and whoever finds the notes ends them.

use std::{
    fs::{
        self,
        DirBuilder,
    },
    io,
    os::unix::fs::DirBuilderExt as _,
    path::PathBuf,
};

use crate::{
    Command,
    CommandRunner,
    Done,
    IfThere as _,
    Pid,
    ProcessStart,
    Replace as _,
    RunError,
    System,
};

/// The notes of the programs that one part of a daemon runs, in a folder of their own.
#[derive(Clone, Debug)]
pub struct NotedPrograms {
    folder: PathBuf,
}

impl NotedPrograms {
    /// Those in `folder`.
    pub fn at(folder: PathBuf) -> NotedPrograms {
        NotedPrograms { folder }
    }

    fn note(&self, pid: Pid) -> PathBuf {
        self.folder.join(pid.0.to_string())
    }

    /// Notes the program that runs as `pid`; whether it did. One that is not noted runs on, and only the daemon ends it then.
    fn began(&self, pid: Pid) -> bool {
        let Some(process) = pid.read() else {
            return false;
        };
        let made = DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.folder);
        let noted = made.and_then(|()| {
            let start = serde_json::to_vec(&process.start()).map_err(io::Error::other)?;
            self.note(pid).replace_with(&start)
        });
        noted
            .inspect_err(|error| {
                tracing::warn!(folder = %self.folder.display(), %error, "co: a program that runs is not noted");
            })
            .is_ok()
    }

    /// Forgets the one that ran as `pid`; whether its note was there, which [`NotedPrograms::end`] takes away first.
    fn ended(&self, pid: Pid) -> bool {
        match fs::remove_file(self.note(pid)).if_there() {
            Ok(removed) => removed.is_some(),
            Err(error) => {
                tracing::warn!(folder = %self.folder.display(), %error, "co: the note of a program that ended stays");
                true
            }
        }
    }

    /// Ends each noted program with its group: what a daemon that is gone has left, or this one at its end. Whoever runs one
    /// here hears [`RunError::Left`].
    pub fn end(&self) -> io::Result<()> {
        for noted in fs::read_dir(&self.folder).if_there()?.into_iter().flatten() {
            let path = noted?.path();
            let start = fs::read(&path).if_there()?;
            let start = start.map(|start| serde_json::from_slice::<ProcessStart>(&start));
            fs::remove_file(path).if_there()?;
            if let Some(Ok(start)) = start {
                start.kill_group();
            }
        }
        Ok(())
    }
}

impl CommandRunner for NotedPrograms {
    /// Runs `command` by the system, noted while it runs where it leads a group. One of the daemon's own group ends with that.
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let mut runs = None;
        let done = System::default().run_noted(command, |pid| {
            if command.is_guest() && self.began(pid) {
                runs = Some(pid);
            }
        });
        match runs {
            Some(pid) if !self.ended(pid) => Err(RunError::Left {
                program: command.program(),
            }),
            _ => done,
        }
    }
}

//! A program of ours that reads texts of other people in a fence: it writes for a moment alone, reads nothing of this user's,
//! reaches no other machine and starts no other program.

use crate::fence::{
    Bounds,
    Fence,
    FenceError,
    May,
    Wall,
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
};
use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        Instant,
    },
};

/// Such a program with its words. All its runs share one time.
#[derive(Clone, Debug)]
pub struct Alone {
    /// The program, by its path without links.
    program: PathBuf,
    words: Vec<String>,
    time: Duration,
    fence: Fence,
}

impl Alone {
    /// `program` with `words`, whose time begins now. The fence's own folder is `folder`, which no other fence may have
    /// meanwhile.
    pub fn of(
        folder: &Path,
        (program, words): (&Path, Vec<String>),
        bounds: Bounds,
        runner: &dyn CommandRunner,
    ) -> Result<Alone, FenceError> {
        let began = Instant::now();
        let real = |path: &Path| {
            path.canonicalize().map_err(|source| FenceError::Io {
                path: path.to_owned(),
                source,
            })
        };
        fs::create_dir_all(folder).map_err(|source| FenceError::Io {
            path: folder.to_owned(),
            source,
        })?;
        let fence = Fence::around(
            &real(folder)?,
            Vec::new(),
            (Wall::Own, bounds, began),
            runner,
        )?;
        Ok(Alone {
            program: real(program)?,
            words,
            time: bounds.time,
            fence,
        })
    }

    /// Starts it on `input` and waits for its end. A run that passes a bound is [`RunError::Timeout`], and so is each one once
    /// the time is over, which starts nothing.
    pub fn run(
        &self,
        input: Vec<u8>,
        runner: &dyn CommandRunner,
    ) -> Result<Done, RunError> {
        let program = self.program.display().to_string();
        let over = RunError::Timeout {
            program: program.clone(),
            deadline: self.time,
        };
        if self.fence.is_over() {
            return Err(over);
        }
        let words = [program].into_iter().chain(self.words.iter().cloned());
        let command = Command::new(words, self.time)
            .cwd(self.fence.moment())
            .env(self.fence.env(&[]))
            .input(input);
        let may = May {
            starts: vec![self.program.clone()],
            ..May::default()
        };
        match self.fence.lets(may, runner).run(&command) {
            // The processor's own limit may end it first.
            Ok(done) if done.succeeded() || !self.fence.is_over() => Ok(done),
            Err(error @ RunError::Spawn { .. }) => Err(error),
            Ok(_) | Err(_) => Err(over),
        }
    }
}

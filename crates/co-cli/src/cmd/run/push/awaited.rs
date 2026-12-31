//! The wait of a `git push` for the run that checks its commit and sends it, whose end it prints.

use std::{
    fmt,
    io::{
        self,
        Write as _,
    },
    process::ExitCode,
    sync::mpsc::{
        self,
        Receiver,
        RecvTimeoutError,
    },
};

use co_core::{
    Refusal,
    Repo,
};
use co_run::{
    End,
    Entry,
    Parts,
    Reader,
    Runs,
    RunsError,
    Seen,
    State,
};
use co_watch::{
    kernel::Kernel,
    watcher::Input,
};

use super::LOOK;
use crate::cmd::run::Queue;

/// A push that this process waits for.
pub(crate) struct Awaited<'q> {
    pub(crate) runs: &'q Runs,
    /// The run that makes it.
    pub(crate) id: u64,
    /// What keeps the message about its end back; none where it is another member's, who reads that message.
    pub(crate) reader: Option<Reader>,
}

/// What a push waits for: one of its checks, before its turn or in it.
struct Step<'q> {
    runs: &'q Runs,
    check: Seen,
}

impl Step<'_> {
    /// What tells one step from another.
    fn key(&self) -> (u64, bool) {
        (self.check.entry.id, self.waits())
    }

    fn waits(&self) -> bool {
        self.check.state == State::Waiting
    }

    /// How many of the runs that wait for a place on another machine have their turn before it; none where it waits for none
    /// there, as in a queue of this machine. A run that the other machine did not answer is passed over until it does.
    fn before(&self) -> Result<Option<usize>, RunsError> {
        let seen = self.runs.unsettled()?;
        let is_own = |entry: &Entry| entry.id == self.check.entry.id;
        let may_go = seen
            .iter()
            .filter(|run| run.entry.shut.is_none() || is_own(&run.entry));
        let turns = Parts::of(&seen).turns_there(may_go);
        Ok(turns.into_iter().position(is_own))
    }
}

impl fmt::Display for Step<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entry = &self.check.entry;
        write!(f, "run {}, `{}`", entry.id, entry.what.said())?;
        for carried in &entry.what.carries {
            write!(f, " and `{}`", carried.said())?;
        }
        if !self.waits() {
            return f.write_str(", which goes on now");
        }
        match self.before() {
            Ok(None) => f.write_str(", which waits in the queue"),
            Ok(Some(0)) => f.write_str(", which is next in the queue"),
            Ok(Some(1)) => f.write_str(", which waits in the queue behind 1 other"),
            Ok(Some(others)) => {
                write!(f, ", which waits in the queue behind {others} others")
            }
            Err(error) => {
                tracing::warn!(%error, "co git push: its place in the queue is not known");
                f.write_str(", which waits in the queue")
            }
        }
    }
}

impl Awaited<'_> {
    /// Waits for the end of the push and prints it: success only where the commit was pushed.
    pub(crate) fn ends(self) -> Result<ExitCode, Refusal> {
        let (seen, shown) = self.over()?;
        let pushed = seen.state == State::Ended(End::Passed);
        let told = seen
            .entry
            .printed(&shown)
            .unwrap_or_else(|| self.runs.unsaid(&seen));
        // An end that nobody could read is told by a message.
        let is_read = io::stderr()
            .write_all(format!("{told}\n").as_bytes())
            .is_ok();
        if let Some(reader) = self.reader.filter(|_| is_read)
            && let Err(error) = reader.printed()
        {
            // The end is known here all the same; its owner reads it once more in a message.
            tracing::warn!(id = self.id, %error, "co git push: that its end was printed is not noted");
        }
        Ok(match pushed {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        })
    }

    /// The run once it is over, and what was printed of its finds. Each step that it comes to is printed as it begins, and
    /// what it found once it is over.
    fn over(&self) -> Result<(Seen, String), Refusal> {
        let changes = QueueChanges::of(self.runs)?;
        let (mut told, mut shown) = (Vec::new(), String::new());
        loop {
            // A step begins after the finds before it are written, so they are read after the steps.
            let checks = self.runs.checking(self.id)?;
            let seen = self.runs.one(self.id)?;
            if !seen.state.open() {
                return Ok((seen, shown));
            }
            if let Some(found) = seen.entry.found_since(&shown)
                && writeln!(io::stderr(), "{found}\n").is_ok()
            {
                shown = seen.entry.finds.unwrap_or_default();
            }
            for check in checks {
                let step = Step {
                    runs: self.runs,
                    check,
                };
                // The job that carries it is told in its place.
                if step.check.entry.what.carried_by.is_some()
                    || told.contains(&step.key())
                {
                    continue;
                }
                told.push(step.key());
                writeln!(io::stderr(), "co: the push waits for {step}").ok();
            }
            changes.next()?;
        }
    }
}

/// What changes in the folder of the queue, as it happens.
struct QueueChanges {
    heard: Receiver<Input>,
    /// It tells of them as long as it lives.
    _kernel: Kernel,
}

impl QueueChanges {
    fn of(runs: &Runs) -> Result<QueueChanges, Refusal> {
        let (inputs, heard) = mpsc::channel();
        let kernel = Kernel::start(inputs).map_err(QueueChanges::unheard)?;
        kernel
            .follow(runs.folder())
            .map_err(QueueChanges::unheard)?;
        Ok(QueueChanges {
            heard,
            _kernel: kernel,
        })
    }

    /// Waits for the next one, or until it is time for a look without news.
    fn next(&self) -> Result<(), Refusal> {
        match self.heard.recv_timeout(LOOK) {
            Ok(_) | Err(RecvTimeoutError::Timeout) => Ok(()),
            Err(error @ RecvTimeoutError::Disconnected) => {
                Err(QueueChanges::unheard(error))
            }
        }
    }

    fn unheard(error: impl fmt::Display) -> Refusal {
        Refusal::new(format!("the queue is not followed: {error}"))
    }
}

impl Queue<'_, '_> {
    /// Waits until no run has a commit checked for a push to `branch` of `repo` any more, and says which one it waits for:
    /// whether there was one. What was read of the branch before is old then.
    pub(crate) fn pushes_end(&self, repo: &Repo, branch: &str) -> Result<bool, Refusal> {
        if self.runs.pushing_to(repo, branch)?.is_empty() {
            return Ok(false);
        }
        let changes = QueueChanges::of(&self.runs)?;
        let mut told = None;
        while let Some(push) = self.runs.pushing_to(repo, branch)?.first() {
            let (id, owner) = (push.entry.id, &push.entry.what.owner);
            if told.replace(id) != Some(id) {
                // Standard error may be closed; the wait goes on.
                writeln!(
                    io::stderr(),
                    "co: run {id} of {owner} still checks a push to {branch}. This call waits for its end and goes on by \
                     itself. Cut off, it loses nothing: run it again."
                )
                .ok();
            }
            changes.next()?;
        }
        Ok(true)
    }
}

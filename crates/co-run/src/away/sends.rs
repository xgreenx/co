//! A run that goes to another machine at its turn.

use std::{
    io::Write,
    path::Path,
    sync::Arc,
    thread,
};

use co_core::{
    At,
    CommandRunner,
    Repo,
    Sha,
};

use super::{
    Away,
    Goes,
    Job,
    Leaves,
    Look,
    Machine,
    Parcel,
    Search,
    Stays,
    git::{
        Git,
        Objects,
    },
};
use crate::entry::What;

/// All it takes to send a run: what may leave is asked again at the turn, since a branch can be hidden, or what was public
/// taken back, while the run waits.
pub struct Sends<'a> {
    /// The settings.
    pub leaves: Leaves,
    /// Where strangers read the repositories: [`GITHUB`](super::GITHUB).
    pub github: &'a str,
    /// The search before a push.
    pub search: &'a dyn Search,
    /// Starts git over the clone.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// The other machine, or why there is none.
    pub machine: Result<Machine, Stays>,
}

impl Sends<'_> {
    /// Begins to ask GitHub what it shows of `repo`, the repository of `clone`; none where no machine takes a run.
    pub fn look(&self, clone: &Path, repo: &Repo) -> Option<Look> {
        let machine = self.machine.is_ok();
        machine.then(|| Look::begin(self.github, Arc::clone(&self.runner), clone, repo))
    }

    /// Where `what`, added at `since`, runs, by `look` where GitHub was asked already.
    pub fn goes(&self, what: &What, since: At, look: Option<Look>) -> Goes {
        Goes::of(what, &self.job(what, since, look).map(|(_, job)| job))
    }

    /// The machine and what it is asked for.
    fn job(
        &self,
        what: &What,
        since: At,
        look: Option<Look>,
    ) -> Result<(&Machine, Job), Stays> {
        let machine = self.machine.as_ref().map_err(Stays::clone)?;
        let away = Away {
            leaves: &self.leaves,
            github: self.github,
            search: self.search,
            runner: &*self.runner,
        };
        Ok((machine, away.job(what, since, look)?))
    }

    /// Runs `what`, added at `since`, over there and gives its exit code. `waits` stands while it waits for a place.
    pub(crate) fn run(
        &self,
        what: &What,
        since: At,
        waits: &Path,
        log: &mut impl Write,
    ) -> Result<i32, Stays> {
        let (machine, job) = self.job(what, since, None)?;
        let runner = &*self.runner;
        let git = Git {
            clone: &what.clone,
            runner,
        };
        let objects = Objects::of(&git)?;
        // Its difference where one from the commit that the machine has may go, else all files.
        let files = |held: Option<&Sha>| match held.zip(job.shown.as_ref()) {
            Some((held, main)) if objects.compares(held, &job.commit, main)? => objects
                .difference(held, &job.commit)
                .map(Parcel::Difference),
            _ => objects.archive(&job.commit).map(Parcel::Tar),
        };
        thread::scope(|both| {
            // Looked up while the job runs: it takes seconds, and the line stands at the end.
            let unbuilt = both.spawn(|| job.unbuilt(&what.clone, runner));
            let code = machine.run(&job, files, waits, log)?;
            let told = match unbuilt.join() {
                Ok(Ok(files)) if files.is_empty() => return Ok(code),
                Ok(Ok(files)) => {
                    let files: Vec<String> = files.into_iter().collect();
                    format!(
                        "away: this change touches files with code for macOS alone, which nothing built there: {}",
                        files.join(", ")
                    )
                }
                Ok(Err(why)) => format!(
                    "away: whether code for macOS alone changed is not known: {why}"
                ),
                Err(_) => {
                    "away: whether code for macOS alone changed is not known".to_owned()
                }
            };
            if let Err(error) = writeln!(log, "{told}") {
                tracing::warn!(%error, "co run: a line of the log is not written");
            }
            Ok(code)
        })
    }
}

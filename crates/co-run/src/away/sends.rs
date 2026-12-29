//! A run that goes to another machine at its turn.

use std::{
    cell::RefCell,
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
    Offers,
    Parcel,
    Search,
    Stays,
    Tests,
    git::{
        Git,
        Objects,
    },
    hosted::{
        Branch,
        Host,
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
    /// Who hears what GitHub says of a commit that a run pushed.
    pub tests: &'a dyn Tests,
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
    ) -> Result<(Result<&Machine, Stays>, Job), Stays> {
        let machine = self.machine.as_ref().map_err(Stays::clone);
        // GitHub's machines answer also while the other one is silent.
        if let Err(why) = &machine
            && what.github != Some(Host::Linux)
            && !self.hosts(what)?
        {
            return Err(why.clone());
        }
        Ok((machine, self.away().job(what, since, look)?))
    }

    fn away(&self) -> Away<'_> {
        Away {
            leaves: &self.leaves,
            github: self.github,
            search: self.search,
            runner: &*self.runner,
        }
    }

    /// Whether a test that `what` picks starts a sandbox, so that no run that a session holds can pass it.
    pub fn hosts(&self, what: &What) -> Result<bool, Stays> {
        self.away().hosts(what)
    }

    /// Has GitHub's machines run `job` for run `id`, by the branch `name`, which ends with it.
    fn hosted(
        &self,
        (id, what): (u64, &What),
        name: String,
        job: &Job,
        log: &mut impl Write,
    ) -> Result<i32, Stays> {
        let address = format!("{}/{}", self.github, job.repo);
        let branch = Branch::of(
            what,
            Arc::clone(&self.runner),
            address.clone(),
            name.clone(),
            &job.commit,
        )?;
        let push = || {
            let git = Git {
                clone: &what.clone,
                runner: &*self.runner,
            };
            // The lease says that no such branch is there yet.
            let lease = format!("--force-with-lease={name}:");
            let to = format!("{}:{name}", job.commit);
            git.read(&["push", &lease, &address, &to]).map(drop)
        };
        let ended = self.tests.ended((id, job), log, &push);
        branch.ends();
        ended
    }

    /// Runs run `id`, which is `what`, added at `since`, over there. It gives the exit code and, where that is a failure, the
    /// patch of what the compiler offers to rewrite by itself. `waits` stands while it waits for a place.
    pub(crate) fn run(
        &self,
        (id, what): (u64, &What),
        since: At,
        waits: &Path,
        log: &mut impl Write,
    ) -> Result<(i32, Option<String>), Stays> {
        let (machine, job) = self.job(what, since, None)?;
        if let Some(branch) = self.leaves.branch(&job) {
            let code = self.hosted((id, what), branch.of(&job.commit), &job, log)?;
            return Ok((code, None));
        }
        let machine = machine?;
        let runner = &*self.runner;
        let git = Git {
            clone: &what.clone,
            runner,
        };
        let objects = Objects::of(&git)?;
        // The commit, or the tree of its merge, whose files went over.
        let ran = RefCell::new(job.commit.clone());
        // Its difference where one from the commit that the machine has may go, else all files.
        let files = |held: Option<&Sha>| {
            if let Some((held, main)) = held.zip(job.shown.as_ref())
                && objects.compares(held, &job.commit, main)?
            {
                let (goes, joins) = objects.joined(held, &job.commit)?;
                if let Some(difference) = objects.difference(held, &goes)? {
                    ran.replace(goes);
                    return Ok(Parcel::Difference(difference, joins));
                }
            }
            ran.replace(job.commit.clone());
            objects.archive(&job.commit).map(Parcel::Tar)
        };
        thread::scope(|both| {
            // Looked up while the job runs: it takes seconds, and the line stands at the end.
            let unbuilt = both.spawn(|| job.unbuilt(&what.clone, runner));
            let left_out =
                both.spawn(|| job.left_out(&what.command, &what.clone, runner));
            let mut offers = Offers::of(what);
            let code = machine.run(&job, &files, waits, (&mut offers, log))?;
            let patch = match code {
                0 => None,
                _ => objects
                    .differs(&job.commit, &ran.borrow())
                    .and_then(|differs| offers.patch(&git, (&job.commit, &differs), what))
                    .unwrap_or_else(|why| {
                        tracing::warn!(%why, "co run: what the compiler offers to rewrite is lost");
                        None
                    }),
            };
            let told = match left_out.join() {
                Ok(Ok(tests)) if tests.is_empty() => None,
                Ok(Ok(tests)) => {
                    let tests: Vec<String> = tests.into_iter().collect();
                    Some(format!(
                        "away: tests for macOS alone, which this run left out: {}; `--mac macos` runs them",
                        tests.join(", ")
                    ))
                }
                Ok(Err(why)) => Some(format!(
                    "away: which tests for macOS alone this run left out is not known: {why}"
                )),
                Err(_) => Some(
                    "away: which tests for macOS alone this run left out is not known"
                        .to_owned(),
                ),
            };
            if let Some(told) = told
                && let Err(error) = writeln!(log, "{told}")
            {
                tracing::warn!(%error, "co run: a line of the log is not written");
            }
            let told = match unbuilt.join() {
                Ok(Ok(files)) if files.is_empty() => return Ok((code, patch)),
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
            Ok((code, patch))
        })
    }
}

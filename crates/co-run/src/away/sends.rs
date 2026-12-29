//! A run that goes to another machine at its turn.

use std::{
    cell::{
        LazyCell,
        RefCell,
    },
    collections::BTreeSet,
    fmt,
    io::Write,
    path::Path,
    sync::Arc,
    thread,
};

use co_core::{
    At,
    CommandRunner,
    Repo,
};

use super::{
    Away,
    Ended,
    Goes,
    HeldMain,
    Holds,
    Job,
    Leaves,
    Look,
    Machine,
    Offers,
    Parcel,
    Part,
    Search,
    Stays,
    Tests,
    git::{
        Git,
        Objects,
    },
    hosted::Branch,
    machine::Opened,
};
use crate::{
    entry::What,
    report::Tested,
    runners::Runners,
};

/// All it takes to send a run: what may leave is asked again at the turn, since a branch can be hidden, or what was public
/// taken back, while the run waits.
pub struct Sends<'a> {
    /// The settings.
    pub leaves: Leaves,
    /// By which the tests of a run are counted.
    pub runners: Runners,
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
        let asked = (repo, self.leaves.here.is_some());
        machine.then(|| Look::begin(self.github, Arc::clone(&self.runner), clone, asked))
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
            && what.github.is_none()
        {
            return Err(why.clone());
        }
        Ok((machine, self.away().job(what, since, look)?))
    }

    fn away(&self) -> Away<'_> {
        Away {
            leaves: &self.leaves,
            runners: &self.runners,
            github: self.github,
            search: self.search,
            runner: &*self.runner,
        }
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
            let git = Git::of(&what.clone, &*self.runner);
            // The lease says that no such branch is there yet.
            let lease = format!("--force-with-lease={name}:");
            let to = format!("{}:{name}", job.commit);
            git.read(&["push", &lease, &address, &to]).map(drop)
        };
        let ended = self.tests.ended((id, job), log, &push);
        branch.ends();
        ended
    }

    /// Has the other machine do `runs`, which were added at `since` on the files of one commit, by one job. Each gets what it
    /// came to, or why it stays. `waits` stands while the job waits for a place.
    pub(crate) fn run(
        &self,
        runs: &mut [Sent<'_>],
        since: At,
        waits: &Path,
    ) -> Result<Vec<Result<Came, Stays>>, Stays> {
        // Nothing goes over by it before all is asked below. A run for GitHub's machines needs none.
        let machine = self.machine.as_ref().ok();
        let machine =
            machine.filter(|_| runs.iter().any(|run| run.what.github.is_none()));
        let opened = machine.map(Machine::call);
        // One ask to GitHub is for all of them.
        let look = runs.first().and_then(|run| {
            let several = runs.len() > 1;
            let repo = run.what.repo.as_ref().filter(|_| several)?;
            self.look(&run.what.clone, repo)
        });
        let mut ends = Vec::new();
        let (mut jobs, mut together) = (Vec::<Job>::new(), Vec::new());
        for run in runs.iter_mut() {
            let job = match self.job(run.what, since, look.clone()) {
                Ok((_, job)) => job,
                Err(why @ Stays::Shut(_)) => return Err(why),
                Err(why) => {
                    ends.push(Some(Err(why)));
                    continue;
                }
            };
            if let Some(branch) = self.leaves.branch(&job) {
                let name = branch.of(&job.commit);
                let code = self.hosted((run.id, run.what), name, &job, &mut run.log);
                ends.push(Some(code.map(|code| Came {
                    code,
                    tested: None,
                    patch: None,
                })));
                continue;
            }
            if jobs.first().is_some_and(|first| !job.goes_with(first)) {
                ends.push(Some(Err(Stays::here(
                    "its files are others than those of the job that it goes with",
                ))));
                continue;
            }
            ends.push(None);
            jobs.push(job);
            together.push(run);
        }
        let mut came = match jobs.is_empty() {
            true => Vec::new(),
            false => self.together(opened, &jobs, &mut together, waits)?,
        }
        .into_iter();
        let ends = ends.into_iter();
        Ok(ends
            .map(|end| {
                end.or_else(|| came.next())
                    .unwrap_or_else(|| Err(Stays::lost()))
            })
            .collect())
    }

    /// Has `machine` hold the `main` of `job`'s private repository for its next image, by a call of its own, and gives the line
    /// that tells of it; none where that machine has it. What the search finds in that `main` keeps the run here: its files
    /// hold the same. A machine that says nothing of a `main` would take a private repository for one that strangers read.
    fn keeps_main(
        &self,
        machine: &Machine,
        git: &Git<'_>,
        job: &Job,
        kept: Option<&HeldMain>,
    ) -> Result<Option<String>, Stays> {
        let Some(main) = &job.private else {
            return Ok(None);
        };
        let Some(kept) = kept else {
            return Err(Stays::here(
                "the other machine knows no private repository yet: its `setup.sh` is of an earlier version",
            ));
        };
        if kept.commit() == Some(main) {
            return Ok(None);
        }
        let files = self.away().main_of(git, main)?;
        let call = machine.call();
        let went = call.and_then(|call| call.keeps((&job.repo, main), kept, &files));
        Ok(Some(match went {
            Ok(()) => format!("away: main at {main} went over for the next image"),
            Err(why) => format!("away: main did not go over for the image: {why}"),
        }))
    }

    /// The one call for `jobs`, `opened` where there was a machine, each that of the run of `runs` at its place.
    fn together(
        &self,
        opened: Option<Result<Opened<'_>, Stays>>,
        jobs: &[Job],
        runs: &mut [&mut Sent<'_>],
        waits: &Path,
    ) -> Result<Vec<Result<Came, Stays>>, Stays> {
        let machine = self.machine.as_ref().map_err(Stays::clone)?;
        let (Some(job), Some(clone)) = (
            Job::of_all(jobs),
            runs.first().map(|run| run.what.clone.as_path()),
        ) else {
            return Ok(Vec::new());
        };
        let opened = opened.unwrap_or_else(|| machine.call())?;
        let runner = &*self.runner;
        let git = Git::of(clone, runner);
        let objects = Objects::of(&git)?;
        // The commit, or the tree of its merge, whose files went over.
        let ran = RefCell::new(job.commit.clone());
        // What became of the `main` that the machine keeps for the next image.
        let kept = RefCell::new(None);
        // Its difference where one from the commit that the machine has may go, else all files.
        let files = |holds: &Holds| {
            kept.replace(self.keeps_main(machine, &git, &job, holds.main.as_ref())?);
            if let Some((held, main)) = holds.base.as_ref().zip(job.shown.as_ref())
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
        let whats: Vec<&What> = runs.iter().map(|run| run.what).collect();
        thread::scope(|beside| {
            // Looked up while the job runs: it takes seconds, and the lines stand at the end.
            let unbuilt =
                beside.spawn(|| Unbuilt(job.unbuilt(clone, runner)).to_string());
            let left_out = beside.spawn(|| {
                let tests = whats.iter().map(|what| {
                    LeftOut(job.left_out(&what.command, clone, runner)).to_string()
                });
                tests.collect::<Vec<_>>()
            });
            let mut offers: Vec<Offers> =
                runs.iter().map(|run| Offers::of(run.what)).collect();
            let mut parts: Vec<Part<'_>> = runs
                .iter_mut()
                .zip(jobs)
                .zip(&mut offers)
                .map(|((run, job), offers)| Part {
                    command: &job.command,
                    log: &mut *run.log,
                    offers,
                })
                .collect();
            let ends = opened.run(&job, files, waits, &mut parts);
            let kept = kept.take().unwrap_or_default();
            let ends = ends.map_err(|why| match why {
                Stays::Here(why) if !kept.is_empty() => {
                    Stays::Here(format!("{why}; {kept}"))
                }
                Stays::Shut(why) if !kept.is_empty() => {
                    Stays::Shut(format!("{why}; {kept}"))
                }
                why => why,
            })?;
            let unbuilt = unbuilt.join().unwrap_or_else(|_| {
                "away: whether code for macOS alone changed is not known".to_owned()
            });
            let left_out = left_out.join().unwrap_or_else(|_| {
                let line =
                    "away: which tests for macOS alone this run left out is not known";
                vec![line.to_owned(); runs.len()]
            });
            // The runs went over the same files, so one that failed asks for all.
            let differs = LazyCell::new(|| objects.differs(&job.commit, &ran.borrow()));
            let told = ends.into_iter().zip(runs).zip(offers).zip(left_out);
            Ok(told
                .map(|(((end, run), offers), left_out)| {
                    let Ended { code, tested } = end?;
                    let failed = code != 0;
                    let patch = failed.then(|| {
                        offers.patch_if_kept(&git, (&job.commit, &differs), run.what)
                    });
                    run.tell([&left_out, &unbuilt, &kept]);
                    Ok(Came {
                        code,
                        tested,
                        patch: patch.flatten(),
                    })
                })
                .collect())
        })
    }
}

/// A run that goes to another machine.
pub(crate) struct Sent<'a> {
    /// Its number.
    pub(crate) id: u64,
    /// What was asked.
    pub(crate) what: &'a What,
    /// Its output.
    pub(crate) log: &'a mut dyn Write,
}

impl Sent<'_> {
    /// Writes each of `lines` that says something at the end of its output.
    fn tell(&mut self, lines: [&str; 3]) {
        for line in lines.into_iter().filter(|line| !line.is_empty()) {
            if let Err(error) = writeln!(self.log, "{line}") {
                tracing::warn!(%error, "co run: a line of the log is not written");
            }
        }
    }
}

/// What a run on another machine came to.
pub(crate) struct Came {
    /// Its exit code.
    pub(crate) code: i32,
    /// What is known of its tests; none where the machine does not tell it.
    pub(crate) tested: Option<Tested>,
    /// Where that is a failure, the patch of what the compiler offers to rewrite by itself.
    pub(crate) patch: Option<String>,
}

/// The tests for macOS alone that a run left out, as its log tells of them; nothing where it left none out.
struct LeftOut(Result<BTreeSet<String>, Stays>);

impl fmt::Display for LeftOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Ok(tests) if tests.is_empty() => Ok(()),
            Ok(tests) => {
                let tests: Vec<&str> = tests.iter().map(String::as_str).collect();
                write!(
                    f,
                    "away: tests for macOS alone, which this run left out: {}; `--mac macos` runs them",
                    tests.join(", ")
                )
            }
            Err(why) => write!(
                f,
                "away: which tests for macOS alone this run left out is not known: {why}"
            ),
        }
    }
}

/// The files with code for macOS alone that a job did not build, as its log tells of them; nothing where there are none.
struct Unbuilt(Result<BTreeSet<String>, Stays>);

impl fmt::Display for Unbuilt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Ok(files) if files.is_empty() => Ok(()),
            Ok(files) => {
                let files: Vec<&str> = files.iter().map(String::as_str).collect();
                write!(
                    f,
                    "away: this change touches files with code for macOS alone, which nothing built there: {}",
                    files.join(", ")
                )
            }
            Err(why) => write!(
                f,
                "away: whether code for macOS alone changed is not known: {why}"
            ),
        }
    }
}

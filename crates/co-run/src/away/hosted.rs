//! A run that GitHub's machines test. Its files go to a branch of the run's own, which ends with the run. On macOS those are
//! the tests that start a sandbox: macOS starts none inside another, so they fail in a locked session. On Linux it is a run
//! of every test, which several machines share.

use std::{
    collections::BTreeSet,
    fmt,
    io::{
        self,
        Write,
    },
    process,
    sync::Arc,
    thread::{
        self,
        JoinHandle,
    },
};

use co_core::{
    CommandRunner,
    Sha,
};
use serde::{
    Deserialize,
    Serialize,
};
use signal_hook::{
    consts::SIGTERM,
    iterator::{
        Handle,
        Signals,
    },
};

use super::{
    Job,
    Leaves,
    Stays,
    git::Git,
    macos::MacCode,
};
use crate::{
    entry::What,
    lanes::NamedTests,
    runs::{
        Runs,
        RunsError,
    },
};

/// The file of a pushed commit that lists the tests to run, a line each: `suite <name>` or `name <part of a name>`.
const LIST: &str = "macos-tests.txt";
/// How many digits of its commit name the branch of a run.
const DIGITS: usize = 12;
/// The folder that says what GitHub's machines do.
const WORKFLOWS: &str = ".github/";

/// `[leaves.hosted."<owner>/<repository>"]` of `lanes.toml`: the tests of a repository that start a sandbox.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hosted {
    /// The words by which a file shows that its tests start a sandbox, where it lies in no module [`co_core::SANDBOX_TESTS`]. Only its
    /// tests for macOS alone count.
    starts: BTreeSet<String>,
    /// Where its runs go.
    pub(crate) branch: RunBranch,
    /// The jobs whose log lists each test, in the order in which one stands in for another.
    pub jobs: Vec<String>,
}

/// `[leaves.whole."<owner>/<repository>"]` of `lanes.toml`: how GitHub's Linux machines run every test of a repository.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Whole {
    /// Where its runs go.
    pub(crate) branch: RunBranch,
    /// The job whose log lists each test: one of that name, or `<name>, 1 of 3` and so on, which share them.
    pub tests: String,
}

/// How the branch of a run begins: the start of its commit ends it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub(crate) struct RunBranch(String);

impl RunBranch {
    /// The branch of a run that pushes `commit`. Everybody reads the name, so no number of ours stands in it.
    pub(crate) fn of(&self, commit: &Sha) -> String {
        format!("{}{}", self.begins(), &commit.as_str()[..DIGITS])
    }

    /// How the name of each such branch begins.
    fn begins(&self) -> String {
        format!("refs/heads/{}run-", self.0)
    }
}

/// Which of GitHub's machines run a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Host {
    /// Those of macOS, for a test that starts a sandbox.
    Mac,
    /// Those of Linux, for every test there is.
    Linux,
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Host::Mac => "GitHub's Mac",
            Host::Linux => "GitHub's Linux machines",
        })
    }
}

/// What GitHub says of a commit that was pushed for a run.
pub trait Tests {
    /// Has `push` push once word of the end of `run`, a number and its job, would be heard. Then it waits for that word on
    /// the tests that the job's command picks, writes it to `log` and gives the exit code.
    fn ended(
        &self,
        run: (u64, &Job),
        log: &mut dyn Write,
        push: &dyn Fn() -> Result<(), Stays>,
    ) -> Result<i32, Stays>;
}

impl Hosted {
    /// The tests that `command` picks, where one of them starts a sandbox: `tree` holds the run's files.
    pub(crate) fn picked(
        &self,
        git: &Git<'_>,
        tree: &Sha,
        command: &[String],
    ) -> Result<Option<NamedTests>, Stays> {
        let Some(tests) = NamedTests::of(command).filter(|tests| !tests.names.is_empty())
        else {
            return Ok(None);
        };
        let code = MacCode::of(git, tree)?;
        let all = git.files(tree)?;
        let own: Vec<(&String, &String)> = code
            .files()
            .filter_map(|file| all.get_key_value(file))
            .collect();
        let texts = git.held(own.iter().map(|(_, id)| id.as_str()))?;
        let picks = own.iter().zip(texts).any(|((file, _), text)| {
            let text = String::from_utf8_lossy(&text);
            (MacCode::is_of_sandbox(file) || self.holds(&text))
                && code.runs_in(file, &text, &tests)
        });
        Ok(picks.then_some(tests))
    }

    /// Whether tests of a file that holds `text` start a sandbox.
    fn holds(&self, text: &str) -> bool {
        self.starts.iter().any(|word| text.contains(word))
    }

    /// Refuses the run's files `on` where what they have GitHub's machines do is not what `main` has: a change of that has
    /// reviews of its own, and an older copy may lack a mend.
    pub(crate) fn acts_as_main(git: &Git<'_>, main: &Sha, on: &Sha) -> Result<(), Stays> {
        let changed = git.changed(main, on)?;
        if let Some(change) = changed
            .iter()
            .find(|change| change.path.starts_with(WORKFLOWS))
        {
            return Err(Stays::Amiss(format!(
                "its {} is not that of main, and GitHub's machines would act on it at once: merge main, and leave a \
                 change of it out",
                change.path
            )));
        }
        Ok(())
    }

    /// The commit of the run's files `on`, with the list of `tests` beside them.
    pub(crate) fn commit(
        git: &Git<'_>,
        on: &Sha,
        tests: &NamedTests,
    ) -> Result<Sha, Stays> {
        let suites = tests.suites.iter().map(|suite| format!("suite {suite}\n"));
        let names = tests.names.iter().map(|name| format!("name {name}\n"));
        let list: String = suites.chain(names).collect();
        let tree = git.with(&git.tree_of(on)?, &[(LIST.to_owned(), list)].into())?;
        git.commit(on, &tree)
    }

    /// Why a run of `why` waits for GitHub alone.
    pub(crate) fn held(why: &Stays) -> Stays {
        match why {
            Stays::Here(why) => Stays::Amiss(format!(
                "a test of it starts a sandbox, which GitHub's Mac runs from a public branch, and {why}. Where it may not \
                 be public yet, ask a team lead, who runs it with `--mac unpublished`"
            )),
            other => other.clone(),
        }
    }
}

/// A branch that one run pushed, and that is taken away again as the run ends, also where somebody ends it.
pub(crate) struct Branch {
    /// What deletes it.
    delete: Arc<dyn Fn() + Send + Sync>,
    signals: Handle,
    ends: JoinHandle<()>,
}

impl Branch {
    /// Hears from now on who ends the run, and then deletes the branch `name` of `address`, where it holds `commit`.
    pub(crate) fn of(
        what: &What,
        runner: Arc<dyn CommandRunner + Send + Sync>,
        address: String,
        name: String,
        commit: &Sha,
    ) -> Result<Branch, Stays> {
        let clone = what.clone.clone();
        let lease = format!("--force-with-lease={name}:{commit}");
        let delete = Arc::new(move || {
            let git = Git {
                clone: &clone,
                runner: &*runner,
            };
            // One that was never pushed, or holds something else, stays as it is.
            let gone = git.read(&["push", &lease, &address, &format!(":{name}")]);
            if let Err(why) = gone {
                tracing::warn!(%name, %why, "co run: the branch of a run is not deleted");
            }
        });
        let mut heard = Signals::new([SIGTERM])
            .map_err(|error| Stays::Shut(format!("no signal is heard: {error}")))?;
        let signals = heard.handle();
        let ends = Arc::clone(&delete);
        let ends = thread::spawn(move || {
            if heard.forever().next().is_some() {
                ends();
                process::exit(128 + SIGTERM);
            }
        });
        Ok(Branch {
            delete,
            signals,
            ends,
        })
    }

    /// Deletes it, as the run is over.
    pub(crate) fn ends(self) {
        self.signals.close();
        // One that hears of an end meanwhile deletes it itself and ends the process.
        let _ = self.ends.join();
        (self.delete)();
    }
}

/// The branches that runs pushed for GitHub's machines, as somebody beside those runs sees them.
pub struct Branches<'a> {
    /// The settings.
    pub leaves: &'a Leaves,
    /// Where the repositories are: [`GITHUB`](super::GITHUB).
    pub github: &'a str,
    /// What runs git.
    pub runner: &'a dyn CommandRunner,
}

impl Git<'_> {
    /// Deletes those of the repository at `address` that are named as `branch` names them and whose run in `runs` is over.
    fn clear(&self, address: &str, branch: &RunBranch, runs: &Runs) -> Result<(), Stays> {
        let told =
            self.read(&["ls-remote", address, &format!("{}*", branch.begins())])?;
        let mut stays = Ok(());
        for line in told.lines() {
            let Some((commit, name)) = line.split_once('\t') else {
                continue;
            };
            // Somebody's own branch may begin alike.
            let Some(commit) =
                Some(Git::id(commit)?).filter(|commit| branch.of(commit) == name)
            else {
                continue;
            };
            let shut = |error: RunsError| Stays::Shut(error.to_string());
            if let Some(id) = runs.pushed(&commit).map_err(shut)? {
                match runs.one(id) {
                    Ok(seen) if seen.state.open() => continue,
                    Ok(_) | Err(RunsError::Unknown(_)) => {}
                    Err(error) => return Err(shut(error)),
                }
            }
            let lease = format!("--force-with-lease={name}:{commit}");
            let gone = self.read(&["push", &lease, address, &format!(":{name}")]);
            stays = stays.and(gone.map(drop));
        }
        stays
    }
}

impl Branches<'_> {
    /// Deletes each one whose run is over, or that no run of `runs` has: a run whose process died leaves its own. One that
    /// can't be deleted keeps no other one, and a repository that gives no answer keeps those of no other; the first such error
    /// is given at the end.
    pub fn clear(&self, runs: &Runs) -> Result<(), Stays> {
        let unmade =
            |error: io::Error| Stays::Shut(format!("no folder for a push: {error}"));
        let folder = tempfile::tempdir().map_err(unmade)?;
        // A push needs a repository to start in, and the hooks of a clone may refuse it.
        let git = Git {
            clone: folder.path(),
            runner: self.runner,
        };
        git.read(&["init", "--quiet", "--bare", "--template=", "."])?;
        let mut stays = Ok(());
        for (repo, branch) in self.leaves.branches() {
            let address = format!("{}/{repo}", self.github);
            stays = stays.and(git.clear(&address, branch, runs));
        }
        stays
    }
}

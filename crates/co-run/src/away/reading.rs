//! A commit that another machine reads for the lints. Its files go there as those of a run do, and what was read of them comes
//! back as one file, whose bytes nobody here has looked at yet.

use std::{
    path::{
        Path,
        PathBuf,
    },
    sync::Mutex,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Command,
    Done,
    Env,
    Repo,
    Sha,
    Whole as _,
    Wording,
};
use tempfile::TempDir;

use super::{
    Away,
    Ended,
    Job,
    Machine,
    Offers,
    Part,
    Readers,
    Stays,
    files::Files,
    git::Git,
    seen::GitHub,
};

/// The first word of each of its orders.
const ORDER: &str = "co-lints";
/// The code by which it says that a commit was not read.
const NOT_READ: i32 = 3;
/// The code by which ssh says that the call was lost.
const NO_CALL: i32 = 255;
/// The most bytes that it says to an order which asks for none.
const NOTHING: u64 = 1000;
/// How long an answer may take to come.
const COMES: Duration = Duration::from_secs(3 * 60);
/// What it says to an order for a `co` that it lacks.
const NO_PROGRAM: Wording = Wording::new(
    "the server has no co of",
    "a refused order has a reason in words, and no code of its own",
);
/// How many of the last lines of an order tell why it failed, and how many signs of them.
const TOLD: (usize, usize) = (3, 400);

/// What stands in each line by which it tells of a step of a reading.
const STEP: Wording = Wording::new(
    "a fenced step ended",
    "a reading tells of its steps in its log alone, which people read",
);
/// How many of them are told on.
const STEPS: usize = 20;

/// A commit in a repository on this machine.
#[derive(Clone, Copy, Debug)]
pub struct Held<'a> {
    /// The repository at GitHub.
    pub repo: &'a Repo,
    /// The folder of git's that holds it.
    pub git_dir: &'a Path,
    /// It.
    pub commit: &'a Sha,
    /// The commit of the main branch that it changes, where GitHub may not know it yet; none for one that came from there.
    pub base: Option<&'a Sha>,
}

/// What is asked of a commit.
#[derive(Clone, Copy, Debug)]
pub struct Wanted<'a> {
    /// The commit.
    pub of: Held<'a>,
    /// The commit that the `co` which reads it is built from.
    pub co: &'a Sha,
    /// Whose folder there it is read in: it finds what the commit before it had compiled.
    pub line: &'a str,
    /// How it is read, in the words of `co callers make`.
    pub words: &'a [String],
}

/// The two ways to call the machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calls {
    /// By which an order goes there with files.
    pub machine: Machine,
    /// The program of the call for an answer, and its words.
    pub gives: Vec<String>,
}

/// The machine that reads commits.
pub struct Reads<'a> {
    /// What may leave for it.
    pub away: Away<'a>,
    /// How it is called.
    pub calls: Calls,
    /// Held while it builds a `co`, under which no commit may be read there.
    pub building: &'a Mutex<()>,
}

impl Calls {
    /// Those of the machine that `folder` describes, as [`Machine::of`] reads it.
    pub fn of(folder: &Path) -> Result<Calls, Stays> {
        Ok(Calls {
            machine: Machine::of(folder, None)?,
            gives: Machine::ssh(folder, "build-run".to_owned())?,
        })
    }
}

impl Reads<'_> {
    /// What the machine keeps of `wanted`, in no more than `most` bytes; none where it did not read that yet.
    pub fn given(
        &self,
        wanted: &Wanted<'_>,
        most: u64,
    ) -> Result<Option<Vec<u8>>, Stays> {
        let done = self.asked("give", wanted, most)?;
        match done.code {
            Some(0) => Ok(Some(done.stdout)),
            Some(NOT_READ) => Ok(None),
            code => Err(Reads::silent(code)),
        }
    }

    /// Has it let go what it keeps of `wanted`, so that the commit is read anew.
    pub fn forgets(&self, wanted: &Wanted<'_>) -> Result<(), Stays> {
        match self.asked("forget", wanted, NOTHING)?.code {
            Some(0) => Ok(()),
            code => Err(Reads::silent(code)),
        }
    }

    /// What it says to the order `word` about what it keeps of `wanted`, which takes no files.
    fn asked(&self, word: &str, wanted: &Wanted<'_>, most: u64) -> Result<Done, Stays> {
        let Held { repo, commit, .. } = wanted.of;
        let mut words = vec![
            repo.as_str(),
            wanted.line,
            ORDER,
            word,
            wanted.co.as_str(),
            commit.as_str(),
        ];
        // An answer is known by the words that it was made by, too.
        words.extend(wanted.words.iter().map(String::as_str));
        let order = Job::said(&words).map_err(|error| Stays::here(error.to_string()))?;
        let env = [("PATH", "/usr/bin:/bin"), ("HOME", "/var/empty")];
        let env = Env(env.map(|(name, value)| (name.into(), value.into())).into());
        let call = Command::new(self.calls.gives.iter().cloned(), COMES)
            .env(env)
            .input(order)
            .at_most("an answer", most);
        let done = self.away.runner.run(&call);
        done.map_err(|error| {
            Stays::Shut(format!("the other machine gives no answer: {error}"))
        })
    }

    /// Why an order that ended with `code` has no answer.
    fn silent(code: Option<i32>) -> Stays {
        match code {
            Some(NO_CALL) | None => {
                Stays::Shut("the other machine is closed or silent".to_owned())
            }
            Some(code) => Stays::Here(format!(
                "the other machine gives no answer, and ends with {code}"
            )),
        }
    }

    /// Has it read the commit of `wanted`, and answers once it did. The `co` that it lacks is built first, from `program`.
    pub fn read(
        &self,
        wanted: &Wanted<'_>,
        program: impl FnOnce() -> Result<(Repo, PathBuf), Stays>,
    ) -> Result<(), Stays> {
        let Wanted {
            of,
            co,
            line,
            words,
        } = wanted;
        let tree = self.away.clears(of)?;
        let own = ["make", co.as_str(), of.commit.as_str()].map(str::to_owned);
        let make: Vec<String> = own.into_iter().chain(words.iter().cloned()).collect();
        let makes = || {
            let began = Instant::now();
            let log = self.does((of, &tree), line, &make)?;
            let (repo, commit, took) = (of.repo, of.commit, began.elapsed());
            for step in log.lines().filter(|line| STEP.is_in(line)).take(STEPS) {
                let step: String = step.chars().take(TOLD.1).collect();
                tracing::info!(%repo, %commit, step, "a step of the other machine");
            }
            tracing::info!(%repo, %commit, line, ?took, "the other machine read a commit");
            Ok(())
        };
        let lacks = |made: &Result<(), Stays>| matches!(made, Err(Stays::Here(why)) if NO_PROGRAM.is_in(why));
        let made = makes();
        if !lacks(&made) {
            return made;
        }
        let building = self.building.lock().whole();
        // Whoever held it may have built it.
        let made = makes();
        if !lacks(&made) {
            return made;
        }
        let (repo, git_dir) = program()?;
        let source = Held {
            repo: &repo,
            git_dir: &git_dir,
            commit: co,
            base: None,
        };
        tracing::info!(%co, "the other machine builds the `co` that reads commits there");
        let files = self.away.clears(&source)?;
        let build = ["program", co.as_str()].map(str::to_owned);
        self.does((&source, &files), "program", &build)?;
        drop(building);
        makes()
    }

    /// Has it follow the order `words` on the files `tree` of `held`, in the folder of `line`, and gives what it said.
    fn does(
        &self,
        (held, tree): (&Held<'_>, &Sha),
        line: &str,
        words: &[String],
    ) -> Result<String, Stays> {
        let order = [ORDER.to_owned()].into_iter();
        let job = Job {
            repo: held.repo.clone(),
            commit: held.commit.clone(),
            tree: tree.clone(),
            branch: line.to_owned(),
            command: order.chain(words.iter().cloned()).collect(),
            hosted: None,
            runners: self.away.runners.clone(),
        };
        let joined = self.away.joined();
        let files = Files {
            clone: held.git_dir,
            tree,
            joined: &joined,
            runner: self.away.runner,
        };
        let folder = TempDir::new()
            .map_err(|error| Stays::Here(format!("no folder for an order: {error}")))?;
        let mut log = Vec::new();
        let ends = self.calls.machine.run(
            &job,
            &files,
            &folder.path().join("waits"),
            &mut [Part {
                command: &job.command,
                log: &mut log,
                offers: &mut Offers::default(),
            }],
        )?;
        let end = ends.into_iter().next();
        let Ended { code, .. } = end.unwrap_or_else(|| Err(Stays::lost()))?;
        let log = String::from_utf8_lossy(&log);
        if code == 0 {
            return Ok(log.into_owned());
        }
        let (lines, signs) = TOLD;
        let mut last: Vec<&str> = log
            .lines()
            .rev()
            .filter(|line| !line.trim().is_empty())
            .take(lines)
            .collect();
        last.reverse();
        let last: String = last.join(" / ").chars().take(signs).collect();
        Err(Stays::Here(format!(
            "the other machine did not read it: {last}"
        )))
    }
}

impl Away<'_> {
    /// The tree of `held` where its files may go to the company's own machine: GitHub shows them to strangers, or the search
    /// before a push passes what it changes. All of a private repository's is searched, once for each commit.
    fn clears(&self, held: &Held<'_>) -> Result<Sha, Stays> {
        let Held {
            repo,
            git_dir,
            commit,
            base,
        } = *held;
        if self.leaves.stays(repo) {
            return Err(Stays::Here(format!(
                "the settings keep {repo} on this machine"
            )));
        }
        let git = Git::of(git_dir, self.runner);
        let tree = git.tree_of(commit)?;
        let github = GitHub {
            address: self.github,
            runner: self.runner,
        };
        let is_private = github.hides(repo)?;
        if is_private {
            // What strangers never read may hold a key in any file.
            let from = base.unwrap_or(commit);
            let (nothing, whole) = git.by_itself(from)?;
            self.searched_once(&git, (&nothing, &whole), from)?;
        }
        if let Some(base) = base {
            let readers = match is_private {
                true => Readers::Within,
                false => Readers::Machine,
            };
            self.passes(&git, base, &tree, readers)?;
        }
        Ok(tree)
    }
}

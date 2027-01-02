//! A commit that another machine reads for the lints. Its files go there as those of a run do, and what was read of them comes
//! back as one file, whose bytes nobody here has looked at yet.

use std::{
    collections::BTreeMap,
    path::Path,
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
    Wording,
};
use tempfile::TempDir;

use super::{
    Asks,
    Away,
    CodeName,
    Ended,
    Install,
    Job,
    Machine,
    NOT_THERE,
    Offers,
    Order,
    Part,
    Reach,
    Readers,
    Reading,
    Stays,
    code,
    files::Files,
    git::Git,
    machine::Unrun,
    seen::GitHub,
};

/// The code by which ssh says that the call was lost.
const NO_CALL: i32 = 255;
/// The most bytes that it says to an order which asks for none.
const NOTHING: u64 = 1000;
/// How long an answer may take to come.
const COMES: Duration = Duration::from_secs(3 * 60);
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

/// The calls to the machine, each a program of this one and its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calls {
    /// To the program of this version there.
    pub program: Vec<String>,
    /// That brings the program there: [`Install::call`].
    pub installs: Vec<String>,
}

/// The machine that reads commits.
pub struct Reads<'a> {
    /// What may leave for it.
    pub away: Away<'a>,
    /// The call to its program.
    pub program: Vec<String>,
}

impl Wanted<'_> {
    /// By which its answer is known.
    fn reading(&self) -> Reading {
        Reading {
            commit: self.of.commit.clone(),
            words: self.words.to_vec(),
        }
    }
}

impl Calls {
    /// Those of the machine that `folder` describes, as [`Machine::of`] reads it, to the program built from `co`.
    pub fn of(folder: &Path, co: &Sha) -> Result<Calls, Stays> {
        Ok(Calls {
            program: Machine::starts(folder, co)?,
            installs: Install::call(folder, co)?,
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
        let done = self.asked(Asks::Give(wanted.reading()), wanted, most)?;
        match done.code {
            Some(0) => Ok(Some(done.stdout)),
            Some(code) if code == i32::from(NOT_THERE) => Ok(None),
            code => Err(Reads::silent(code)),
        }
    }

    /// Has it let go what it keeps of `wanted`, so that the commit is read anew.
    pub fn forgets(&self, wanted: &Wanted<'_>) -> Result<(), Stays> {
        match self
            .asked(Asks::Forget(wanted.reading()), wanted, NOTHING)?
            .code
        {
            Some(0) => Ok(()),
            code => Err(Reads::silent(code)),
        }
    }

    /// Those of the files `names` that the reading of `wanted` laid beside its answer and the machine still has, by their names,
    /// in no more than `most` bytes together. Nobody has looked at them yet.
    pub fn code(
        &self,
        wanted: &Wanted<'_>,
        names: &[String],
        most: u64,
    ) -> Result<BTreeMap<String, Vec<u8>>, Stays> {
        let asked = names.iter().map(|name| name.parse::<CodeName>());
        let asked = asked.collect::<Result<Vec<_>, _>>();
        let asked = asked.map_err(|error| Stays::here(error.to_string()))?;
        // What does not pack takes a little more as it comes.
        let packed = most.saturating_add(most >> 10).saturating_add(NOTHING);
        let done = self.asked(Asks::Code(wanted.reading(), asked), wanted, packed)?;
        match done.code {
            Some(0) => code::unpacked(&done.stdout, most)
                .map_err(|error| Stays::here(error.to_string())),
            code => Err(Reads::silent(code)),
        }
    }

    /// What it says to `asks` about what it keeps of `wanted`, which takes no files.
    fn asked(&self, asks: Asks, wanted: &Wanted<'_>, most: u64) -> Result<Done, Stays> {
        let order = Order {
            repo: wanted.of.repo.clone(),
            branch: wanted.line.to_owned(),
            asks,
        };
        let call = Command::new(self.program.iter().cloned(), COMES)
            .env(Env::system())
            .input(order.said()?)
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

    /// Has it read the commit of `wanted`, and answers once it did. It gets the program that it lacks by `installs` first.
    pub fn read(
        &self,
        wanted: &Wanted<'_>,
        installs: impl FnOnce() -> Result<(), Stays>,
    ) -> Result<(), Stays> {
        let tree = self.away.clears(&wanted.of)?;
        let made = match self.does(wanted, &tree) {
            Err(Unrun::Lacks) => {
                installs()?;
                self.does(wanted, &tree)
            }
            made => made,
        };
        made.map_err(|why| match why {
            Unrun::Lacks => {
                Stays::Shut("the other machine still lacks this version".to_owned())
            }
            Unrun::Stays(why) => why,
        })
    }

    /// The same of the files `tree`, by a machine that has the program.
    fn does(&self, wanted: &Wanted<'_>, tree: &Sha) -> Result<(), Unrun> {
        let began = Instant::now();
        let Held {
            repo,
            git_dir,
            commit,
            ..
        } = wanted.of;
        let job = Job {
            repo: repo.clone(),
            commit: commit.clone(),
            tree: tree.clone(),
            branch: wanted.line.to_owned(),
            command: Vec::new(),
            hosted: None,
            runners: self.away.runners.clone(),
            row: None,
        };
        let joined = self.away.joined();
        let files = Files {
            clone: git_dir,
            tree,
            joined: &joined,
            runner: self.away.runner,
        };
        let folder = TempDir::new()
            .map_err(|error| Stays::Here(format!("no folder for an order: {error}")))?;
        let mut log = Vec::new();
        let machine = Machine::by(Reach::Program(self.program.clone()));
        let ends = machine.call()?.asks(
            (&job, Asks::Read(wanted.reading())),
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
        if code != 0 {
            let last = Stays::last_of(&log, TOLD);
            let why = format!("the other machine did not read it: {last}");
            return Err(Stays::Here(why).into());
        }
        for step in log.lines().filter(|line| STEP.is_in(line)).take(STEPS) {
            let step: String = step.chars().take(TOLD.1).collect();
            tracing::info!(%repo, %commit, step, "a step of the other machine");
        }
        let (line, took) = (wanted.line, began.elapsed());
        tracing::info!(%repo, %commit, line, ?took, "the other machine read a commit");
        Ok(())
    }
}

impl Away<'_> {
    /// The tree of `held` where its files may go to the company's own machine: GitHub shows them to strangers, or the search
    /// before a push passes what it changes. All of a private repository's is searched, once for each commit.
    pub(crate) fn clears(&self, held: &Held<'_>) -> Result<Sha, Stays> {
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

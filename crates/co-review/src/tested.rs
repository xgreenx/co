//! Whether the tests of a commit passed, by the runs of this computer: a merge asks it where no server tests the commit.

use std::{
    fmt,
    path::Path,
};

use co_callers::{
    Files as TextFiles,
    OwnTests,
};
use co_core::{
    At,
    MergeTable,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    ShortSha as _,
    System,
    company::REPOSITORY,
    daemon::Route,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    change::Checkout,
    holds::Untold,
};

/// The newest run of a test that came to an end of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndedRun {
    /// Its number.
    pub id: u64,
    /// Whether it passed.
    pub passed: bool,
}

/// The test runs of this computer.
pub trait TestRuns {
    /// The newest run of the command `words` in `folder`, over exactly the files of `tree`, among those that passed or
    /// failed. A command for every test is also run by another that runs them all, and by none that keeps to some.
    /// None on these files is older than `since`.
    fn last_run(
        &self,
        tree: &str,
        folder: &Path,
        words: &str,
        since: At,
    ) -> Result<Option<EndedRun>, Refusal>;

    /// The arguments of `co run add` that make such a run of the whole command `words`.
    fn whole_run(&self, words: &str) -> String;
}

/// Whether the tests that a commit owes passed on exactly its files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tested {
    /// The runs with these numbers did.
    Passed(Vec<u64>),
    /// Not all did, or nobody tells: why, and what runs them.
    Owed(String),
    /// It owes none, and why.
    NotAsked(String),
}

impl Tested {
    /// No row of approvals.toml asks for a run over what a change of `repo` holds.
    pub(crate) fn by_no_row(repo: &Repo) -> Tested {
        Tested::NotAsked(format!(
            "no row `[[gate.merge.tested]]` of build/approvals.toml asks for one of what it changes in {repo}"
        ))
    }
}

impl fmt::Display for Tested {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Tested::Passed(runs) => {
                let runs: Vec<String> = runs.iter().map(u64::to_string).collect();
                write!(f, "passed on its files: run {}", runs.join(", "))
            }
            Tested::Owed(why) => f.write_str(why),
            Tested::NotAsked(why) => write!(f, "no test was asked: {why}"),
        }
    }
}

/// The head of an open request of which GitHub runs no check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UncheckedHead {
    /// The request.
    pub pr: PullRequestRef,
    /// Its commit.
    pub sha: Sha,
    /// The commit that its base stands at.
    pub base: Sha,
    /// Whether it comes from a fork, where strangers push.
    pub fork: bool,
    /// The task that links it.
    pub task: Option<String>,
}

/// `pr.tested`: whether the tests of a head that GitHub runs no check of passed.
pub struct TestedRoute;

impl Route for TestedRoute {
    const NAME: &'static str = "pr.tested";
    type Ask = UncheckedHead;
    type Answer = Tested;
    const WRITES: bool = false;
}

/// Who tells whether the tests of a head passed, where GitHub runs no check of it.
pub trait TellsTested {
    /// How `head` stands; owed where nobody tells.
    fn tested(&self, head: &UncheckedHead) -> Tested;
}

impl TellsTested for Untold {
    fn tested(&self, _: &UncheckedHead) -> Tested {
        Tested::Owed("whether its tests passed is not known here.".to_owned())
    }
}

/// A change whose tests are asked about.
pub struct Untested<'a> {
    /// Its repository.
    pub repo: &'a Repo,
    /// The commit where it began.
    pub base: &'a str,
    /// Its last one.
    pub head: &'a Sha,
    /// Every path that it changes.
    pub paths: &'a [&'a str],
    /// A clone that holds both commits.
    pub clone: &'a Checkout,
    /// The task whose run it is.
    pub task: Option<&'a str>,
    /// Whether it comes from a fork, where strangers push.
    pub fork: bool,
}

impl Untested<'_> {
    /// The row of approvals.toml by which its repository names the command of its tests, in words.
    fn row(&self) -> String {
        format!(
            "`[[gate.merge.tested]]` with `repo = \"{}\"`, `globs = [\"**\"]` and that command as `run`",
            self.repo
        )
    }

    /// How its repository goes by another command than the one that `co` found, in words.
    fn by_another(&self) -> String {
        format!(
            "Where the project needs another command, build/approvals.toml of the company takes a row {}.",
            self.row()
        )
    }

    /// The test runs that it asks for: those of the rows of `table` that name the repository, else every test of the
    /// project. An error, in words, for a project whose tests nobody named and `co` does not know.
    fn asked(&self, table: &MergeTable) -> Result<Vec<OwnTests>, String> {
        if !table.asks_every_test(self.repo) {
            let named = table.unnamed_runs(self.repo, self.paths, "").into_iter();
            return Ok(named
                .map(|command| OwnTests {
                    folder: String::new(),
                    command,
                })
                .collect());
        }
        let files = TextFiles {
            clone: self.clone.path(),
            commit: self.head,
            runner: &System::default(),
        };
        let own = OwnTests::of(&files)
            .map_err(|why| format!("{why}. {}", self.by_another()))?;
        if own.is_empty() && !REPOSITORY.eq_ignore_ascii_case(self.repo.as_str()) {
            return Err(format!(
                "co knows no command that runs the tests of {}, so build/approvals.toml of the company needs a row {}.",
                self.repo,
                self.row()
            ));
        }
        Ok(own)
    }

    /// How it stands by `runs` with what `table` asks for.
    pub fn stands(
        &self,
        table: &MergeTable,
        runs: &(impl TestRuns + ?Sized),
    ) -> Result<Tested, Refusal> {
        let asked = match self.asked(table) {
            Ok(asked) => asked,
            Err(why) => return Ok(Tested::Owed(why)),
        };
        let is_every = table.asks_every_test(self.repo);
        if asked.is_empty() {
            return Ok(match is_every {
                true => Tested::NotAsked(
                    "the check of the company's settings tries its files".to_owned(),
                ),
                false => Tested::by_no_row(self.repo),
            });
        }
        let tree = self.clone.tree(self.head.as_str())?;
        // The files hold those of the commit that the change began at.
        let since = self.clone.committed(self.base)?;
        let mut passed = Vec::new();
        for OwnTests { folder, command } in asked {
            let last = runs.last_run(&tree, Path::new(&folder), &command, since)?;
            let lacks = match last {
                Some(EndedRun { id, passed: true }) => {
                    passed.push(id);
                    continue;
                }
                Some(EndedRun { id, passed: false }) => {
                    format!("run {id} of `{command}` failed on its files.")
                }
                None => format!(
                    "its files ask for a run of `{command}`, and none ended on them."
                ),
            };
            if self.fork {
                return Ok(Tested::Owed(format!(
                    "{lacks} It comes from a fork: the team lead of its task decides how a stranger's code is tried."
                )));
            }
            let at = match folder.is_empty() {
                true => "at the top".to_owned(),
                false => format!("in `{}`", folder.trim_end_matches('/')),
            };
            let by_another = match is_every {
                true => format!(" {}", self.by_another()),
                false => String::new(),
            };
            return Ok(Tested::Owed(format!(
                "{lacks} `co run add --task {} {}` {at} of a checkout of {} runs it.{by_another}",
                self.task.unwrap_or("<task>"),
                runs.whole_run(&command),
                self.head.short_sha()
            )));
        }
        Ok(Tested::Passed(passed))
    }
}

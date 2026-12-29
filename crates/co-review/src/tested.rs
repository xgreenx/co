//! Whether the tests of a commit passed, by the runs of this computer: a merge asks it where no server tests the commit.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::Path,
};

use co_callers::{
    Files as TextFiles,
    OwnTests,
};
use co_core::{
    At,
    LastTest,
    MergeTable,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    ShortSha as _,
    System,
    TestLanguage,
    TestedRun,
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

/// The test runs of this computer.
pub trait TestRuns {
    /// The newest run of the command `words` in `folder`, over exactly the files of `tree`, among those that passed or
    /// failed. A command for every test is also run by another that runs them all, and by none that keeps to some.
    /// None on these files is older than `since`. A newer run whose record nobody can read leaves the end unknown.
    fn last_run(
        &self,
        tree: &str,
        folder: &Path,
        words: &str,
        since: At,
    ) -> Result<Option<LastTest>, Refusal>;

    /// The arguments of `co run add` that make such a run of the whole command `words`.
    fn whole_run(&self, words: &str) -> String;
}

/// Whether the tests that a commit owes passed on exactly its files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tested {
    /// These did.
    Passed {
        /// Their numbers.
        runs: Vec<u64>,
        /// What nobody asked a run of, in words; none where they are all its tests.
        left: Option<String>,
    },
    /// Not all did, or nobody tells: why, and what runs them.
    Owed(String),
    /// It owes none, and why.
    NotAsked(String),
}

impl Tested {
    /// No row of approvals.toml asks for a run over what a change of `repo` holds.
    pub(crate) fn by_no_row(repo: &Repo) -> Tested {
        Tested::NotAsked(Tested::no_row(repo))
    }

    /// The same in words.
    fn no_row(repo: &Repo) -> String {
        format!(
            "no row `[[gate.merge.tested]]` of build/approvals.toml asks for one of what it changes in {repo}"
        )
    }
}

impl fmt::Display for Tested {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Tested::Passed { runs, left } => {
                let runs: Vec<String> = runs.iter().map(u64::to_string).collect();
                write!(f, "passed on its files: run {}", runs.join(", "))?;
                left.iter().try_for_each(|left| write!(f, ". {left}"))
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

/// The runs that a change owes.
#[derive(Default)]
struct Owes {
    runs: Vec<OwnTests>,
    /// The commands that `co` found and a row stands in place of.
    replaced: Vec<OwnTests>,
    /// The files that name packages of Python where no test of Python stands.
    untested: BTreeSet<String>,
    /// The folders of the projects below one of tests.
    beside: BTreeSet<String>,
}

impl Owes {
    /// What of its projects no run is asked of, in words.
    fn left(&self) -> Option<String> {
        let mut left = Vec::new();
        if !self.replaced.is_empty() {
            let replaced = self.replaced.iter();
            let replaced: Vec<String> = replaced
                .map(|OwnTests { folder, command }| {
                    format!("`{command}` {}", Untested::within(folder))
                })
                .collect();
            left.push(format!(
                "A row of build/approvals.toml stands in place of {}; a row of its own with `folder` asks for each again.",
                replaced.join(" and of ")
            ));
        }
        if !self.untested.is_empty() {
            let untested = self.untested.iter();
            let untested: Vec<String> =
                untested.map(|file| format!("`{file}`")).collect();
            left.push(format!(
                "No test of Python stands in the folder of {}, so none is asked for; a row with `folder` asks for one.",
                untested.join(" or of ")
            ));
        }
        if !self.beside.is_empty() {
            let beside = self.beside.iter();
            let beside: Vec<String> = beside
                .map(|folder| format!("`{}`", folder.trim_end_matches('/')))
                .collect();
            left.push(format!(
                "Not asked for the tests of {}, below a folder of tests or libraries; a row with `folder` for each asks for them.",
                beside.join(", ")
            ));
        }
        (!left.is_empty()).then(|| left.join(" "))
    }
}

impl Untested<'_> {
    /// Where `folder` stands in a checkout, in words.
    fn within(folder: &str) -> String {
        match folder.is_empty() {
            true => "at the top".to_owned(),
            false => format!("in `{}`", folder.trim_end_matches('/')),
        }
    }

    /// The row of approvals.toml by which the project in `folder` names the command of its tests, in words.
    fn row(&self, folder: &str) -> String {
        let folder = match folder.trim_end_matches('/') {
            "" => ".",
            folder => folder,
        };
        format!(
            "`[[gate.merge.tested]]` with `repo = \"{}\"`, `folder = \"{folder}\"` and that command as `run`",
            self.repo
        )
    }

    /// How the project in `folder` goes by another command than the one that `co` found, in words.
    fn by_another(&self, folder: &str) -> String {
        format!(
            "Where the project needs another command, build/approvals.toml of the company takes a row {}.",
            self.row(folder)
        )
    }

    /// Why nobody can tell what tests the projects of `unknown`, by folder and language, and the rows that say it. A row whose
    /// command tells no language stands in place of all that was `found` in its folder, so each of those gets one too.
    fn unknown(
        &self,
        unknown: &BTreeMap<(String, TestLanguage), String>,
        found: &[OwnTests],
    ) -> String {
        let mut asked: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut files = Vec::new();
        for ((folder, language), file) in unknown {
            files.push(format!("`{folder}{file}`"));
            asked
                .entry(folder)
                .or_default()
                .push(format!("<the command of its tests in {language}>"));
        }
        let mut rows = String::new();
        for (folder, asked) in asked {
            let found = found.iter().filter(|own| own.folder == folder);
            let known = found.map(|own| own.command.as_str());
            let name = match folder.trim_end_matches('/') {
                "" => ".",
                folder => folder,
            };
            for run in known.chain(asked.iter().map(String::as_str)) {
                rows.push_str(&format!(
                    "\n[[gate.merge.tested]]\nrepo = \"{}\"\nfolder = \"{name}\"\nrun = \"{run}\"\n",
                    self.repo
                ));
            }
        }
        format!(
            "co knows no command that runs the tests of {}. build/approvals.toml of the company names it; `run = \"\"` says that \
             there are none:\n{rows}",
            files.join(" and ")
        )
    }

    /// The test runs that it owes: those of the rows of `table` that name the repository; and under the row of `*` every test
    /// of each project of which no row speaks. An error, in words, for a project whose tests nobody named and `co` does not
    /// know.
    fn owes(&self, table: &MergeTable) -> Result<Owes, String> {
        let asked = table.asked_runs(self.repo, self.paths).into_iter();
        let mut runs: Vec<OwnTests> = asked
            .map(|TestedRun { folder, run }| OwnTests {
                folder: folder.to_owned(),
                command: run.to_owned(),
            })
            .collect();
        let files = TextFiles {
            clone: self.clone.path(),
            commit: self.head,
            runner: &System::default(),
        };
        let is_every = table.asks_every_test(self.repo);
        let found = match OwnTests::of(&files) {
            Ok(found) => found,
            Err(why) if is_every => {
                return Err(format!("{why}. {}", self.by_another("")));
            }
            // Its rows name what tests it.
            Err(_) => {
                return Ok(Owes {
                    runs,
                    ..Owes::default()
                })
            }
        };
        let speaks =
            |folder: &str, language| table.speaks_of(self.repo, folder, language);
        let beside = found.beside.into_iter();
        let beside = beside
            .filter(|(folder, language)| !speaks(folder, *language))
            .map(|(folder, _)| folder)
            .collect();
        let mut untested = found.untested;
        untested.retain(|file| {
            let folder = &file[..file.rfind('/').map_or(0, |at| at + 1)];
            is_every && !speaks(folder, TestLanguage::Python)
        });
        let mut own = found.own;
        own.retain(|own| {
            let language = TestLanguage::of(&own.command);
            !language.is_some_and(|language| speaks(&own.folder, language))
        });
        if is_every {
            let mut unknown = found.unknown;
            unknown.retain(|(folder, language), _| !speaks(folder, *language));
            if !unknown.is_empty() {
                return Err(self.unknown(&unknown, &own));
            }
        }
        let is_whole = table.speaks_of_whole(self.repo);
        let (own, mut replaced): (Vec<OwnTests>, Vec<OwnTests>) =
            own.into_iter().partition(|_| is_every);
        replaced.retain(|own| is_whole && !runs.contains(own));
        let is_known = !own.is_empty() || table.names(self.repo);
        if is_every && !is_known && !REPOSITORY.eq_ignore_ascii_case(self.repo.as_str()) {
            return Err(format!(
                "co knows no command that runs the tests of {}, so build/approvals.toml of the company needs a row {}.",
                self.repo,
                self.row("")
            ));
        }
        runs.extend(own);
        Ok(Owes {
            runs,
            replaced,
            untested,
            beside,
        })
    }

    /// How it stands by `runs` with what `table` asks for.
    pub fn stands(
        &self,
        table: &MergeTable,
        runs: &(impl TestRuns + ?Sized),
    ) -> Result<Tested, Refusal> {
        let owes = match self.owes(table) {
            Ok(owes) => owes,
            Err(why) => return Ok(Tested::Owed(why)),
        };
        let left = owes.left();
        let is_every = table.asks_every_test(self.repo);
        if owes.runs.is_empty() {
            let why = match is_every && !table.names(self.repo) {
                true => "the check of the company's settings tries its files".to_owned(),
                false => Tested::no_row(self.repo),
            };
            // Whoever prints it ends the sentence.
            return Ok(Tested::NotAsked(match left {
                Some(left) => format!("{why}. {}", left.trim_end_matches('.')),
                None => why,
            }));
        }
        let tree = self.clone.tree(self.head.as_str())?;
        // The files hold those of the commit that the change began at.
        let since = self.clone.committed(self.base)?;
        let mut passed = Vec::new();
        for OwnTests { folder, command } in owes.runs {
            let last = runs.last_run(&tree, Path::new(&folder), &command, since)?;
            let lacks = match last {
                Some(LastTest::Passed(id)) => {
                    passed.push(id);
                    continue;
                }
                Some(LastTest::Failed(id)) => {
                    format!("run {id} of `{command}` failed on its files.")
                }
                Some(LastTest::Unknown(id)) => format!(
                    "the record of run {id} does not read or is gone, and it may be a newer run of `{command}` on its files."
                ),
                None => format!(
                    "its files ask for a run of `{command}`, and none ended on them."
                ),
            };
            if self.fork {
                return Ok(Tested::Owed(format!(
                    "{lacks} It comes from a fork: the team lead of its task decides how a stranger's code is tried."
                )));
            }
            let at = Untested::within(&folder);
            let by_another = match is_every {
                true => format!(" {}", self.by_another(&folder)),
                false => String::new(),
            };
            return Ok(Tested::Owed(format!(
                "{lacks} `co run add --task {} {}` {at} of a checkout of {} runs it.{by_another}",
                self.task.unwrap_or("<task>"),
                runs.whole_run(&command),
                self.head.short_sha()
            )));
        }
        Ok(Tested::Passed { runs: passed, left })
    }
}

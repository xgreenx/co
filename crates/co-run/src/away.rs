//! Which run may leave this machine: its files are those of a pushed commit, or such a commit's with changes of text that the
//! search before a push passes, and no word of its command is a place on this machine. A private repository goes to the
//! company's own machine alone, and only where the settings name it. What nobody released yet goes where no stranger reads it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    fs,
    io,
    num::NonZeroUsize,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    CommandRunner,
    Refuses,
    Repo,
    Sha,
};
use serde::Deserialize;

use crate::{
    each::Each,
    entry::{
        Limit,
        What,
    },
    lanes::NamedTests,
    report::Report,
    runners::Runners,
};

mod code;
mod door;
mod files;
mod git;
mod hosted;
mod install;
mod machine;
mod macos;
mod nextest;
mod offers;
mod pack;
mod reading;
mod row;
mod run_folder;
mod seen;
mod sends;
mod words;

pub use code::CODE;
pub(crate) use code::{
    CodeName,
    Packing,
};
pub use door::{
    AtDoor,
    Relayed,
};
pub use files::Carries;
use git::Change;
pub(crate) use git::Git;
use hosted::RunBranch;
pub use hosted::{
    Branches,
    Host,
    Hosted,
    Tests,
    Whole,
};
pub use install::Install;
pub use machine::{
    Ended,
    Machine,
    Part,
    Reach,
};
use macos::MacCode;
use nextest::Nextest;
pub(crate) use offers::FILE;
pub use offers::Offers;
pub use pack::Pack;
pub use reading::{
    Calls,
    Held,
    Reads,
    Wanted,
};
pub use row::{
    Made,
    Name,
    NoName,
    NoPattern,
    Pattern,
    RepositoryRow,
    Rows,
};
pub use run_folder::{
    RunFolder,
    RunFolderError,
};
use seen::{
    GitHub,
    Shown,
};
pub use seen::{
    Heads,
    Look,
};
pub use sends::Sends;
pub(crate) use sends::{
    Came,
    Sent,
};
pub(crate) use words::{
    Asks,
    BEGINS,
    Fate,
    HOLDS,
    LACKS,
    NOT_THERE,
    NOTHING,
    Order,
    REFUSES,
    Reading,
    TOOK,
    WAITS_ONE,
};

/// Where GitHub shows its repositories.
pub const GITHUB: &str = "https://github.com";

/// The folder that Playwright leaves behind.
const LEFT_BEHIND: &str = "test-results";

/// How git writes a submodule, the two kinds of a file of text, and no file at all.
pub(crate) const SUBMODULE: &str = "160000";
const TEXT: [&str; 2] = ["100644", "100755"];
const NO_FILE: &str = "000000";

/// `[leaves]` of `lanes.toml`: what may run on another machine, and what never leaves this one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leaves {
    /// The folder of the other machine below the home folder: its `address`, its host key and the key that hands in jobs.
    pub(crate) machine: Option<PathBuf>,
    /// The repositories whose runs stay on this machine: every other one goes, a private one too. Without this list a private
    /// one stays.
    here: Option<BTreeSet<Repo>>,
    /// How a part of a branch's name begins whose work nobody outside may see before it is merged.
    unseen: Vec<String>,
    /// The reasons to go ahead whose runs any machine answers; every other needs this one.
    #[serde(default)]
    front: BTreeSet<String>,
    /// The threads of one place there: browser tests that ask for more workers lose the machine before their end.
    threads: NonZeroUsize,
    /// How the tests of each repository that start a sandbox are known.
    #[serde(default)]
    hosted: BTreeMap<Repo, Hosted>,
    /// The repositories every test of which GitHub's Linux machines run at once.
    #[serde(default)]
    whole: BTreeMap<Repo, Whole>,
}

impl Leaves {
    /// Whether the runs of `repo` stay on this machine.
    pub(crate) fn stays(&self, repo: &Repo) -> bool {
        self.here.as_ref().is_some_and(|here| here.contains(repo))
    }

    /// Whether a test that `what` picks starts a sandbox, so that no run that a session holds can pass it, on this machine
    /// either.
    pub fn hosts(&self, what: &What, runner: &dyn CommandRunner) -> Result<bool, Stays> {
        let (Some(repo), Some(tree)) = (&what.repo, &what.tree) else {
            return Ok(false);
        };
        let Some(hosted) = self.hosted(repo) else {
            return Ok(false);
        };
        let git = Git::of(&what.clone, runner);
        Ok(hosted.picked(&git, tree, &what.command)?.is_some())
    }

    /// How the tests of `repo` that start a sandbox are known.
    pub fn hosted(&self, repo: &Repo) -> Option<&Hosted> {
        self.hosted.get(repo)
    }

    /// How GitHub's Linux machines run every test of `repo`.
    pub fn whole(&self, repo: &Repo) -> Option<&Whole> {
        self.whole.get(repo)
    }

    /// Where the runs on GitHub's machines go, by repository.
    fn branches(&self) -> impl Iterator<Item = (&Repo, &RunBranch)> {
        self.whole.iter().map(|(repo, whole)| (repo, &whole.branch))
    }

    /// Where `job` goes, if to one of GitHub's machines.
    fn branch(&self, job: &Job) -> Option<&RunBranch> {
        let Host::Linux = job.hosted?;
        Some(&self.whole(&job.repo)?.branch)
    }

    /// Whether nobody outside may see `branch` yet.
    fn hides(&self, branch: &str) -> bool {
        let hidden = |part: &str| {
            self.unseen
                .iter()
                .any(|begins| part.starts_with(begins.as_str()))
        };
        branch.split('/').any(hidden)
    }
}

/// Where a run would run, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goes {
    /// On the other machine.
    There,
    /// On this machine, for this reason.
    Here(String),
    /// On neither before whoever adds it mended this.
    Not(String),
}

impl Goes {
    /// Where `what` runs, by its `job`. A run for another machine alone never stays here: what keeps it there for good is
    /// its adder's to mend.
    fn of(what: &What, job: &Result<Job, Stays>) -> Goes {
        match job {
            Ok(_) => Goes::There,
            Err(Stays::Amiss(why)) => Goes::Not(why.clone()),
            Err(Stays::Here(why) | Stays::Private(why)) if what.server.is_some() => {
                Goes::Not(why.clone())
            }
            Err(Stays::Here(why) | Stays::Private(why) | Stays::Shut(why)) => {
                Goes::Here(why.clone())
            }
            Err(ended @ (Stays::Unsigned(_) | Stays::Lost(_) | Stays::Cut(_))) => {
                Goes::Here(ended.to_string())
            }
        }
    }
}

/// Why a run stays.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Stays {
    /// It is one for this machine.
    #[error("{0}")]
    Here(String),
    /// It is one for this machine, since GitHub shows its repository to no stranger.
    #[error("{0}")]
    Private(String),
    /// Whoever adds it can mend this.
    #[error("{0}")]
    Amiss(String),
    /// Nobody can tell now; a later look may.
    #[error("{0}")]
    Shut(String),
    /// The program that signs in to GitHub failed, and said this. It may for now, or for good. Only a private repository asks for it.
    #[error("git's sign-in to GitHub failed: {0}")]
    Unsigned(String),
    /// The other machine began it and gave no end; these are the last lines that it said. A later try may end.
    #[error("the other machine was lost before the end; {}", Stays::said(.0))]
    Lost(Vec<String>),
    /// The other machine ended it at this limit, as it would again.
    #[error("it was {0}")]
    Cut(Limit),
}

impl Refuses for Stays {}

impl Stays {
    fn here(why: impl Into<String>) -> Stays {
        Stays::Here(why.into())
    }

    /// Whether GitHub said that it shows the repository to no stranger.
    pub fn is_private(&self) -> bool {
        match self {
            Stays::Private(_) | Stays::Unsigned(_) => true,
            Stays::Here(_)
            | Stays::Amiss(_)
            | Stays::Shut(_)
            | Stays::Lost(_)
            | Stays::Cut(_) => false,
        }
    }

    /// What the other machine said by these last lines of it.
    pub(crate) fn said(last: &[String]) -> String {
        match last {
            [] => "it said nothing".to_owned(),
            _ => format!("its last lines: {}", last.join(" / ")),
        }
    }

    /// That a job has no end of its own, and nothing is known of what it said.
    pub(crate) fn lost() -> Stays {
        Stays::Lost(Vec::new())
    }

    /// The same; for a job that has begun, with why its files did not all go over.
    fn without_files(self, error: &io::Error) -> Stays {
        match self {
            Stays::Lost(mut told) => {
                told.push(format!("the files did not all go over: {error}"));
                Stays::Lost(told)
            }
            Stays::Here(_)
            | Stays::Private(_)
            | Stays::Amiss(_)
            | Stays::Shut(_)
            | Stays::Unsigned(_)
            | Stays::Cut(_) => self,
        }
    }

    /// The last `lines` of `log` that hold a word, in no more than `signs`, as the reason of a failure.
    fn last_of(log: &str, (lines, signs): (usize, usize)) -> String {
        let words = log.lines().rev().filter(|line| !line.trim().is_empty());
        let mut last: Vec<&str> = words.take(lines).collect();
        last.reverse();
        last.join(" / ").chars().take(signs).collect()
    }

    /// That git did not read a commit, for `error`.
    fn unread(error: impl fmt::Display) -> Stays {
        Stays::Here(format!("git does not read the commit: {error}"))
    }
}

/// What another machine is asked for.
#[derive(Clone, Debug)]
pub struct Job {
    /// The repository.
    pub repo: Repo,
    /// The commit whose files it tests: a public one, or changes on such a one that no branch holds.
    pub commit: Sha,
    /// The tree of those files.
    pub tree: Sha,
    /// Whose work it is: the other machine keeps a folder for each branch, with all that was built in it.
    pub branch: String,
    /// The words of the command.
    pub command: Vec<String>,
    /// Which of GitHub's machines run it, once the commit is pushed to a branch of its own; none for the other machine.
    pub hosted: Option<Host>,
    /// By which its tests are counted.
    pub runners: Runners,
    /// What it needs of the other machine; none where the script there sets that.
    pub row: Option<RepositoryRow>,
}

impl Job {
    /// The branch whose folder there `what` builds in: the one its clone stands on, else what `shown` calls its commit. A run
    /// of a commit asks for that first, since its clone may stand elsewhere.
    fn line(what: &What, shown: &Shown) -> String {
        let headed = || shown.headed(what.commit.as_ref()?);
        let stands = what.branch.clone();
        let line = match what.of_commit {
            true => headed().or(stands),
            false => stands.or_else(headed),
        };
        line.unwrap_or_else(|| "no-branch".to_owned())
    }

    /// Whether one call takes it along with `first`: both are on the same files.
    fn goes_with(&self, first: &Job) -> bool {
        (&self.repo, &self.commit, &self.branch)
            == (&first.repo, &first.commit, &first.branch)
    }

    /// The one that does all of `jobs`, which go together, in their order; none for no job.
    fn of_all(jobs: &[Job]) -> Option<Job> {
        let first = jobs.first()?;
        let report = Report::of(&first.commit);
        let told = jobs
            .iter()
            .map(|job| report.command(job.command.clone(), &job.runners));
        let mut told: Vec<Vec<String>> = told.collect();
        let command = match told.len() {
            1 => told.remove(0),
            _ => {
                let commands = told.iter().map(Vec::as_slice);
                Each::of(&first.commit).command(commands)
            }
        };
        Some(Job {
            command,
            ..first.clone()
        })
    }

    /// The tests and their modules that a member's `command` picks and macOS alone runs: the other machine leaves them out.
    pub fn left_out(
        &self,
        command: &[String],
        clone: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<BTreeSet<String>, Stays> {
        let Some(tests) = NamedTests::of(command) else {
            return Ok(BTreeSet::new());
        };
        let code = MacCode::of(&Git::of(clone, runner), &self.commit)?;
        Ok(code.picked(&tests))
    }

    /// The files of `clone` in which it changes code that macOS alone compiles, which the other machine does not build.
    pub fn unbuilt(
        &self,
        clone: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<BTreeSet<String>, Stays> {
        MacCode::unbuilt(&Git::of(clone, runner), &self.commit)
    }
}

/// Who can read the files of a run once they left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readers {
    /// Anybody: GitHub shows them.
    Anybody,
    /// The company's own machine alone.
    Machine,
    /// That machine, which works on a private repository: its files may name the company, and hold no secret.
    Within,
}

/// The search before a push, for what strangers may not read.
pub trait Search {
    /// What it finds in the changes of `commit` on `base`, in `clone`, that `readers` may not read; none where it finds
    /// nothing. An error where it did not search.
    fn finds(
        &self,
        clone: &Path,
        base: &Sha,
        commit: &Sha,
        readers: Readers,
    ) -> Result<Option<String>, String>;
}

/// The files of a run, beside what GitHub shows of their repository.
struct Files<'a> {
    git: &'a Git<'a>,
    commit: &'a Sha,
    tree: &'a Sha,
    /// When the run was added.
    since: At,
    shown: Shown,
    /// The commit and those before it that GitHub does not show.
    own: BTreeSet<Sha>,
}

/// The choice whether a run may leave.
#[derive(Clone)]
pub struct Away<'a> {
    /// The settings.
    pub leaves: &'a Leaves,
    /// By which the tests of a run are counted.
    pub runners: &'a Runners,
    /// Where strangers read the repositories: [`GITHUB`].
    pub github: &'a str,
    /// The search before a push.
    pub search: &'a dyn Search,
    /// What runs git.
    pub runner: &'a dyn CommandRunner,
    /// The folder that keeps which commits may go: the search passed all of each, or GitHub shows it.
    pub searched: &'a Path,
}

impl Away<'_> {
    /// Where `what`, added at `since`, runs.
    pub fn goes(&self, what: &What, since: At) -> Goes {
        Goes::of(what, &self.job(what, since, None))
    }

    /// The job of `what`, added at `since`; the reason where it stays. GitHub is asked here unless `look` has.
    pub fn job(&self, what: &What, since: At, look: Option<Look>) -> Result<Job, Stays> {
        if what.mac.is_some() {
            return Err(Stays::here("it is for this machine"));
        }
        if let Some(front) = what
            .front
            .as_ref()
            .filter(|front| !self.leaves.front.contains(*front))
        {
            return Err(Stays::Here(format!(
                "a run in front for its {front} needs this machine"
            )));
        }
        let command = self.command(what)?;
        let (Some(repo), Some(commit), Some(tree)) =
            (&what.repo, &what.commit, &what.tree)
        else {
            return Err(Stays::here("it is of no commit"));
        };
        if self.leaves.stays(repo) {
            return Err(Stays::Here(format!(
                "the settings keep {repo} on this machine"
            )));
        }
        let git = Git::of(&what.clone, self.runner);
        let github = GitHub {
            address: self.github,
            runner: self.runner,
        };
        let shown = match look {
            Some(look) => look.came(),
            None => github.shown(&git, (repo, self.leaves.here.is_some())),
        }?;
        let files = Files {
            own: git.beyond(commit, &shown.heads())?,
            git: &git,
            commit,
            tree,
            since,
            shown,
        };
        if what.github.is_some() {
            let (goes, shows) = self.leaving(&files, Readers::Anybody)?;
            if !shows && !what.public {
                return Err(Stays::here(
                    "GitHub does not show these files yet; `--public` lets everybody read them there while it runs",
                ));
            }
            Whole::acts_as_main(&git, &files.shown.main, &goes)?;
            let tree = git.tree_of(&goes)?;
            return Ok(Job {
                repo: repo.clone(),
                // A commit of its own: a request's checks stand on the one that GitHub shows, and its branch and its end are
                // found by it.
                commit: git.commit_now(&goes, &tree)?,
                tree,
                branch: Job::line(what, &files.shown),
                command,
                hosted: what.github,
                runners: self.runners.clone(),
                row: None,
            });
        }
        let readers = match what.public {
            true => Readers::Anybody,
            false => Readers::Machine,
        };
        let (goes, _) = self.leaving(&files, readers)?;
        Away::for_mac(&git, &goes, &what.command)?;
        let (commit, command) = match &what.in_turn {
            Some(turn) => (git.commit(&goes, &turn.tree)?, turn.command(command)),
            None => {
                // What `command` has before the member's own words leads to their folder.
                let mut command = command;
                command.truncate(command.len() - what.command.len());
                let mut own = Nextest::instead(&git, &goes, what)?;
                Offers::asked_of(&mut own);
                command.extend(own);
                (goes, command)
            }
        };
        Ok(Job {
            repo: repo.clone(),
            tree: git.tree_of(&commit)?,
            branch: Job::line(what, &files.shown),
            commit,
            command,
            hosted: None,
            runners: self.runners.clone(),
            row: None,
        })
    }

    /// The commit of `files` that may leave for `readers`, and whether GitHub shows it.
    fn leaving(&self, files: &Files<'_>, readers: Readers) -> Result<(Sha, bool), Stays> {
        if readers == Readers::Anybody {
            if files.shown.private {
                return Err(Stays::Private(
                    "GitHub shows its repository to no stranger".to_owned(),
                ));
            }
            self.unseen(files)?;
        }
        self.submodules(files.git, files.tree)?;
        if files.shown.private {
            let (nothing, main) = files.git.by_itself(&files.shown.main)?;
            self.searched_once(files.git, (&nothing, &main), &files.shown.main)
                .map_err(|why| match why {
                    Stays::Here(why) => Stays::Here(format!("{why}, in its main")),
                    why => why,
                })?;
        }
        let public = files.public()?;
        if files.git.tree_of(&public)? == *files.tree {
            if files.shown.private {
                self.searched_whole(files.git, &files.shown.main, files.tree)?;
            }
            return Ok((public, true));
        }
        let readers = match files.shown.private {
            true => Readers::Within,
            false => readers,
        };
        let made = self.changes(files, &public, readers)?;
        if files.shown.private {
            self.searched_whole(
                files.git,
                &files.shown.main,
                &files.git.tree_of(&made)?,
            )?;
        }
        Ok((made, false))
    }

    /// Passes all that `tree` of a private repository holds beyond `base`: nobody searched a commit of its branches because
    /// strangers read it.
    fn searched_whole(&self, git: &Git<'_>, base: &Sha, tree: &Sha) -> Result<(), Stays> {
        self.searched(git, base, &git.commit(base, tree)?, Readers::Within)
    }

    /// The folder that keeps the trees with the files of submodules in them.
    pub(crate) fn joined(&self) -> PathBuf {
        self.searched.join("joined")
    }

    /// Passes `commit` on `base`, which stand for all of `whole`: once found clean it is not searched again.
    fn searched_once(
        &self,
        git: &Git<'_>,
        (base, commit): (&Sha, &Sha),
        whole: &Sha,
    ) -> Result<(), Stays> {
        let passed = self.searched.join(whole.as_str());
        if passed.exists() {
            return Ok(());
        }
        self.searched(git, base, commit, Readers::Within)?;
        self.keeps(whole);
        Ok(())
    }

    /// Keeps that `commit` may go: no later run asks about it.
    fn keeps(&self, commit: &Sha) {
        let passed = self.searched.join(commit.as_str());
        let kept =
            fs::create_dir_all(self.searched).and_then(|()| fs::write(&passed, ""));
        if let Err(error) = kept {
            tracing::warn!(path = %passed.display(), %error, "co run: a commit is searched again at the next run");
        }
    }

    /// Passes the submodules of `tree`, whose files go along: each is a commit that GitHub shows to strangers, or the search
    /// passed over all of it.
    fn submodules(&self, git: &Git<'_>, tree: &Sha) -> Result<(), Stays> {
        let listed = git.listed(tree)?;
        let entries = listed.split_terminator('\0').filter_map(|entry| {
            let (kind, path) = entry.split_once('\t')?;
            kind.starts_with(SUBMODULE).then_some((kind, path))
        });
        for (kind, path) in entries {
            let commit = kind
                .rsplit(' ')
                .next()
                .and_then(|id| id.parse::<Sha>().ok());
            let commit =
                commit.ok_or_else(|| Stays::unread(format!("submodule {path}")))?;
            let clone = git.clone.join(path);
            // Without its own git folder, git there would answer for the clone around it.
            if !clone.join(".git").exists() {
                return Err(Stays::Amiss(format!(
                    "the clone lacks the submodule {path}: git submodule update --init --recursive"
                )));
            }
            let within = Git::of(&clone, self.runner);
            if !within.holds(&commit)? {
                return Err(Stays::Amiss(format!(
                    "the clone lacks the commit of its submodule {path}: git submodule update --init --recursive"
                )));
            }
            self.passes_whole(&within, &commit)
                .map_err(|why| match why {
                    Stays::Here(why) => {
                        Stays::Here(format!("{why}, in its submodule {path}"))
                    }
                    why => why,
                })?;
            self.submodules(&within, &within.tree_of(&commit)?)?;
        }
        Ok(())
    }

    /// Passes `commit` of the submodule at `git`, once for all runs.
    fn passes_whole(&self, git: &Git<'_>, commit: &Sha) -> Result<(), Stays> {
        if self.searched.join(commit.as_str()).exists() {
            return Ok(());
        }
        if self.shows(git, commit)? {
            self.keeps(commit);
            return Ok(());
        }
        let (nothing, whole) = git.by_itself(commit)?;
        self.searched_once(git, (&nothing, &whole), commit)
    }

    /// Whether GitHub shows `commit` of the submodule at `git` to strangers.
    fn shows(&self, git: &Git<'_>, commit: &Sha) -> Result<bool, Stays> {
        let remote = git.or_none(&["config", "--get", "remote.origin.url"])?;
        let Some(repo) = Repo::of_remote(remote.trim()) else {
            return Ok(false);
        };
        let github = GitHub {
            address: self.github,
            runner: self.runner,
        };
        match github.shown(git, (&repo, false)) {
            Ok(shown) => Ok(git.beyond(commit, &shown.heads())?.is_empty()),
            Err(Stays::Here(_) | Stays::Private(_)) => Ok(false),
            Err(why) => Err(why),
        }
    }

    /// Passes what `commit` changes on `base` where the search finds nothing that `readers` may not read.
    fn searched(
        &self,
        git: &Git<'_>,
        base: &Sha,
        commit: &Sha,
        readers: Readers,
    ) -> Result<(), Stays> {
        match self.search.finds(git.clone, base, commit, readers) {
            Ok(None) => Ok(()),
            Ok(Some(found)) => {
                let found: Vec<&str> = found
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .collect();
                Err(Stays::Here(format!(
                    "the search before a push stops its changes: {}",
                    found.join("; ")
                )))
            }
            Err(why) => Err(Stays::Shut(format!(
                "the search before a push did not run: {why}"
            ))),
        }
    }

    /// The words that the other machine gets: `what`'s own, in its folder.
    fn command(&self, what: &What) -> Result<Vec<String>, Stays> {
        let command = &what.command;
        if let Some(place) = command.iter().find(|word| Word(word).is_here()) {
            return Err(Stays::Here(format!("{place:?} is a place on this machine")));
        }
        let browser = command.iter().any(|word| word == "playwright");
        let threads = self.leaves.threads;
        if browser
            && Word::workers(command).any(|asked| {
                asked
                    .parse()
                    .map_or(true, |asked: usize| asked > threads.get())
            })
        {
            return Err(Stays::Amiss(format!(
                "one place on the other machine has {threads} threads: write --workers={threads} or fewer, or leave it out"
            )));
        }
        let folder = what.folder.to_string_lossy();
        if folder.is_empty() {
            return Ok(command.clone());
        }
        let within = ["env", "-C", &folder].map(str::to_owned);
        Ok(within.into_iter().chain(command.iter().cloned()).collect())
    }

    /// Refuses a name that picks tests which macOS alone runs, and no other.
    fn for_mac(git: &Git<'_>, commit: &Sha, command: &[String]) -> Result<(), Stays> {
        let Some(tests) = NamedTests::of(command).filter(|tests| !tests.names.is_empty())
        else {
            return Ok(());
        };
        let code = MacCode::of(git, commit)?;
        let mut names = tests.names.iter();
        let on_mac = names.clone().any(|name| code.runs(&tests.suites, name));
        if !on_mac {
            return Ok(());
        }
        let elsewhere = code.elsewhere(git, commit, &tests)?;
        match names.find(|name| {
            code.runs(&tests.suites, name)
                && !elsewhere.iter().any(|test| test.contains(name.as_str()))
        }) {
            Some(name) => {
                Err(Stays::Here(format!("`{name}` picks tests for macOS alone")))
            }
            None => Ok(()),
        }
    }

    /// Refuses what strangers may not read yet: a commit that no branch holds; the work of a hidden branch,
    /// where the clone stood on it since the run was added or where it shares a commit of `own` with the run's; and a file
    /// of theirs that is one of such a branch's own.
    fn unseen(&self, files: &Files<'_>) -> Result<(), Stays> {
        let Files {
            git,
            commit,
            tree,
            own,
            ..
        } = files;
        let branches = ["refs/heads", "refs/remotes"];
        let refs = git.read(&[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            branches[0],
            branches[1],
        ])?;
        let refs: Vec<(&str, &str)> = refs
            .lines()
            .filter_map(|line| line.split_once(' '))
            .collect();
        // A look for the branches behind which it lies walks their commits: most runs are of a branch's last one.
        if own.contains(commit) && !refs.iter().any(|(tip, _)| *tip == commit.as_str()) {
            let holding = git.read(&[
                "for-each-ref",
                "--contains",
                commit.as_str(),
                branches[0],
                branches[1],
            ])?;
            if holding.is_empty() {
                return Err(Stays::Amiss(
                    "GitHub does not show its commit, and no branch holds it: git switch -c <branch>, or for work on a \
                     finding that is not public yet let the run go without `--public`"
                        .to_owned(),
                ));
            }
        }
        let stood = git.stood(files.since, own)?;
        if let Some(branch) = stood.iter().find(|branch| self.leaves.hides(branch)) {
            return Err(Stays::Here(format!(
                "nobody outside may see the branch {branch} yet"
            )));
        }
        let names = refs.into_iter().map(|(_, name)| name);
        let hidden: Vec<&str> =
            names.filter(|branch| self.leaves.hides(branch)).collect();
        if hidden.is_empty() {
            return Ok(());
        }
        let paths = git.files(tree)?;
        let heads = files.shown.heads();
        let shares = |branches: &[&str]| -> Result<Option<String>, Stays> {
            let theirs = git.objects(branches, &heads)?;
            if own.iter().any(|one| theirs.contains(one.as_str())) {
                return Ok(Some("its commit holds work of it".to_owned()));
            }
            let file = paths.iter().find(|(_, id)| theirs.contains(*id));
            Ok(file.map(|(path, _)| format!("{path} is as it is there")))
        };
        // One look at all of them, and one at each only to name the branch.
        let Some(shared) = shares(&hidden)? else {
            return Ok(());
        };
        let mut found = (hidden.join(" or "), shared);
        for branch in hidden {
            if let Some(shared) = shares(&[branch])? {
                found = (branch.to_owned(), shared);
                break;
            }
        }
        let (branch, shared) = found;
        Err(Stays::Here(format!(
            "nobody outside may see the branch {branch} yet, and {shared}"
        )))
    }

    /// A commit of the files on `base` that no branch holds, once each file it changes is known as text and the search passed
    /// over it. What browser tests left behind stays out, but for the files of it that git knows: by its index, or by the
    /// run's commit where the clone stands on another one by now.
    fn changes(
        &self,
        files: &Files<'_>,
        base: &Sha,
        readers: Readers,
    ) -> Result<Sha, Stays> {
        let Files {
            git, commit, tree, ..
        } = files;
        let mut known = git.names(&["ls-files", "-z"])?;
        if git.sha("HEAD")? != **commit {
            known.extend(git.paths(commit)?);
        }
        let left: Vec<String> = git
            .paths(tree)?
            .into_iter()
            .filter(|path| {
                path.split('/').any(|part| part == LEFT_BEHIND) && !known.contains(path)
            })
            .collect();
        let tree = git.without(tree, &left)?;
        self.passes(git, base, &tree, readers)
    }

    /// A commit of `tree` on `base` that no branch holds, once each file it changes is known as text and the search passed
    /// over it.
    fn passes(
        &self,
        git: &Git<'_>,
        base: &Sha,
        tree: &Sha,
        readers: Readers,
    ) -> Result<Sha, Stays> {
        let mut changed = git.changed(base, tree)?;
        // The files of a submodule were passed by themselves.
        changed.retain(|change| ![NO_FILE, SUBMODULE].contains(&change.mode.as_str()));
        let unread = |change: &Change| {
            let path = &change.path;
            Stays::Here(format!(
                "it changes {path}, which the search before a push does not read"
            ))
        };
        if let Some(change) = changed
            .iter()
            .find(|change| !TEXT.contains(&change.mode.as_str()))
        {
            return Err(unread(change));
        }
        let held = git.held(changed.iter().map(|change| change.blob.as_str()))?;
        let is_text =
            |held: &[u8]| !held.contains(&0) && std::str::from_utf8(held).is_ok();
        if let Some((change, _)) =
            changed.iter().zip(&held).find(|(_, held)| !is_text(held))
        {
            return Err(unread(change));
        }
        let made = git.commit(base, tree)?;
        self.searched(git, base, &made, readers)?;
        Ok(made)
    }
}

impl Files<'_> {
    /// Its commit, or where GitHub does not show that, the commit below all of `own` that its tree changes the fewest files
    /// of.
    fn public(&self) -> Result<Sha, Stays> {
        if !self.own.contains(self.commit) {
            return Ok(self.commit.clone());
        }
        let mut nearest: Option<(usize, Sha)> = None;
        for held in self.git.below(&self.own)? {
            let changed = [
                "diff-tree",
                "-r",
                "--name-only",
                held.as_str(),
                self.tree.as_str(),
            ];
            let changed = self.git.read(&changed)?.lines().count();
            if nearest.as_ref().is_none_or(|(fewest, _)| changed < *fewest) {
                nearest = Some((changed, held));
            }
        }
        let nearest = nearest.map(|(_, held)| held);
        nearest.ok_or_else(|| Stays::here("GitHub holds no commit that it stands on"))
    }
}

/// A word of a command, which goes as it is: no shell reads it on its way.
struct Word<'w>(&'w str);

impl Word<'_> {
    /// Whether it names a place on this machine, which another one lacks: a path from the root, from a home folder or out of
    /// the checkout, behind a sign or an option's letter too.
    fn is_here(&self) -> bool {
        let word = self.0;
        let letter = word.starts_with('-') && word.chars().nth(2) == Some('/');
        let within = |c: char| c.is_alphanumeric() || "_.-@*?])}".contains(c);
        let begins = word.match_indices(['/', '~']).any(|(at, _)| {
            let before = word[..at].chars().next_back();
            !before.is_some_and(within)
        });
        begins || letter || word.split(|c: char| !within(c)).any(|part| part == "..")
    }

    /// How many workers `command` asks for, each time it says so.
    fn workers(command: &[String]) -> impl Iterator<Item = &str> {
        let number =
            |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
        command.iter().enumerate().filter_map(move |(at, word)| {
            let asked = match word.as_str() {
                "--workers" | "-j" => command.get(at + 1)?.as_str(),
                word => word
                    .strip_prefix("--workers=")
                    .or_else(|| word.strip_prefix("-j"))?,
            };
            number(asked).then_some(asked)
        })
    }
}

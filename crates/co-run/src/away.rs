//! Which run may leave this machine: its files are those of a commit that a stranger reads at GitHub now, or such a
//! commit's with changes of text that the search before a push passes, and its command is one that text answers, in plain
//! words. The files go there with the words, so what nobody released yet stays.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    num::NonZeroUsize,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    CommandRunner,
    CompanyRoles,
    Refuses,
    Repo,
    RoleKey,
    Sha,
};
use serde::Deserialize;

use crate::{
    each::Each,
    entry::{
        Adder,
        What,
    },
    lanes::{
        NamedTests,
        Program,
    },
};

mod door;
mod git;
mod hosted;
mod machine;
mod macos;
mod nextest;
mod offers;
mod packages;
mod seen;
mod sends;

pub use door::{
    JOB,
    Relayed,
};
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
pub use machine::{
    Machine,
    Parcel,
    Part,
    Reach,
};
use macos::MacCode;
use nextest::Nextest;
pub(crate) use offers::FILE;
pub use offers::Offers;
use packages::Package;
pub use seen::Look;
use seen::{
    GitHub,
    Shown,
};
pub use sends::Sends;
pub(crate) use sends::{
    Came,
    Sent,
};

/// Where GitHub shows its repositories.
pub const GITHUB: &str = "https://github.com";

/// The options of the browser tests whose value picks tests by name.
const NAMING: [&str; 3] = ["-g", "--grep", "--grep-invert"];

/// The folder that Playwright leaves behind.
const LEFT_BEHIND: &str = "test-results";

/// How git writes a submodule, the two kinds of a file of text, and no file at all.
const SUBMODULE: &str = "160000";
const TEXT: [&str; 2] = ["100644", "100755"];
const NO_FILE: &str = "000000";

/// `[leaves.guarded]` of `lanes.toml`: whose changes of which repositories stay here until they are pushed, though those of
/// others go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Guarded {
    roles: BTreeSet<RoleKey>,
    repositories: BTreeSet<Repo>,
}

impl Guarded {
    /// Whether changes of `repo` that `adder` tests stay. Those of an adder without a known role stay too; each may send
    /// theirs by saying so.
    fn keeps(&self, repo: &Repo, adder: &Adder) -> bool {
        let named = |role: &RoleKey| self.roles.contains(role);
        self.repositories.contains(repo)
            && !adder.sends
            && adder.role.as_ref().is_none_or(named)
    }
}

/// `[leaves]` of `lanes.toml`: what may run on another machine, and what never leaves this one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leaves {
    /// The folder of the other machine below the home folder: its `address`, its host key and the key that hands in jobs.
    pub(crate) machine: Option<PathBuf>,
    /// The repositories whose runs go there by themselves, as do those of one that the settings name nowhere. For any other
    /// its `away` script sends them.
    #[serde(default)]
    pub(crate) repositories: BTreeSet<Repo>,
    /// The commands that text answers.
    pub(crate) programs: Vec<Program>,
    /// The repositories whose changes may go before they are pushed; of any other its pushed commits go alone.
    #[serde(default)]
    unpushed: BTreeSet<Repo>,
    /// Those of them of which some members' changes stay all the same.
    #[serde(default)]
    guarded: Guarded,
    /// How a part of a branch's name begins whose work nobody outside may see before it is merged.
    unseen: Vec<String>,
    /// The reasons to go ahead whose runs any machine answers; every other needs this one.
    #[serde(default)]
    front: BTreeSet<String>,
    /// The threads of one place there: browser tests that ask for more workers lose the machine before their end.
    threads: NonZeroUsize,
    /// The names of the files that say which packages a run needs: that machine holds those of `main` alone.
    #[serde(default)]
    pins: BTreeSet<String>,
    /// How the tests of each repository that start a sandbox are known.
    #[serde(default)]
    hosted: BTreeMap<Repo, Hosted>,
    /// The repositories every test of which GitHub's Linux machines run at once.
    #[serde(default)]
    whole: BTreeMap<Repo, Whole>,
}

impl Leaves {
    /// Whether the changes of `repo` may go before they are pushed.
    pub fn changes_of(&self, repo: &Repo) -> bool {
        self.unpushed.contains(repo)
    }

    /// Each name in `guarded` that guards nothing: a role that `roles` lacks, or a repository whose changes stay anyway.
    pub fn idle_guards(&self, roles: &CompanyRoles) -> Vec<String> {
        let Guarded {
            roles: guarded,
            repositories,
        } = &self.guarded;
        let unknown = guarded.iter().filter(|role| !roles.has(role.as_str()));
        let unknown = unknown.map(|role| format!("{role}, no role of roles.toml"));
        let idle = repositories.difference(&self.unpushed);
        let idle = idle.map(|repo| format!("{repo}, which `unpushed` does not name"));
        unknown.chain(idle).collect()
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
        let mac = self.hosted.iter().map(|(repo, mac)| (repo, &mac.branch));
        mac.chain(self.whole.iter().map(|(repo, whole)| (repo, &whole.branch)))
    }

    /// Where `job` goes, if to one of GitHub's machines.
    fn branch(&self, job: &Job) -> Option<&RunBranch> {
        Some(match job.hosted? {
            Host::Mac => &self.hosted(&job.repo)?.branch,
            Host::Linux => &self.whole(&job.repo)?.branch,
        })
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
            Err(Stays::Here(why)) if what.server.is_some() => Goes::Not(why.clone()),
            Err(Stays::Here(why) | Stays::Shut(why)) => Goes::Here(why.clone()),
            Err(lost @ Stays::Lost(_)) => Goes::Here(lost.to_string()),
        }
    }
}

/// Why a run stays.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Stays {
    /// It is one for this machine.
    #[error("{0}")]
    Here(String),
    /// Whoever adds it can mend this.
    #[error("{0}")]
    Amiss(String),
    /// Nobody can tell now; a later look may.
    #[error("{0}")]
    Shut(String),
    /// The other machine began it and gave no end; these are the last lines that it said. A later try may end.
    #[error("the other machine was lost before the end")]
    Lost(Vec<String>),
}

impl Refuses for Stays {}

impl Stays {
    fn here(why: impl Into<String>) -> Stays {
        Stays::Here(why.into())
    }

    /// That a job has no end of its own, and nothing is known of what it said.
    pub(crate) fn lost() -> Stays {
        Stays::Lost(Vec::new())
    }

    /// That git did not read a commit, for `error`.
    fn unread(error: impl fmt::Display) -> Stays {
        Stays::Here(format!("git does not read the commit: {error}"))
    }
}

/// What another machine is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// The repository.
    pub repo: Repo,
    /// The commit whose files it tests: a public one, or changes on such a one that no branch holds.
    pub commit: Sha,
    /// The [`main`](Shown::main) that GitHub shows to strangers, where the difference from a commit of its line, or of the
    /// commit's own, may go in place of all files.
    pub shown: Option<Sha>,
    /// The words of the command.
    pub command: Vec<String>,
    /// Which of GitHub's machines run it, once the commit is pushed to a branch of its own; none for the other machine.
    pub hosted: Option<Host>,
}

impl Job {
    /// Whether one call takes it along with `first`: both are on the same files.
    fn goes_with(&self, first: &Job) -> bool {
        (&self.repo, &self.commit, &self.shown)
            == (&first.repo, &first.commit, &first.shown)
    }

    /// The one that does all of `jobs`, which go together, in their order; none for no job.
    fn of_all(jobs: &[Job]) -> Option<Job> {
        let first = jobs.first()?;
        let command = match jobs {
            [_] => first.command.clone(),
            _ => {
                let commands = jobs.iter().map(|job| job.command.as_slice());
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
        let code = MacCode::of(&Git { clone, runner }, &self.commit)?;
        Ok(code.picked(&tests))
    }

    /// The files of `clone` in which it changes code that macOS alone compiles, which the other machine does not build.
    pub fn unbuilt(
        &self,
        clone: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<BTreeSet<String>, Stays> {
        MacCode::unbuilt(&Git { clone, runner }, &self.commit)
    }
}

/// Who can read the files of a run once they left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readers {
    /// Anybody: GitHub shows them.
    Anybody,
    /// The company's own machine alone.
    Machine,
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
pub struct Away<'a> {
    /// The settings.
    pub leaves: &'a Leaves,
    /// Where strangers read the repositories: [`GITHUB`].
    pub github: &'a str,
    /// The search before a push.
    pub search: &'a dyn Search,
    /// What runs git.
    pub runner: &'a dyn CommandRunner,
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
        let git = Git {
            clone: &what.clone,
            runner: self.runner,
        };
        let github = GitHub {
            address: self.github,
            runner: self.runner,
        };
        let hosted = match self
            .leaves
            .hosted(repo)
            .filter(|_| what.github != Some(Host::Linux))
        {
            Some(hosted) => hosted.picked(&git, tree, &what.command)?,
            None => None,
        };
        let trials = what.picked.as_ref().filter(|picked| picked.tries());
        let laid = trials
            .map(|trials| trials.laid(&git, tree, &self.leaves.pins))
            .transpose()?;
        let tree = laid.as_ref().unwrap_or(tree);
        let files = || {
            let shown = match look {
                Some(look) => look.came(),
                None => github.shown(&git, repo),
            }?;
            Ok(Files {
                own: git.beyond(commit, &shown.heads)?,
                git: &git,
                commit,
                tree,
                since,
                shown,
            })
        };
        let public = |files: Files<'_>| {
            let (goes, shows) = self.leaving(what, repo, &files, Readers::Anybody)?;
            if !shows && !what.public {
                return Err(Stays::here(
                    "GitHub does not show these files yet; `--public` lets everybody read them there while it runs",
                ));
            }
            Hosted::acts_as_main(&git, &files.shown.main, &goes)?;
            Ok(goes)
        };
        let at_github = |(host, commit)| Job {
            repo: repo.clone(),
            commit,
            shown: None,
            command: command.clone(),
            hosted: Some(host),
        };
        if what.github == Some(Host::Linux) {
            let goes = files().and_then(public)?;
            // A commit of its own: a request's checks stand on the one that GitHub shows.
            let commit = git.commit(&goes, &git.tree_of(&goes)?)?;
            return Ok(at_github((Host::Linux, commit)));
        }
        if let Some(tests) = hosted {
            let commit = files()
                .and_then(public)
                .and_then(|goes| Hosted::commit(&git, &goes, &tests))
                .map_err(|why| Hosted::held(&why))?;
            return Ok(at_github((Host::Mac, commit)));
        }
        let files = files()?;
        let readers = match what.public {
            true => Readers::Anybody,
            false => Readers::Machine,
        };
        let (goes, _) = self.leaving(what, repo, &files, readers)?;
        let builds_rust = what.command.first().is_some_and(|word| word == "cargo");
        let pinned = |commit| self.pinned(&git, commit, builds_rust);
        if pinned(&goes)? != pinned(&files.shown.main)? {
            return Err(Stays::here(
                "it names other packages or submodules than main, and the other machine holds those of main",
            ));
        }
        if builds_rust
            && let Some(Package { name, version, .. }) =
                Package::beyond(&git, &goes, &files.shown.main)?.first()
        {
            return Err(Stays::Here(format!(
                "it needs {name} {version}, and the other machine holds the packages of main"
            )));
        }
        if let Some(file) = git.filtered(&goes)? {
            return Err(Stays::Here(format!(
                "git writes {file} otherwise than it holds it, by a filter"
            )));
        }
        Away::for_mac(&git, &goes, &what.command)?;
        let (commit, command) = match &what.in_turn {
            Some(turn) => (git.commit(&goes, &turn.tree)?, turn.command(command)),
            None => {
                // What `command` has before the member's own words leads to their folder.
                let mut command = command;
                command.truncate(command.len() - what.command.len());
                let mut own = Nextest::instead(&git, &goes, what)?;
                Offers::asked_of(&mut own);
                command.extend(match trials {
                    Some(trials) => trials.command(own, what.folder.components().count()),
                    None => own,
                });
                (goes, command)
            }
        };
        Ok(Job {
            repo: repo.clone(),
            commit,
            // The files that a run in turn lays go whole.
            shown: what.in_turn.is_none().then_some(files.shown.main),
            command,
            hosted: None,
        })
    }

    /// The commit of `files` that may leave for `readers`, and whether GitHub shows it.
    fn leaving(
        &self,
        what: &What,
        repo: &Repo,
        files: &Files<'_>,
        readers: Readers,
    ) -> Result<(Sha, bool), Stays> {
        self.unseen(files)?;
        let public = files.public()?;
        if files.git.tree_of(&public)? == *files.tree {
            return Ok((public, true));
        }
        if !self.leaves.changes_of(repo) {
            return Err(Stays::Here(format!(
                "what {repo} holds no pushed commit of stays on this machine: git push"
            )));
        }
        if self.leaves.guarded.keeps(repo, &what.adder) {
            let whose = match &what.adder.role {
                Some(role) => format!("of the role {role}"),
                None => "of nobody whose role is known".to_owned(),
            };
            return Err(Stays::Here(format!(
                "changes {whose} in {repo} stay on this machine until they are pushed; `--server \"<why>\"` lets this run go"
            )));
        }
        Ok((self.changes(files, &public, readers)?, false))
    }

    /// Whether a test that `what` picks starts a sandbox, so that no run that a session holds can pass it.
    pub fn hosts(&self, what: &What) -> Result<bool, Stays> {
        let (Some(repo), Some(tree)) = (&what.repo, &what.tree) else {
            return Ok(false);
        };
        let Some(hosted) = self.leaves.hosted(repo) else {
            return Ok(false);
        };
        let git = Git {
            clone: &what.clone,
            runner: self.runner,
        };
        Ok(hosted.picked(&git, tree, &what.command)?.is_some())
    }

    /// The words that the other machine gets: `what`'s own, in its folder.
    fn command(&self, what: &What) -> Result<Vec<String>, Stays> {
        let command = &what.command;
        let browser = command.iter().any(|word| word == "playwright");
        let befores = [""].into_iter().chain(command.iter().map(String::as_str));
        if let Some((_, odd)) = befores
            .zip(command)
            .find(|(before, word)| !Word(word).goes(before, browser))
        {
            let why = format!("the other machine takes plain words alone, not {odd:?}");
            return Err(match odd.contains(' ') {
                true => Stays::Amiss(format!(
                    "{why}: write each word by itself, without quotes around them"
                )),
                false => Stays::Here(why),
            });
        }
        if !self
            .leaves
            .programs
            .iter()
            .any(|program| program.starts(command))
        {
            let asked: Vec<&str> = command.iter().take(3).map(String::as_str).collect();
            return Err(Stays::Here(format!(
                "text from another machine does not answer `{}`",
                asked.join(" ")
            )));
        }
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
        if !Word(&folder).plain() {
            return Err(Stays::Here(format!(
                "the other machine takes plain words alone, not the folder {folder:?}"
            )));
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

    /// The submodules of `commit` and its files that name packages, each as git holds it; but for a run that `builds_rust`
    /// those that cargo reads nothing of.
    fn pinned(
        &self,
        git: &Git<'_>,
        commit: &Sha,
        builds_rust: bool,
    ) -> Result<Vec<String>, Stays> {
        let entries = git.read(&["ls-tree", "-r", "-z", commit.as_str()])?;
        let named = |entry: &&str| {
            let file = entry.rsplit(['\t', '/']).next().unwrap_or_default();
            let is_read = !builds_rust || !Package::OF_NODE.contains(&file);
            entry.starts_with(SUBMODULE) || (is_read && self.leaves.pins.contains(file))
        };
        Ok(entries
            .split_terminator('\0')
            .filter(named)
            .map(str::to_owned)
            .collect())
    }

    /// Refuses what GitHub does not show and nobody released: a commit that no branch holds; the work of a hidden branch,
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
                    "GitHub does not show its commit, and no branch holds it: --mac unpublished for work on a finding \
                     that is not public yet, else git switch -c <branch>"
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
        let shares = |branches: &[&str]| -> Result<Option<String>, Stays> {
            let theirs = git.objects(branches, &files.shown.heads)?;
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
            known.extend(git.names(&[
                "ls-tree",
                "-r",
                "-z",
                "--name-only",
                commit.as_str(),
            ])?);
        }
        let left: Vec<String> = git
            .names(&["ls-tree", "-r", "-z", "--name-only", tree.as_str()])?
            .into_iter()
            .filter(|path| {
                path.split('/').any(|part| part == LEFT_BEHIND) && !known.contains(path)
            })
            .collect();
        let tree = git.without(tree, &left)?;
        let mut changed = git.changed(base, &tree)?;
        changed.retain(|change| change.mode != NO_FILE);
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
        let made = git.commit(base, &tree)?;
        match self.search.finds(git.clone, base, &made, readers) {
            Ok(None) => Ok(made),
            Ok(Some(found)) => {
                let found: Vec<&str> = found
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .collect();
                let found: String = found.join("; ").chars().take(300).collect();
                Err(Stays::Here(format!(
                    "the search before a push stops its changes: {found}"
                )))
            }
            Err(why) => Err(Stays::Shut(format!(
                "the search before a push did not run: {why}"
            ))),
        }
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

/// A word of a command, which no shell reads on its way.
struct Word<'w>(&'w str);

impl<'w> Word<'w> {
    /// Whether the other machine may read it behind `before`. In a command of browser tests a name of a test goes as one
    /// word, whatever it holds but a place on this machine.
    fn goes(&self, before: &str, browser: bool) -> bool {
        if browser && NAMING.contains(&before) {
            return self.names();
        }
        match self.0.split_once('=') {
            Some((option, name)) if browser && NAMING.contains(&option) => {
                Word(name).names()
            }
            _ => self.plain(),
        }
    }

    /// Whether it names no place on this machine, behind a sign or an option's letter either, and no shell reads it
    /// otherwise.
    fn plain(&self) -> bool {
        let word = self.0;
        let known = |c: char| c.is_ascii_alphanumeric() || "_:=.,/@+-".contains(c);
        let letter = word.starts_with('-') && !word.starts_with("--");
        !word.is_empty()
            && word.chars().all(known)
            && !word.contains("..")
            && !(letter && word.contains('/'))
            && self.before(&['/']).all(|before| {
                before.is_some_and(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
            })
    }

    /// Whether it is a name of tests, in one line, that holds no place on this machine.
    fn names(&self) -> bool {
        !self.0.is_empty()
            && self.0.chars().all(|c| matches!(c, ' '..='~'))
            && self.before(&['/', '~']).all(|before| {
                before.is_some_and(|c| c.is_ascii_alphanumeric() || "_.".contains(c))
            })
    }

    /// What stands before each of `signs` in it; none at its start.
    fn before(&self, signs: &'w [char]) -> impl Iterator<Item = Option<char>> + 'w {
        let word = self.0;
        word.match_indices(signs)
            .map(move |(at, _)| word[..at].chars().next_back())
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

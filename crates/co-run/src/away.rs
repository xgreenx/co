//! Which run may leave this machine: its files are those of a commit that a stranger reads at GitHub now, or such a
//! commit's with changes of text that the search before a push passes, and its command is one that text answers, in plain
//! words. The files go there with the words, so what nobody released yet stays.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::path::Path;

use co_core::{At, CommandRunner, Repo, Sha};
use serde::Deserialize;

use crate::entry::What;
use crate::lanes::{NamedTests, Program};

mod git;
mod macos;
mod seen;

use git::{Change, Git};
use macos::MacCode;
use seen::{GitHub, Shown};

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

/// The most bytes of a file that goes though git does not know it yet: a source has fewer, a dump or a recording more.
const NEW_BYTES: usize = 1024 * 1024;

/// `[leaves]` of `lanes.toml`: what may run on another machine, and what never leaves this one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leaves {
    /// The commands that text answers.
    pub(crate) programs: Vec<Program>,
    /// The repositories whose changes may go before they are pushed; of any other its pushed commits go alone.
    #[serde(default)]
    unpushed: BTreeSet<Repo>,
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
}

impl Leaves {
    /// Whether nobody outside may see `branch` yet.
    fn hides(&self, branch: &str) -> bool {
        let hidden = |part: &str| self.unseen.iter().any(|begins| part.starts_with(begins.as_str()));
        branch.split('/').any(hidden)
    }
}

/// Where a run would run, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goes {
    /// On the other machine.
    There {
        /// The files that go with it though git does not know them yet, from the clone's top.
        new: Vec<String>,
    },
    /// On this machine, for this reason.
    Here(String),
    /// On neither before whoever adds it mended this.
    Not(String),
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
}

impl Stays {
    fn here(why: impl Into<String>) -> Stays {
        Stays::Here(why.into())
    }
}

/// What another machine is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// The repository.
    pub repo: Repo,
    /// The commit whose files it tests: a public one, or changes on such a one that no branch holds.
    pub commit: Sha,
    /// The words of the command.
    pub command: Vec<String>,
    /// The files of that commit that the clone's git does not know yet.
    pub new: Vec<String>,
}

/// The search before a push, for what strangers may not read.
pub trait Search {
    /// What it finds in the changes of `commit` on `base`, in `clone`; none where it finds nothing. An error where it did
    /// not search.
    fn finds(&self, clone: &Path, base: &Sha, commit: &Sha) -> Result<Option<String>, String>;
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
    /// Where `what`, added at `since`, runs. A run for another machine alone never stays here: what keeps it there for good
    /// is its adder's to mend.
    pub fn goes(&self, what: &What, since: At) -> Goes {
        match self.job(what, since) {
            Ok(Job { new, .. }) => Goes::There { new },
            Err(Stays::Amiss(why)) => Goes::Not(why),
            Err(Stays::Here(why)) if what.server.is_some() => Goes::Not(why),
            Err(Stays::Here(why) | Stays::Shut(why)) => Goes::Here(why),
        }
    }

    /// The job of `what`, added at `since`; the reason where it stays.
    pub fn job(&self, what: &What, since: At) -> Result<Job, Stays> {
        if what.mac.is_some() {
            return Err(Stays::here("it is for this machine"));
        }
        if let Some(front) = what.front.as_ref().filter(|front| !self.leaves.front.contains(*front)) {
            return Err(Stays::Here(format!(
                "a run in front for its {front} needs this machine"
            )));
        }
        let command = self.command(what)?;
        let (Some(repo), Some(commit), Some(tree)) = (&what.repo, &what.commit, &what.tree) else {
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
        let shown = github.shown(&git, repo)?;
        let files = Files {
            own: git.beyond(commit, &shown.heads)?,
            git: &git,
            commit,
            tree,
            since,
            shown,
        };
        self.unseen(&files)?;
        let public = files.public()?;
        let (goes, new) = match git.tree_of(&public)? == *tree {
            true => (public, Vec::new()),
            false if !self.leaves.unpushed.contains(repo) => {
                return Err(Stays::Here(format!(
                    "what {repo} holds no pushed commit of stays on this machine: git push"
                )));
            }
            false => self.changes(&files, &public)?,
        };
        if self.pinned(&git, &goes)? != self.pinned(&git, &files.shown.main)? {
            return Err(Stays::here(
                "it names other packages or submodules than main, and the other machine holds those of main",
            ));
        }
        if let Some(file) = git.filtered(&goes)? {
            return Err(Stays::Here(format!(
                "git writes {file} otherwise than it holds it, by a filter"
            )));
        }
        Away::mac(&git, &goes, &what.command)?;
        Ok(Job {
            repo: repo.clone(),
            commit: goes,
            command,
            new,
        })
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
                true => Stays::Amiss(format!("{why}: write each word by itself, without quotes around them")),
                false => Stays::Here(why),
            });
        }
        if !self.leaves.programs.iter().any(|program| program.starts(command)) {
            let asked: Vec<&str> = command.iter().take(3).map(String::as_str).collect();
            return Err(Stays::Here(format!(
                "text from another machine does not answer `{}`",
                asked.join(" ")
            )));
        }
        let threads = self.leaves.threads;
        if browser
            && Word::workers(command).any(|asked| asked.parse().map_or(true, |asked: usize| asked > threads.get()))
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

    /// Refuses a change of code that macOS alone compiles, for a command that would compile it, and tests that macOS alone
    /// runs, picked by their names.
    fn mac(git: &Git<'_>, commit: &Sha, command: &[String]) -> Result<(), Stays> {
        if let [program, verb, ..] = command
            && program == "cargo"
            && ["check", "clippy"].contains(&verb.as_str())
            && let Some(file) = MacCode::unbuilt(git, commit)?.first()
        {
            return Err(Stays::Here(format!(
                "it checks a change in {file} of code for macOS alone"
            )));
        }
        let Some(tests) = NamedTests::of(command).filter(|tests| !tests.names.is_empty()) else {
            return Ok(());
        };
        let code = MacCode::of(git, commit)?;
        match tests.names.iter().find(|name| code.runs(&tests.suites, name)) {
            Some(name) => Err(Stays::Here(format!("`{name}` picks tests for macOS alone"))),
            None => Ok(()),
        }
    }

    /// The submodules of `commit` and its files that name packages, each as git holds it.
    fn pinned(&self, git: &Git<'_>, commit: &Sha) -> Result<Vec<String>, Stays> {
        let entries = git.read(&["ls-tree", "-r", "-z", commit.as_str()])?;
        let named = |entry: &&str| {
            let file = entry.rsplit(['\t', '/']).next().unwrap_or_default();
            entry.starts_with(SUBMODULE) || self.leaves.pins.contains(file)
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
            git, commit, tree, own, ..
        } = files;
        let branches = ["refs/heads", "refs/remotes"];
        if own.contains(commit) {
            let holding = git.read(&["for-each-ref", "--contains", commit.as_str(), branches[0], branches[1]])?;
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
            return Err(Stays::Here(format!("nobody outside may see the branch {branch} yet")));
        }
        let refs = git.read(&["for-each-ref", "--format=%(refname)", branches[0], branches[1]])?;
        let hidden: Vec<&str> = refs.lines().filter(|branch| self.leaves.hides(branch)).collect();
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
    /// over it, and the files among them that git does not know. Where the clone stands on another commit than the run's by
    /// now, the run's says too what git knows.
    ///
    /// A new file goes from below a folder that git knows, up to [`NEW_BYTES`]. At the clone's top, or in a folder of its
    /// own there, it may be a note of somebody's.
    fn changes(&self, files: &Files<'_>, base: &Sha) -> Result<(Sha, Vec<String>), Stays> {
        let Files { git, commit, tree, .. } = files;
        let mut known = git.names(&["ls-files", "-z"])?;
        if git.sha("HEAD")? != **commit {
            known.extend(git.names(&["ls-tree", "-r", "-z", "--name-only", commit.as_str()])?);
        }
        let left: Vec<String> = git
            .names(&["ls-tree", "-r", "-z", "--name-only", tree.as_str()])?
            .into_iter()
            .filter(|path| path.split('/').any(|part| part == LEFT_BEHIND) && !known.contains(path))
            .collect();
        let tree = git.without(tree, &left)?;
        let mut changed = git.changed(base, &tree)?;
        changed.retain(|change| change.mode != NO_FILE);
        let top = |path: &str| path.split_once('/').map(|(top, _)| top.to_owned());
        let tops: BTreeSet<String> = known.iter().filter_map(|path| top(path)).collect();
        let is_new = |change: &&Change| !known.contains(&change.path);
        let apart = |change: &&Change| top(&change.path).is_none_or(|top| !tops.contains(&top));
        if let Some(Change { path, .. }) = changed.iter().filter(is_new).find(apart) {
            return Err(Stays::Amiss(format!("git does not know {path}: git add")));
        }
        let unread = |change: &Change| {
            let path = &change.path;
            Stays::Here(format!(
                "it changes {path}, which the search before a push does not read"
            ))
        };
        if let Some(change) = changed.iter().find(|change| !TEXT.contains(&change.mode.as_str())) {
            return Err(unread(change));
        }
        let held = git.held(changed.iter().map(|change| change.blob.as_str()))?;
        let is_text = |held: &[u8]| !held.contains(&0) && std::str::from_utf8(held).is_ok();
        if let Some((change, _)) = changed.iter().zip(&held).find(|(_, held)| !is_text(held)) {
            return Err(unread(change));
        }
        let large = |(change, held): &(&Change, &Vec<u8>)| is_new(change) && held.len() > NEW_BYTES;
        if let Some((Change { path, .. }, _)) = changed.iter().zip(&held).find(large) {
            return Err(Stays::Amiss(format!(
                "git does not know {path}, which is larger than a source: git add"
            )));
        }
        let new = changed
            .iter()
            .filter(is_new)
            .map(|change| change.path.clone())
            .collect();
        let made = git.commit(base, &tree)?;
        match self.search.finds(git.clone, base, &made) {
            Ok(None) => Ok((made, new)),
            Ok(Some(found)) => {
                let found: Vec<&str> = found.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
                let found: String = found.join("; ").chars().take(300).collect();
                Err(Stays::Here(format!(
                    "the search before a push stops its changes: {found}"
                )))
            }
            Err(why) => Err(Stays::Shut(format!("the search before a push did not run: {why}"))),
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
            let changed = ["diff-tree", "-r", "--name-only", held.as_str(), self.tree.as_str()];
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
            Some((option, name)) if browser && NAMING.contains(&option) => Word(name).names(),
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
            && self
                .before(&['/'])
                .all(|before| before.is_some_and(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)))
    }

    /// Whether it is a name of tests, in one line, that holds no place on this machine.
    fn names(&self) -> bool {
        !self.0.is_empty()
            && self.0.chars().all(|c| matches!(c, ' '..='~'))
            && self
                .before(&['/', '~'])
                .all(|before| before.is_some_and(|c| c.is_ascii_alphanumeric() || "_.".contains(c)))
    }

    /// What stands before each of `signs` in it; none at its start.
    fn before(&self, signs: &'w [char]) -> impl Iterator<Item = Option<char>> + 'w {
        let word = self.0;
        word.match_indices(signs)
            .map(move |(at, _)| word[..at].chars().next_back())
    }

    /// How many workers `command` asks for, each time it says so.
    fn workers(command: &[String]) -> impl Iterator<Item = &str> {
        let number = |word: &str| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit());
        command.iter().enumerate().filter_map(move |(at, word)| {
            let asked = match word.as_str() {
                "--workers" | "-j" => command.get(at + 1)?.as_str(),
                word => word.strip_prefix("--workers=").or_else(|| word.strip_prefix("-j"))?,
            };
            number(asked).then_some(asked)
        })
    }
}

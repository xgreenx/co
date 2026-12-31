//! The change a seat reviews, read from a member's clone holding both heads: a commit named in full, where the head
//! left its base, and the tree diff `co pr diff` prints and whose size caps a since-read.

use std::{
    collections::{
        BTreeSet,
        HashSet,
    },
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_callers::Files;
use co_core::{
    Ancestry,
    At,
    Command,
    CommandRunner,
    Done,
    Env,
    Fork,
    GitDir,
    Holds,
    Refuses,
    Repo,
    RoleKey,
    RunError,
    Sha,
    System,
};
use co_github::{
    GitHub,
    GitHubError,
    Merging,
    PullRequest,
    Source,
};
use co_store::called::called;
use jiff::Timestamp;
use tempfile::TempDir;
use thiserror::Error;

/// A git in the clone that runs this long is hung.
const DEADLINE: Duration = Duration::from_secs(600);
/// Every file's text with whole hunks, no external diff or text conversion.
const DIFF: [&str; 9] = [
    "diff",
    "--text",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--no-relative",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--full-index",
];
/// What git takes for the first line of a function, by the ending of a file, where each changed one is shown whole. Any other
/// file has a line at a time in place of functions.
const LANGUAGES: &str = "\
* diff=line
*.rs diff=crate
*.go diff=golang
*.py diff=python
*.sh diff=bash
*.ts diff=script
*.tsx diff=script
*.js diff=script
*.mjs diff=script
*.sol diff=contract
";
/// The first lines of the languages that git does not know, or by which it shows all that stands before a file's first
/// function where one import changed.
const FIRST_LINES: [&str; 8] = [
    "-c",
    "diff.line.xfuncname=^.",
    "-c",
    "diff.crate.xfuncname=^((pub(\\([^)]*\\))?[ \t]+)?(use|mod|const|static|type|extern)[ \t].*)$\n\
     ^[ \t]*((pub(\\([^)]*\\))?[ \t]+)?((async|const|unsafe|extern([ \t]+\"[^\"]+\")?)[ \t]+)*(fn|struct|enum|union|mod|trait|impl|macro_rules!)[< \t].*)$",
    "-c",
    "diff.script.xfuncname=!^[ \t]*(if|for|while|switch|catch|return|else|await)[^A-Za-z]\n\
     ^[ \t]*((import|export|default|async|function|class|interface|enum|namespace)[ \t].*)$\n\
     ^[ \t]*((export[ \t]+)?const[ \t].*(=>|function).*)$\n\
     ^[ \t]+((static|async|get|set|private|public|protected|readonly|override)[ \t]+)*([A-Za-z_$#][A-Za-z0-9_$]*[ \t]*\\(.*\\{)$",
    "-c",
    "diff.contract.xfuncname=^[ \t]*((import|function|modifier|constructor|fallback|receive|contract|library|interface|struct|enum|event|error)[ \t(].*)$",
];

/// How much a patch shows around what changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Around {
    /// Three lines.
    #[default]
    Lines,
    /// The whole function.
    Function,
}

/// Pathspec switches git reads from the environment: `GIT_GLOB_PATHSPECS` or `GIT_ICASE_PATHSPECS` makes
/// `--literal-pathspecs` exit 128.
const PATHSPEC_SWITCHES: [&str; 4] = [
    "GIT_GLOB_PATHSPECS",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_ICASE_PATHSPECS",
    "GIT_LITERAL_PATHSPECS",
];

/// Why the clone gives no answer.
#[derive(Debug, Error)]
pub enum ChangeError {
    /// Git told no time of a commit.
    #[error("git tells no time of {commit}: {source}")]
    Time {
        /// The commit as named.
        commit: String,
        /// Why it reads as none.
        source: jiff::Error,
    },
    /// The clone lacks a commit.
    #[error("{} has no commit {commit}: fetch it first", .clone.display())]
    Missing {
        /// The clone.
        clone: PathBuf,
        /// The commit as named.
        commit: String,
    },
    /// The two commits share no history the clone holds.
    #[error("{} finds no merge base of {base} and {head}: fetch both", .clone.display())]
    NoMergeBase {
        /// The clone.
        clone: PathBuf,
        /// The base commit.
        base: String,
        /// The head commit.
        head: String,
    },
    /// A git that exited with an error, with what it printed.
    #[error("git in {} failed: {stderr}", .clone.display())]
    Failed {
        /// The clone.
        clone: PathBuf,
        /// Its standard error, trimmed.
        stderr: String,
    },
    /// A git that failed or ran past its deadline.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The commits did not come from GitHub.
    #[error(transparent)]
    Fetch(#[from] GitHubError),
    /// The folder the diff's repository is made in.
    #[error("the diff's repository cannot be made: {0}")]
    Temp(#[from] io::Error),
}

/// Why a since-read cannot be measured.
#[derive(Debug, Error)]
pub enum SinceError {
    /// A commit that the reviewer's last verdict read is not among those at hand.
    #[error("the commits at hand lack {0}, which that verdict read")]
    Lacking(String),
    /// The PR's head does not descend from the reviewer's last head.
    #[error("{since}, the head of your last {} verdict, is no ancestor of {head}: read the whole change", called(.role.as_str()))]
    Unrelated {
        /// The reviewer's role.
        role: RoleKey,
        /// The head of its last typed verdict.
        since: Sha,
        /// The PR's head.
        head: Sha,
    },
    /// The PR's base does not hold the one the reviewer's last verdict was given on.
    #[error("the base of your last {} verdict is not in the PR's base {base_sha}: read the whole change", called(.role.as_str()))]
    OtherBase {
        /// The reviewer's role.
        role: RoleKey,
        /// The commit of the base branch GitHub last compared the PR with.
        base_sha: Sha,
    },
    /// The PR's base took in commits that the head of the reviewer's last verdict holds: beside it now, that head changes
    /// other lines.
    #[error("the PR's base {base_sha} took in commits of the head of your last {} verdict: read the whole change", called(.role.as_str()))]
    MovedBase {
        /// The reviewer's role.
        role: RoleKey,
        /// The commit of the base branch GitHub last compared the PR with.
        base_sha: Sha,
    },
    /// A git that failed or ran past its deadline.
    #[error(transparent)]
    Change(ChangeError),
}

impl Refuses for ChangeError {}

/// The fetch that brings commits of a repository into the clone, whatever that is a clone of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetch {
    clone: PathBuf,
    repo: Repo,
    commits: Vec<String>,
}

impl fmt::Display for Fetch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`git -C {} fetch https://github.com/{}.git {}`",
            self.clone.display(),
            self.repo,
            self.commits.join(" ")
        )
    }
}

/// A reviewer's read of a PR since the head of its own last typed verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SinceRead<'a> {
    /// The reviewer's role.
    pub role: &'a RoleKey,
    /// The head of its last typed verdict.
    pub since: &'a Sha,
    /// The PR's head now.
    pub head: &'a Sha,
    /// The commit of the base branch GitHub last compared the PR with, read with the head; it can lag behind the tip.
    pub base_sha: &'a Sha,
    /// The base tip the last typed verdict was given on; none where it names none.
    pub read_on: Option<&'a Sha>,
}

impl SinceError {
    /// `why` as a since-read's refusal.
    fn of(why: ChangeError) -> SinceError {
        match why {
            ChangeError::Missing { commit, .. } => SinceError::Lacking(commit),
            ChangeError::NoMergeBase { base, head, .. } => {
                SinceError::Lacking(format!("the commit where {base} and {head} part"))
            }
            other => SinceError::Change(other),
        }
    }
}

/// The change a since-read reads: from the reviewer's last head, or, where the PR merged its base since, from what git
/// makes of that head and the merged base by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The base's commit the step leaves out; none where it starts at the reviewer's last head.
    pub merged: Option<String>,
    /// The paths it changes, as [`Checkout::files`] lists them.
    pub files: Vec<String>,
    /// Those of them whose text [`Step::diff`] leaves out.
    pub generated: Vec<Generated>,
    /// Its tree diff.
    pub diff: Vec<u8>,
}

/// A changed file that a program wrote, as the default branch marks it: a reader sees its name and size alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Generated {
    /// Its path.
    pub path: String,
    /// Its size after the change; none where the change deletes it.
    pub bytes: Option<u64>,
}

impl fmt::Display for Generated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.bytes {
            Some(bytes) => write!(f, "{}, {bytes} bytes", self.path),
            None => write!(f, "{}, deleted", self.path),
        }
    }
}

impl Generated {
    /// The lines that name `files` in place of their text; none where there are none.
    pub(crate) fn told(files: &[Generated]) -> Vec<String> {
        if files.is_empty() {
            return Vec::new();
        }
        [
            "generated, by .gitattributes of the default branch; their text is left out:"
                .to_owned(),
        ]
        .into_iter()
        .chain(files.iter().map(Generated::to_string))
        .collect()
    }
}

/// A tree diff, and the files whose text it leaves out.
pub(crate) struct Patch {
    pub(crate) generated: Vec<Generated>,
    pub(crate) diff: Vec<u8>,
}

impl Step {
    /// The line that says what it leaves out, where it does; `base` is the base's name.
    pub(crate) fn left_out(&self, base: &str) -> Option<String> {
        let merged = self.merged.as_ref()?;
        Some(format!(
            "merged since: {merged} of {base}; shown is only what differs from git's own merge"
        ))
    }
}

/// What the since-read cap compares: the read's step and the size of the PR's whole patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measure {
    /// The change the read reads.
    pub step: Step,
    /// The bytes of the tree diff from where the PR's head left its base to that head, without generated files.
    pub whole: usize,
    /// The step as its reader sees it, where that is more than its lines.
    pub shown: Option<Step>,
}

/// A change of more generated files than this shows them all: git takes each that it leaves out as an argument.
const MOST_LEFT_OUT: usize = 1000;

/// How many commits a fetch beside a clone is told of.
const LENT: &str = "--count=64";

/// A member's clone of a PR's repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    path: PathBuf,
    /// The commit whose `.gitattributes` say which files are generated; without one, none is.
    marks: Option<Sha>,
    /// How much its patches show around what changed.
    around: Around,
}

impl Checkout {
    /// The clone at `path`.
    pub fn at(path: impl Into<PathBuf>) -> Checkout {
        Checkout {
            path: path.into(),
            marks: None,
            around: Around::default(),
        }
    }

    /// The clone, with the files that `marks`, a commit of the default branch, calls generated left out of each diff.
    pub fn marked(self, marks: Option<Sha>) -> Checkout {
        Checkout { marks, ..self }
    }

    /// The clone, with each changed function whole in what it shows.
    pub fn by_function(self) -> Checkout {
        Checkout {
            around: Around::Function,
            ..self
        }
    }

    /// The clone for a request into the branch `base` of `repo`, which GitHub compared with `tip`: `tip` marks the
    /// generated files where `base` is the default branch. Any other branch marks none, since the request's author may
    /// have written it.
    pub fn marked_for(
        self,
        github: &impl GitHub,
        repo: &Repo,
        (base, tip): (&str, Option<&Sha>),
    ) -> Checkout {
        let marks = tip.filter(|_| match github.repo_default_branch(repo) {
            Ok(trunk) => trunk == base,
            Err(error) => {
                tracing::warn!(%repo, %error, "generated files are shown: the default branch is not known");
                false
            }
        });
        self.marked(marks.cloned())
    }

    /// The clone's folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every path that `start..head` changes, renames as a deletion and an addition, whatever the clone's settings or a
    /// `.gitmodules` leave out of a diff.
    pub fn files(&self, start: &str, head: &str) -> Result<Vec<String>, ChangeError> {
        self.changed(&[], start, head)
    }

    /// Those of them that `start` holds.
    pub(crate) fn files_before(
        &self,
        start: &str,
        head: &str,
    ) -> Result<Vec<String>, ChangeError> {
        self.changed(&["--diff-filter=a"], start, head)
    }

    /// The paths that `start..head` changes, of those that `filter` leaves.
    fn changed(
        &self,
        filter: &[&str],
        start: &str,
        head: &str,
    ) -> Result<Vec<String>, ChangeError> {
        let all = [
            "diff-tree",
            "-r",
            "-z",
            "--name-only",
            "--no-renames",
            "--ignore-submodules=none",
        ];
        let args = [&all[..], filter, &[start, head]].concat();
        let done = self.git(&args, Env::current().real().for_repo())?;
        if !done.succeeded() {
            return Err(ChangeError::Failed {
                clone: self.path.clone(),
                stderr: done.said(),
            });
        }
        let listed = String::from_utf8_lossy(&done.stdout);
        Ok(listed.split_terminator('\0').map(str::to_owned).collect())
    }

    /// `files` as a reader sees them, one a line; a name that would break its line stands in quotes.
    pub(crate) fn listed(files: &[String]) -> String {
        let lines = files
            .iter()
            .map(|path| match path.contains(char::is_control) {
                true => format!("{path:?}\n"),
                false => format!("{path}\n"),
            });
        lines.collect()
    }

    /// The fetch that brings `commits` of `repo` here.
    pub fn fetch<'c>(
        &self,
        repo: &Repo,
        commits: impl IntoIterator<Item = &'c str>,
    ) -> Fetch {
        Fetch {
            clone: self.path.clone(),
            repo: repo.clone(),
            commits: commits.into_iter().map(str::to_owned).collect(),
        }
    }

    /// The full sha `commit` names; refused when the clone lacks it.
    pub fn resolve(&self, commit: &str) -> Result<String, ChangeError> {
        let named = format!("{commit}^{{commit}}");
        let done = self.git(
            &["rev-parse", "--verify", "--end-of-options", &named],
            Env::current().real().for_repo(),
        )?;
        if !done.succeeded() {
            return Err(ChangeError::Missing {
                clone: self.path.clone(),
                commit: commit.to_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
    }

    /// The tree of files that `commit` holds.
    pub(crate) fn tree(&self, commit: &str) -> Result<String, ChangeError> {
        let named = format!("{commit}^{{tree}}");
        let env = Env::current().real().for_repo();
        let done =
            self.git(&["rev-parse", "--verify", "--end-of-options", &named], env)?;
        Ok(String::from_utf8_lossy(&done.checked()?.stdout)
            .trim()
            .to_owned())
    }

    /// When `commit` was made.
    pub(crate) fn committed(&self, commit: &str) -> Result<At, ChangeError> {
        let env = Env::current().real().for_repo();
        let args = ["log", "-1", "--format=%cI", "--end-of-options", commit];
        let done = self.git(&args, env)?.checked()?;
        let said = String::from_utf8_lossy(&done.stdout);
        let made: Timestamp =
            said.trim().parse().map_err(|source| ChangeError::Time {
                commit: commit.to_owned(),
                source,
            })?;
        Ok(At::from(made))
    }

    /// The newest commits up to `commit` that changed one of `paths`, newest first, merges aside, each with those of them that
    /// it changed.
    pub(crate) fn changed_by(
        &self,
        commit: &str,
        paths: &[&str],
    ) -> Result<Vec<(String, Vec<String>)>, ChangeError> {
        let before = [
            "--literal-pathspecs",
            "-c",
            "core.quotePath=false",
            "log",
            "--no-merges",
            "--max-count=400",
            "--date=short",
            "--format=%x01%h %ad %s",
            "--name-only",
            commit,
            "--",
        ];
        let args = [&before[..], paths].concat();
        let done = self.git(&args, Env::current().real().for_repo())?;
        let said = String::from_utf8_lossy(&done.checked()?.stdout).into_owned();
        let commits = said.split('\u{1}').skip(1).filter_map(|told| {
            let (commit, changed) = told.split_once('\n')?;
            let changed = changed.lines().filter(|line| !line.is_empty());
            Some((commit.to_owned(), changed.map(str::to_owned).collect()))
        });
        Ok(commits.collect())
    }

    /// Where `head` left `base`'s branch, as GitHub diffs a PR: a base tip ahead of it shows none of its own commits.
    pub fn merge_base(&self, base: &str, head: &str) -> Result<String, ChangeError> {
        match self.fork(base, head)? {
            Fork::At(commit) => Ok(commit),
            Fork::Apart | Fork::NotHere => Err(ChangeError::NoMergeBase {
                clone: self.path.clone(),
                base: base.to_owned(),
                head: head.to_owned(),
            }),
        }
    }

    /// Whether `older` is an ancestor of `newer`; a commit the clone lacks is none.
    pub fn ancestor(&self, older: &str, newer: &str) -> Result<bool, ChangeError> {
        Ok(self.holds(newer, older)? == Holds::Yes)
    }

    /// Whether a file of `commit` holds the last word of the path `name`, such as a test's.
    pub(crate) fn has_word(&self, commit: &str, name: &str) -> Result<bool, ChangeError> {
        let word = name.rsplit("::").next().unwrap_or(name);
        let args = ["grep", "-qwF", "-e", word, commit, "--"];
        let done = self.git(&args, Env::current().real().for_repo())?;
        // Nothing found is no failure, and git writes nothing then.
        if done.code == Some(1) && done.stderr.is_empty() {
            return Ok(false);
        }
        done.checked()?;
        Ok(true)
    }

    /// What `pr` changed from `since` to its head, without what it only merged from its base, for a reviewer that read the
    /// change up to there.
    pub fn since(&self, since: &Sha, pr: &PullRequest) -> Result<String, ChangeError> {
        let head = pr.head_sha.as_str();
        let start = match &pr.base_sha {
            Some(tip) => self.merge_base(tip.as_str(), head)?,
            None => since.to_string(),
        };
        let step = self.step(since.as_str(), &start, head)?;
        let merged = step
            .left_out(&pr.base)
            .map(|line| format!("{line}\n"))
            .unwrap_or_default();
        let generated: String = Generated::told(&step.generated)
            .into_iter()
            .map(|line| format!("{line}\n"))
            .collect();
        let diff = String::from_utf8_lossy(&step.diff);
        Ok(format!(
            "since: {since}\nhead: {head}\n{merged}files:\n{}{generated}\n{diff}\n",
            Checkout::listed(&step.files)
        ))
    }

    /// `base..head` at its real paths, from a [`Borrowed`] repository, so every member measures one size.
    pub fn tree_diff(&self, base: &str, head: &str) -> Result<Vec<u8>, ChangeError> {
        Ok(self
            .patch(&[self.resolve(base)?, self.resolve(head)?])?
            .diff)
    }

    /// The patch between two commits as [`Checkout::resolve`] names them.
    pub(crate) fn patch(&self, commits: &[String; 2]) -> Result<Patch, ChangeError> {
        self.bring(&commits[0], &commits[1])?.checked()?;
        self.over(&self.borrowed()?).copy_patch(commits)
    }

    /// `borrowed` read as this clone is.
    fn over(&self, borrowed: &Borrowed) -> Checkout {
        Checkout {
            path: borrowed.path(),
            ..self.clone()
        }
    }

    /// Whether it holds each of `commits`, asked once for all.
    pub fn holds_all(&self, commits: &[&Sha]) -> bool {
        let named: Vec<String> = commits
            .iter()
            .map(|commit| format!("{commit}^{{commit}}"))
            .collect();
        let args: Vec<&str> = ["rev-parse"]
            .into_iter()
            .chain(named.iter().map(String::as_str))
            .collect();
        let done = self.git(&args, Env::current().real().for_repo());
        done.is_ok_and(|done| done.succeeded())
    }

    /// The caller's environment without the switches that change how git reads a path.
    fn literal() -> Env {
        let mut env = Env::current().real().for_repo();
        env.0
            .retain(|name, _| !PATHSPEC_SWITCHES.iter().any(|switch| name == switch));
        env
    }

    /// Reads the files that differ between two commits: a partial clone fetches their blobs from its own remote, and a
    /// [`Borrowed`] repository has none.
    fn bring(&self, from: &str, to: &str) -> Result<Done, RunError> {
        let numstat = [
            "diff",
            "--text",
            "--no-ext-diff",
            "--no-textconv",
            "--numstat",
            from,
            to,
        ];
        self.git(&numstat, Checkout::literal())
    }

    /// The changed lines alone of each of `paths` that differs between the commits `from` and `to`. A file that git takes for
    /// a binary one has its lines too, and a submodule its commits, whatever the settings or a `.gitmodules` say.
    pub(crate) fn lines_between(
        &self,
        from: &Sha,
        to: &Sha,
        paths: &BTreeSet<&str>,
    ) -> Result<String, ChangeError> {
        let fixed = [
            "--no-replace-objects",
            "-c",
            "core.quotePath=false",
            "--literal-pathspecs",
            "diff-tree",
            "-r",
            "-p",
            "-U0",
            "--inter-hunk-context=0",
            "--ignore-submodules=none",
            "--submodule=short",
            "--text",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            from.as_str(),
            to.as_str(),
            "--",
        ];
        let args: Vec<&str> = fixed.into_iter().chain(paths.iter().copied()).collect();
        let patch = self.plain(&args, Vec::new())?;
        Ok(String::from_utf8_lossy(&patch).into_owned())
    }

    /// Whether it is a clone of `repo`, by its origin.
    fn is_of(&self, repo: &Repo) -> bool {
        let origin = GitDir::of(&self.path).and_then(|git| git.github_origin());
        origin.as_ref() == Some(repo)
    }

    /// A bare repository that borrows this clone's objects.
    fn borrowed(&self) -> Result<Borrowed, ChangeError> {
        let env = Checkout::literal();
        let args = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ];
        let objects =
            String::from_utf8_lossy(&self.git(&args, env.clone())?.checked()?.stdout)
                .trim()
                .to_owned();
        let format = self
            .git(&["rev-parse", "--show-object-format"], env)?
            .checked()?;
        let format = format!(
            "--object-format={}",
            String::from_utf8_lossy(&format.stdout).trim()
        );
        let borrowed = Borrowed::empty(&[&format])?;
        let info = borrowed.path().join("objects/info");
        fs::create_dir_all(&info)?;
        fs::write(info.join("alternates"), format!("{objects}\n"))?;
        Ok(borrowed)
    }

    /// A repository over this one into which `source` brought `commits` of `repo`.
    fn beside(
        &self,
        source: &Source,
        repo: &Repo,
        commits: &[&Sha],
    ) -> Result<Borrowed, ChangeError> {
        let borrowed = self.borrowed()?;
        if let Err(error) = self.lend(&borrowed) {
            tracing::warn!(%error, "a fetch brings the whole history again");
        }
        source.bring(repo, commits, &borrowed.path())?;
        Ok(borrowed)
    }

    /// Names its newest commits in `borrowed`, so that a fetch there brings only what they lack: git is kept from asking
    /// the lender itself, whose settings could name a program for that. A shallow one names none, since what stands before
    /// its commits is missing.
    fn lend(&self, borrowed: &Borrowed) -> Result<(), ChangeError> {
        let shallow = self.git(
            &["rev-parse", "--is-shallow-repository"],
            Checkout::literal(),
        )?;
        if shallow.checked()?.stdout.trim_ascii() != b"false" {
            return Ok(());
        }
        let newest = [
            "for-each-ref",
            "--sort=-committerdate",
            LENT,
            "--format=create refs/lent/%(objectname) %(objectname)",
            "refs/heads",
            "refs/remotes",
        ];
        let named = self.git(&newest, Checkout::literal())?.checked()?.stdout;
        // Two branches may stand at one commit.
        let named: BTreeSet<&[u8]> =
            named.split_inclusive(|byte| *byte == b'\n').collect();
        let named: Vec<u8> = named.into_iter().flatten().copied().collect();
        let path = borrowed.path();
        let update = Command::git(["update-ref", "--stdin"], DEADLINE)
            .cwd(&path)
            .env(unconfigured())
            .input(named);
        System::default().run(&update)?.checked()?;
        Ok(())
    }

    /// The change from `since` to `head`. `start` is the base's commit `head` holds: where `since` lacks it, the step
    /// starts from the tree git merges the two into, so it shows what the PR changed and each place it merged
    /// otherwise. A conflict, or a merge git cannot make, leaves the step whole.
    fn step(&self, since: &str, start: &str, head: &str) -> Result<Step, ChangeError> {
        if !self.ancestor(start, since)? {
            let borrowed = self.borrowed()?;
            if let Some(tree) = self.merged(&borrowed, since, start)?
                && self.bring(start, head)?.succeeded()
                && self.bring(since, head)?.succeeded()
            {
                let repo = self.over(&borrowed);
                let files = repo.files(&tree, head)?;
                let Patch { generated, diff } =
                    repo.copy_patch(&[tree, head.to_owned()])?;
                return Ok(Step {
                    merged: Some(start.to_owned()),
                    files,
                    generated,
                    diff,
                });
            }
        }
        let Patch { generated, diff } =
            self.patch(&[self.resolve(since)?, self.resolve(head)?])?;
        Ok(Step {
            merged: None,
            files: self.files(since, head)?,
            generated,
            diff,
        })
    }

    /// The tree git merges `ours` and `theirs` into, written to `borrowed`; none on a conflict or where git fails.
    fn merged(
        &self,
        borrowed: &Borrowed,
        ours: &str,
        theirs: &str,
    ) -> Result<Option<String>, ChangeError> {
        let fork = match self.merge_base(ours, theirs) {
            Ok(fork) => fork,
            Err(ChangeError::NoMergeBase { .. }) => return Ok(None),
            Err(failed) => return Err(failed),
        };
        for side in [ours, theirs] {
            if !self.bring(&fork, side)?.succeeded() {
                return Ok(None);
            }
        }
        match Merging::of(&borrowed.path(), ours, theirs) {
            Ok(Merging::Clean(tree)) => Ok(Some(tree)),
            Ok(Merging::Conflicts { .. }) => Ok(None),
            Err(error) => {
                tracing::warn!(%error, "a step is shown whole: git did not merge its base");
                Ok(None)
            }
        }
    }

    /// The read's step and the PR's whole patch, from this clone's git objects; refused where it lacks a commit or
    /// the PR's head does not descend from the reviewer's last one.
    pub fn measure(&self, read: &SinceRead) -> Result<Measure, SinceError> {
        for commit in [read.since, read.head] {
            self.resolve(commit.as_str()).map_err(SinceError::of)?;
        }
        let tip = self
            .resolve(read.base_sha.as_str())
            .map_err(SinceError::of)?;
        let start = self
            .merge_base(&tip, read.head.as_str())
            .map_err(SinceError::of)?;
        if !self
            .ancestor(read.since.as_str(), read.head.as_str())
            .map_err(SinceError::Change)?
        {
            return Err(SinceError::Unrelated {
                role: read.role.clone(),
                since: read.since.clone(),
                head: read.head.clone(),
            });
        }
        let other = || SinceError::OtherBase {
            role: read.role.clone(),
            base_sha: read.base_sha.clone(),
        };
        let read_on = read.read_on.ok_or_else(other)?;
        let read_on = self.resolve(read_on.as_str()).map_err(SinceError::of)?;
        if !self.ancestor(&read_on, &tip).map_err(SinceError::Change)? {
            return Err(other());
        }
        // Where the base took in what the head read then holds, the step shows none of what the change does to that.
        let left = |base: &str| self.merge_base(base, read.since.as_str());
        let (then, now) = (left(&read_on), left(&tip));
        if then.map_err(SinceError::of)? != now.map_err(SinceError::of)? {
            return Err(SinceError::MovedBase {
                role: read.role.clone(),
                base_sha: read.base_sha.clone(),
            });
        }
        // The share of a step is told by its lines, however much is shown around them.
        let lines = Checkout {
            around: Around::Lines,
            ..self.clone()
        };
        let ends = (read.since.as_str(), read.head.as_str());
        let step = lines
            .step(ends.0, &start, ends.1)
            .map_err(SinceError::Change)?;
        let whole = lines
            .tree_diff(&start, read.head.as_str())
            .map_err(SinceError::Change)?
            .len();
        let shown = match self.around {
            Around::Lines => None,
            Around::Function => {
                let shown = self.step(ends.0, &start, ends.1);
                Some(shown.map_err(SinceError::Change)?)
            }
        };
        Ok(Measure { step, whole, shown })
    }

    /// [`DIFF`] of `revs` here without the text of generated files.
    fn copy_patch(&self, revs: &[String; 2]) -> Result<Patch, ChangeError> {
        let generated = match &self.marks {
            Some(marks) => self.generated(marks, revs)?,
            None => Vec::new(),
        };
        let left_out: Vec<String> = generated
            .iter()
            .map(|file| format!(":(top,exclude,literal){}", file.path))
            .collect();
        let (settings, wide): (&[&str], &[&str]) = match self.around {
            Around::Lines => (&[], &[]),
            Around::Function => {
                let info = self.path.join("info");
                fs::create_dir_all(&info)?;
                fs::write(info.join("attributes"), LANGUAGES)?;
                (&FIRST_LINES, &["--function-context"])
            }
        };
        let args: Vec<&str> = settings
            .iter()
            .copied()
            .chain(DIFF)
            .chain(wide.iter().copied())
            .chain(revs.iter().map(String::as_str))
            .chain(["--"])
            .chain(left_out.iter().map(String::as_str))
            .collect();
        let diff = self.plain(&args, Vec::new())?;
        Ok(Patch { generated, diff })
    }

    /// The files between `revs` that the `.gitattributes` of `marks` call generated. A path that is no UTF-8 is none, nor
    /// is a submodule, which has no size, nor one that is a folder on the other side: git would leave out what lies below too.
    fn generated(
        &self,
        marks: &Sha,
        [from, to]: &[String; 2],
    ) -> Result<Vec<Generated>, ChangeError> {
        let listed = [
            "diff",
            "--raw",
            "-z",
            "--no-renames",
            "--no-abbrev",
            from,
            to,
        ];
        let listed = self.plain(&listed, Vec::new())?;
        // Each file is two words: `:<mode> <mode> <blob> <blob> <status>` and its path.
        let words: Vec<&[u8]> = listed.split(|byte| *byte == 0).collect();
        let words = words.as_chunks::<2>().0;
        let folders: HashSet<&[u8]> = words
            .iter()
            .flat_map(|[_, path]| {
                let ends = path.iter().enumerate().filter(|(_, byte)| **byte == b'/');
                ends.map(|(end, _)| &path[..end])
            })
            .collect();
        let changed: Vec<(&str, &str)> = words
            .iter()
            .filter(|[_, path]| !folders.contains(path))
            .filter_map(|[change, path]| {
                let blob = str::from_utf8(change).ok()?.split(' ').nth(3)?;
                Some((str::from_utf8(path).ok()?, blob))
            })
            .collect();
        let written = Files {
            clone: &self.path,
            commit: marks,
            runner: &System::default(),
        }
        .generated(changed.iter().map(|(path, _)| *path))?;
        let marked: Vec<(&str, &str)> = changed
            .into_iter()
            .filter(|(path, _)| written.contains(path))
            .collect();
        if marked.is_empty() || marked.len() > MOST_LEFT_OUT {
            return Ok(Vec::new());
        }
        let blobs: String = marked.iter().map(|(_, blob)| format!("{blob}\n")).collect();
        let sizes = self.plain(
            &["cat-file", "--batch-check=%(objectsize)"],
            blobs.into_bytes(),
        )?;
        let sizes = String::from_utf8_lossy(&sizes);
        Ok(marked
            .into_iter()
            .zip(sizes.lines())
            .filter_map(|((path, blob), size)| {
                let bytes = size.parse().ok();
                let deleted = blob.bytes().all(|digit| digit == b'0');
                (deleted || bytes.is_some()).then(|| Generated {
                    path: path.to_owned(),
                    bytes,
                })
            })
            .collect())
    }

    /// What git prints here to `args` with `input`, under no setting of the caller's, so every member's git prints the
    /// same bytes.
    fn plain(&self, args: &[&str], input: Vec<u8>) -> Result<Vec<u8>, ChangeError> {
        let command = Command::git(args.iter().copied(), DEADLINE)
            .cwd(&self.path)
            .env(unconfigured())
            .input(input);
        Ok(System::default().run(&command)?.checked()?.stdout)
    }

    /// git here, each commit read as it is, whatever `git replace` names in its place.
    fn git(&self, args: &[&str], env: Env) -> Result<Done, RunError> {
        let path = self.path.to_string_lossy();
        let args = ["--no-replace-objects", "-C", &path]
            .into_iter()
            .chain(args.iter().copied());
        System::default().run(&Command::git(args, DEADLINE).env(env))
    }
}

impl Ancestry for Checkout {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        self.git(args, Env::current().real().for_repo())
    }
}

/// A bare repository that borrows a clone's objects and that is [prepared](Merging::prepare) for merges: no attribute or
/// setting of the clone or the caller changes what git makes there. What git writes there goes with its folder.
struct Borrowed {
    root: TempDir,
}

impl Borrowed {
    /// One that holds nothing and borrows from nowhere, made with the further `options` of `git init`.
    fn empty(options: &[&str]) -> Result<Borrowed, ChangeError> {
        let borrowed = Borrowed {
            root: tempfile::Builder::new().prefix("co-diff-").tempdir()?,
        };
        let repo = borrowed.path();
        let folder = repo.to_string_lossy();
        let init = ["init", "-q", "--bare", "--template="]
            .iter()
            .chain(options)
            .copied()
            .chain([&*folder]);
        System::default()
            .run(&Command::git(init, DEADLINE).env(unconfigured()))?
            .checked()?;
        Merging::prepare(&repo)?;
        Ok(borrowed)
    }

    fn path(&self) -> PathBuf {
        self.root.path().join("objects.git")
    }

    fn checkout(&self) -> Checkout {
        Checkout::at(self.path())
    }
}

/// A clone that holds the commits a change is read by, or a repository over it that does.
pub struct AtHand {
    checkout: Checkout,
    /// Goes with this, and what was fetched into it.
    _borrowed: Option<Borrowed>,
}

impl AtHand {
    /// `clone` where it holds `commits`. Where it lacks one and is a clone of `repo`, a repository of its own that
    /// borrows the clone's objects and into which `source` brings them: nothing is written to the clone, and no setting
    /// of it says where they come from. The clone again where that fails, since its refusal names what it lacks.
    pub fn of(clone: Checkout, source: &Source, repo: &Repo, commits: &[&Sha]) -> AtHand {
        let borrowed = (!clone.holds_all(commits) && clone.is_of(repo))
            .then(|| clone.beside(source, repo, commits))
            .and_then(|brought| {
                brought
                    .inspect_err(|error| tracing::warn!(%error, "what the clone lacks was not fetched"))
                    .ok()
            });
        AtHand {
            checkout: borrowed.as_ref().map_or(clone, Borrowed::checkout),
            _borrowed: borrowed,
        }
    }

    /// `clone` where it holds `commits`, whatever it is a clone of. Where it lacks one, `source` brings them beside the clone
    /// of `repo` that stands there, else beside `kept`, a copy of `repo`; with neither, all their history. Nothing is
    /// written to the clone. Refused where they are not brought.
    pub fn anywhere(
        clone: Checkout,
        kept: Option<Checkout>,
        source: &Source,
        repo: &Repo,
        commits: &[&Sha],
    ) -> Result<AtHand, ChangeError> {
        if clone.holds_all(commits) {
            return Ok(AtHand::whole(clone));
        }
        if clone.is_of(repo) {
            return AtHand::over(&clone, source, repo, commits);
        }
        if let Some(kept) = kept {
            return AtHand::of_copy(kept, source, repo, commits);
        }
        let borrowed = Borrowed::empty(&[])?;
        source.bring(repo, commits, &borrowed.path())?;
        Ok(AtHand {
            checkout: borrowed.checkout(),
            _borrowed: Some(borrowed),
        })
    }

    /// The same for `copy`, a copy of `repo` that names no origin; refused where `source` does not bring what it lacks.
    pub fn of_copy(
        copy: Checkout,
        source: &Source,
        repo: &Repo,
        commits: &[&Sha],
    ) -> Result<AtHand, ChangeError> {
        match copy.holds_all(commits) {
            true => Ok(AtHand::whole(copy)),
            false => AtHand::over(&copy, source, repo, commits),
        }
    }

    /// `clone`, which holds all.
    fn whole(clone: Checkout) -> AtHand {
        AtHand {
            checkout: clone,
            _borrowed: None,
        }
    }

    /// What `source` brings beside `clone`, which lacks one of `commits`.
    fn over(
        clone: &Checkout,
        source: &Source,
        repo: &Repo,
        commits: &[&Sha],
    ) -> Result<AtHand, ChangeError> {
        let borrowed = clone.beside(source, repo, commits)?;
        Ok(AtHand {
            checkout: borrowed.checkout(),
            _borrowed: Some(borrowed),
        })
    }

    /// The same, for a request as [`Checkout::marked_for`] takes it.
    pub fn marked_for(
        self,
        github: &impl GitHub,
        repo: &Repo,
        into: (&str, Option<&Sha>),
    ) -> AtHand {
        AtHand {
            checkout: self.checkout.marked_for(github, repo, into),
            ..self
        }
    }

    /// Where the change is read.
    pub fn checkout(&self) -> &Checkout {
        &self.checkout
    }
}

/// The caller's environment for a git that reads only the repository it runs in.
fn unconfigured() -> Env {
    Env::current().real().own_git()
}

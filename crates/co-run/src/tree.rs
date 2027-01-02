//! The files a run tests, fixed as one tree of git when it is asked for: the clone may change while the run waits.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs::{
        self,
        File,
    },
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use crate::{
    away::SUBMODULE,
    entry::What,
    lanes::Lane,
    package::Manifest,
};
use co_core::{
    At,
    Command,
    CommandRunner,
    Done,
    Env,
    GitDir,
    Home,
    NotASha,
    Refusal,
    Refuses,
    Repo,
    RunError,
    Sha,
    SteadyGit,
    System,
    company::places,
};
use jiff::Timestamp;

/// How long git has for each step.
pub(crate) const DEADLINE: Duration = Duration::from_secs(120);
/// The files that go though git does not know them: all but those that browser tests leave behind.
const NEW: [&str; 2] = [".", ":(exclude,glob)**/test-results/**"];

/// A clone's files at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    /// The clone's top folder.
    pub clone: PathBuf,
    /// The folder the files were asked in, within the clone; empty at its top.
    pub folder: PathBuf,
    /// The repository its `origin` names.
    pub repo: Option<Repo>,
    /// Its commit; none before the first.
    pub commit: Option<Sha>,
    /// The tree of its files: tracked ones as they stand, and new ones git does not ignore.
    pub tree: Sha,
}

/// Why a clone's files were not read.
#[derive(Debug, thiserror::Error)]
pub enum TreeError {
    /// The folder is in no clone.
    #[error("{0} is in no git clone")]
    NoClone(PathBuf),
    /// Git did not answer.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The clone holds no such commit.
    #[error("{clone} holds no commit {commit}")]
    NoCommit {
        /// Its checkout.
        clone: PathBuf,
        /// The commit.
        commit: Sha,
    },
    /// Git printed no id.
    #[error("git named no tree: {0}")]
    Id(#[from] NotASha),
    /// The index of its own was not made.
    #[error("no index for the files: {0}")]
    Io(#[from] io::Error),
}

impl Refuses for TreeError {}

/// Why no copy can hold the files of a commit, with what to do instead.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoCopy {
    /// A copy has the name of its repository.
    #[error(
        "the copy of a commit has the name of its repository, and the clone's `origin` names none on GitHub: \
         `git remote add origin <its address>`, then add it again"
    )]
    Nameless,
    /// Git lays none of them in a copy.
    #[error(
        "the copy of a commit holds no submodule, and this one has {}: leave out `--commit` and `--mac`, and the other machine \
         runs it with them. What macOS alone answers does not run for this repository",
        .0.join(", ")
    )]
    Submodules(Vec<String>),
}

impl Refuses for NoCopy {}

impl What {
    /// The commit whose files these are; none when some are not committed.
    pub fn committed(&self) -> Result<Option<&Sha>, TreeError> {
        let (Some(commit), Some(tree)) = (&self.commit, &self.tree) else {
            return Ok(None);
        };
        Ok(Files::are_of(&self.clone, commit, tree)?.then_some(commit))
    }

    /// Why no copy has all its files; none where one has.
    pub fn no_copy(&self) -> Result<Option<NoCopy>, TreeError> {
        let Some(tree) = &self.tree else {
            return Ok(None);
        };
        let listed = Files::asked(&self.clone, &["ls-tree", "-r", "-z", tree.as_str()])?;
        let listed = listed.checked()?.stdout;
        let listed = String::from_utf8_lossy(&listed);
        let submodules = listed.split_terminator('\0').filter_map(|entry| {
            let (kind, path) = entry.split_once('\t')?;
            kind.starts_with(SUBMODULE).then(|| path.to_owned())
        });
        let submodules: Vec<String> = submodules.collect();
        Ok((!submodules.is_empty()).then_some(NoCopy::Submodules(submodules)))
    }

    /// The clone's files that git does not know yet and that go with a run all the same: all but those it ignores and those
    /// that browser tests left behind.
    pub fn new_files(&self) -> Result<Vec<String>, TreeError> {
        let list = ["ls-files", "--others", "--exclude-standard", "-z", "--"];
        let new = Files::git(&self.clone, None, &[&list[..], &NEW].concat())?;
        Ok(new.split_terminator('\0').map(str::to_owned).collect())
    }
}

impl Files {
    /// The lane of `command` over them. The build of one package that is of no repository and takes no code but the
    /// registry's is short; a program that it starts may take any time.
    pub fn lane(&self, command: &[String]) -> Lane {
        let cargo = Files::cargo_here(command)
            && command.get(1).is_some_and(|verb| verb != "run");
        let top = self.folder.as_os_str().is_empty();
        let small = cargo
            && top
            && self.repo.is_none()
            && Manifest::of(&self.clone).is_some_and(|its| its.alone());
        if small {
            Lane::Short
        } else {
            Lane::of(command)
        }
    }

    /// The tree of the files that stand in the checkout `clone` now. The clone's own index stays as it is.
    pub fn tree_in(clone: &Path) -> Result<Sha, TreeError> {
        let spare = tempfile::tempdir()?;
        let index = spare.path().join("index");
        let own = Files::git(clone, None, &["rev-parse", "--git-path", "index"])?;
        let own = clone.join(own.trim());
        if own.exists() {
            // A copy keeps what git knows of unchanged files, so it reads only the others. By the index's time git tells
            // which files may have been edited in the second after it looked, so the copy keeps that too.
            fs::copy(&own, &index)?;
            let written = fs::metadata(&own)?.modified()?;
            File::options()
                .write(true)
                .open(&index)?
                .set_modified(written)?;
        }
        Files::git(clone, Some(index.as_os_str()), &["add", "-A"])?;
        let tree = Files::git(clone, Some(index.as_os_str()), &["write-tree"])?;
        Ok(tree.trim().parse()?)
    }

    /// The files that stand in the checkout `clone` now as a commit: its last one where that holds the same, else one on top of
    /// it that no branch names. The same files on the same commit are the same one each time.
    pub fn commit_in(clone: &Path) -> Result<Sha, TreeError> {
        let tree = Files::tree_in(clone)?;
        let last = ["rev-parse", "HEAD^{commit}", "HEAD^{tree}"];
        let last = Files::git(clone, None, &last)?;
        let (last, its_tree) = last.trim().split_once('\n').unwrap_or_default();
        let last: Sha = last.parse()?;
        if its_tree == tree.as_str() {
            return Ok(last);
        }
        let by = [
            ("GIT_AUTHOR_NAME", "co"),
            ("GIT_AUTHOR_EMAIL", "co@localhost"),
            ("GIT_AUTHOR_DATE", "@0 +0000"),
            ("GIT_COMMITTER_NAME", "co"),
            ("GIT_COMMITTER_EMAIL", "co@localhost"),
            ("GIT_COMMITTER_DATE", "@0 +0000"),
        ]
        .map(|(name, value)| (name, OsStr::new(value)));
        let words = [
            "commit-tree",
            "--no-gpg-sign",
            "-m",
            "The files of a folder",
            "-p",
            last.as_str(),
            tree.as_str(),
        ];
        Ok(Files::git_by(clone, &by, &words)?.trim().parse()?)
    }

    /// The files of the clone `folder` is in, whose repository may stand below `home`.
    pub fn of(folder: &Path, home: &Home) -> Result<Files, TreeError> {
        let git =
            GitDir::of(folder).ok_or_else(|| TreeError::NoClone(folder.to_owned()))?;
        let clone = git.checkout().to_owned();
        let tree = Files::tree_in(&clone)?;
        let within = Files::git(folder, None, &["rev-parse", "--show-prefix"])?;
        Ok(Files {
            folder: PathBuf::from(within.trim_end_matches(['\n', '/'])),
            repo: git.repository(places(), home),
            commit: Files::git(&clone, None, &["rev-parse", "--verify", "HEAD^{commit}"])
                .ok()
                .and_then(|id| id.trim().parse().ok()),
            clone,
            tree,
        })
    }

    /// The files of `commit` in the clone `folder` is in, a clone of `repo`, whatever lies in its folders: it reads git's
    /// objects alone, and starts no program that the clone's settings or attributes name.
    pub fn at(
        folder: &Path,
        repo: Option<Repo>,
        commit: &Sha,
    ) -> Result<Files, TreeError> {
        let git =
            GitDir::of(folder).ok_or_else(|| TreeError::NoClone(folder.to_owned()))?;
        let clone = git.checkout().to_owned();
        let named = format!("{commit}^{{commit}}");
        let held = Files::asked(&clone, &["rev-parse", "--quiet", "--verify", &named])?;
        if held.code == Some(1) {
            return Err(TreeError::NoCommit {
                clone,
                commit: commit.clone(),
            });
        }
        held.checked()?;
        let tree = format!("{commit}^{{tree}}");
        let tree = Files::asked(&clone, &["rev-parse", "--verify", &tree])?.checked()?;
        let within = Files::asked(folder, &["rev-parse", "--show-prefix"])?.checked()?;
        let within = String::from_utf8_lossy(&within.stdout).into_owned();
        Ok(Files {
            folder: PathBuf::from(within.trim_end_matches(['\n', '/'])),
            repo,
            commit: Some(commit.clone()),
            clone,
            tree: String::from_utf8_lossy(&tree.stdout).trim().parse()?,
        })
    }

    /// The branch that the clone stands on; none on a bare commit.
    pub fn branch(&self) -> Option<String> {
        let named = ["symbolic-ref", "--quiet", "--short", "HEAD"];
        let branch = Files::git(&self.clone, None, &named).ok()?;
        Some(branch.trim().to_owned())
    }

    /// `commit` and those before it that origin's default branch, as last fetched, lacks; the last thousand.
    pub fn beyond_main(&self, commit: &Sha) -> Result<BTreeSet<Sha>, TreeError> {
        let main = GitDir::of(&self.clone).and_then(|clone| clone.origin_main());
        let without = main.map(|main| format!("^{}", main.in_clone()));
        let all = ["rev-list", "--max-count=1000", commit.as_str()];
        let own = [&all[..], &[without.as_deref().unwrap_or("--")]].concat();
        // A clone may never have fetched that branch.
        let own = Files::asked(&self.clone, &own)?.checked();
        let own = own.or_else(|_| Files::asked(&self.clone, &all)?.checked())?;
        let own = String::from_utf8_lossy(&own.stdout);
        Ok(own.lines().map(str::parse).collect::<Result<_, _>>()?)
    }

    /// The path from the clone's top of each file that origin's default branch, as last fetched, holds otherwise or not at
    /// all; of every file in a clone that knows no such branch.
    pub fn changed(&self) -> Result<Vec<PathBuf>, TreeError> {
        let tree = self.tree.as_str();
        let main = GitDir::of(&self.clone).and_then(|clone| clone.origin_main());
        // git resolves no empty name.
        let main = main.map(|main| main.in_clone()).unwrap_or_default();
        let changed = [
            "diff-tree",
            "-r",
            "-z",
            "--name-only",
            "--no-renames",
            "--diff-filter=d",
            &main,
            tree,
        ];
        let named = Files::git(&self.clone, None, &changed).or_else(|_| {
            Files::git(
                &self.clone,
                None,
                &["ls-tree", "-r", "-z", "--name-only", tree],
            )
        })?;
        Ok(named.split_terminator('\0').map(PathBuf::from).collect())
    }

    /// When its commit was made; before every moment where it has none, or where that lies after `now`.
    pub fn committed_at(&self, now: Timestamp) -> Result<At, TreeError> {
        match &self.commit {
            Some(commit) => Files::made(&self.clone, commit, now),
            None => Ok(Timestamp::MIN.into()),
        }
    }

    /// When `commit` of `repository`, a clone or a bare one, was made; before every moment where that lies after `now`.
    pub fn made(
        repository: &Path,
        commit: &Sha,
        now: Timestamp,
    ) -> Result<At, TreeError> {
        let shown = ["show", "-s", "--format=%ct", commit.as_str()];
        let shown = Files::git(repository, None, &shown)?;
        let second = shown.trim().parse().ok();
        let made = second.and_then(|second| Timestamp::from_second(second).ok());
        let made = made.filter(|made| *made <= now);
        Ok(made.unwrap_or(Timestamp::MIN).into())
    }

    /// Whether the files are those of its commit.
    pub fn is_committed(&self) -> Result<bool, TreeError> {
        let commit = self.commit.as_ref();
        commit.map_or(Ok(false), |commit| {
            Files::are_of(&self.clone, commit, &self.tree)
        })
    }

    /// Whether the files of `tree` are those of `commit`, both in `clone`.
    fn are_of(clone: &Path, commit: &Sha, tree: &Sha) -> Result<bool, TreeError> {
        let of = format!("{commit}^{{tree}}");
        let of = Files::asked(clone, &["rev-parse", "--verify", &of])?.checked()?;
        Ok(String::from_utf8_lossy(&of.stdout).trim() == tree.as_str())
    }

    /// What git answers in `folder` for a read of the clone's objects alone.
    fn asked(folder: &Path, args: &[&str]) -> Result<Done, RunError> {
        let env = Env::current().real().for_repo();
        SteadyGit::default().run(&Command::git(args, DEADLINE).cwd(folder).env(env))
    }

    /// Whether `command` has cargo build what the folder it is asked in belongs to.
    fn cargo_here(command: &[String]) -> bool {
        let elsewhere = command
            .iter()
            .any(|word| word.starts_with("--manifest-path"));
        command.first().is_some_and(|program| program == "cargo") && !elsewhere
    }

    /// Whether `command` is of another project than the one at the clone's top: it names one, or starts in the folder of a
    /// cargo workspace or a Foundry project of its own.
    pub fn is_apart(&self, command: &[String]) -> bool {
        let names = |word: &String| {
            let option = word.split_once('=').map_or(word.as_str(), |(own, _)| own);
            ["--manifest-path", "--root"].contains(&option)
        };
        let own = |folder: &Path| {
            let folder = self.clone.join(folder);
            let is_workspace =
                Manifest::of(&folder).is_some_and(|own| own.is_workspace());
            is_workspace || folder.join("foundry.toml").is_file()
        };
        let mut below = self
            .folder
            .ancestors()
            .filter(|folder| !folder.as_os_str().is_empty());
        command.iter().any(names) || below.any(own)
    }

    /// Refuses a `cargo` command in a folder of the clone that no package holds.
    pub fn builds(&self, command: &[String]) -> Result<(), Refusal> {
        let mut folders = self.folder.ancestors();
        if !Files::cargo_here(command)
            || folders.any(|folder| self.clone.join(folder).join("Cargo.toml").is_file())
        {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "{} is in no package: ask in the folder of its `Cargo.toml`",
            self.clone.join(&self.folder).display()
        )))
    }

    /// The first of `paths`, from the clone's top, that `tree` holds, with the id of its text.
    pub(crate) fn first_of(
        clone: &Path,
        tree: &Sha,
        paths: &[PathBuf],
    ) -> Result<Option<(PathBuf, Sha)>, TreeError> {
        let names: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
        let mut list = vec!["ls-tree", "-z", tree.as_str(), "--"];
        list.extend(names.iter().map(|name| name.as_ref()));
        let listed = Files::git(clone, None, &list)?;
        // `<mode> blob <id>\t<path>`; a folder of that name is a `tree`, a link a blob of mode 120000.
        let held = listed.split_terminator('\0').filter_map(|entry| {
            let (about, path) = entry.split_once('\t')?;
            let id = about
                .strip_prefix("100644 blob ")
                .or_else(|| about.strip_prefix("100755 blob "))?;
            Some((Path::new(path), id))
        });
        let held: Vec<_> = held.collect();
        let first = paths
            .iter()
            .find_map(|path| held.iter().find(|(name, _)| name == path));
        first
            .map(|(path, id)| Ok((path.to_path_buf(), id.parse()?)))
            .transpose()
    }

    /// The text `blob` of the clone.
    pub(crate) fn text(clone: &Path, blob: &Sha) -> Result<String, TreeError> {
        Files::git(clone, None, &["cat-file", "blob", blob.as_str()])
    }

    fn git(
        clone: &Path,
        index: Option<&OsStr>,
        args: &[&str],
    ) -> Result<String, TreeError> {
        let index = index.map(|index| ("GIT_INDEX_FILE", index));
        Files::git_by(clone, index.as_slice(), args)
    }

    /// The same with `more` in git's environment.
    fn git_by(
        clone: &Path,
        more: &[(&str, &OsStr)],
        args: &[&str],
    ) -> Result<String, TreeError> {
        let mut env = Env::current().real().for_repo();
        for (name, value) in more {
            env.0.insert(name.into(), (*value).to_owned());
        }
        let done = System::default()
            .run(&Command::git(args, DEADLINE).cwd(clone).env(env))?
            .checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}

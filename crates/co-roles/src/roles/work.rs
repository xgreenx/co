//! A session's work folder, `<name>/` in the members' work folder: its clones and scratch worktrees.
//!
//! `co roles release --work <name>` removes it, so no agent cleans up with `rm -rf` or `cd … && git`, which Claude
//! Code asks the owner to approve. It refuses while a repository in the folder holds work no other place has. Files git
//! ignores, files outside every repository and a build tool's caches go.

use std::{
    collections::{
        HashMap,
        HashSet,
    },
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    IfThere as _,
    MemberName,
    OneLine as _,
    OthersClone,
    Realpath,
    System,
    pattern,
};
use co_store::{
    roster::RosterError,
    store::StoreError,
};
use percent_encoding::percent_decode_str;
use regex::Regex;
use thiserror::Error;

use super::personality::PersonalityError;

/// A remote that answers no ref list within this counts as one that did not answer.
const REMOTE: Duration = Duration::from_secs(60);
/// A git in the folder that runs this long is hung.
const LOCAL: Duration = Duration::from_secs(3600);
/// What a build tool's cache starts its CACHEDIR.TAG with: cargo's downloads and targets, scarb's targets.
const CACHE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";
/// What git keeps in a repository's own folder besides `modules` and `worktrees`.
const INTERNAL: [&str; 7] = [
    "branches", "hooks", "info", "lfs", "logs", "objects", "refs",
];
/// What a clone's config holds that names no command; an unpacked tree's folder may look bare and name one.
static PLAIN: LazyLock<Regex> = pattern!(
    r"^(?:core\.(bare|filemode|ignorecase|precomposeunicode|repositoryformatversion|symlinks)|remote\..+\.(fetch|mirror|tagopt|url)|branch\..+\.(merge|remote)|user\.(email|name))$"
);

/// Why a work folder stays.
#[derive(Debug, Error)]
pub enum WorkError {
    /// The folder is a symlink.
    #[error("{} is a link; remove it by hand", .0.display())]
    Link(PathBuf),
    /// The folder holds work no other place has, one line per repository and reason.
    #[error(
        "{} has work no other place has; push, commit or drop (files git ignores and files outside every repository go without a line):\n{}",
        .path.display(),
        .lines.join("\n")
    )]
    Unsaved {
        /// The folder.
        path: PathBuf,
        /// What removing it would lose.
        lines: Vec<String>,
    },
    /// A git that failed.
    #[error("{}: git {command}: {stderr}", .cwd.display())]
    Git {
        /// Where it ran.
        cwd: PathBuf,
        /// Its subcommand.
        command: String,
        /// What it said, on one line.
        stderr: String,
    },
    /// A folder that looks bare whose config names a command.
    #[error("{}: its config sets {name}: unset it or remove the folder", .path.display())]
    Config {
        /// The folder.
        path: PathBuf,
        /// The first setting that is not plain.
        name: String,
    },
    /// A file or folder the walk cannot read.
    #[error("{} cannot be read: {source}", .path.display())]
    Unreadable {
        /// It.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The folder, checked, that could not be deleted.
    #[error("{} cannot be removed: {source}", .path.display())]
    Remove {
        /// The folder.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The member still holds an open task, or may hold one that cannot be read.
    #[error("{0}")]
    Held(String),
    /// The store that would say what the member holds cannot be read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The roster cannot be read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The task's pin was not let go.
    #[error(transparent)]
    Pin(#[from] PersonalityError),
}

/// A git in exactly the repository at a folder: no variable and no parent folder names another.
trait InRepo {
    /// git with `args`, its standard input `stdin`, ended past `deadline`; its standard output.
    fn git_fed(
        &self,
        args: &[&str],
        stdin: &str,
        deadline: Duration,
    ) -> Result<String, WorkError>;

    /// git with `args`; its standard output.
    fn git(&self, args: &[&str]) -> Result<String, WorkError> {
        self.git_fed(args, "", LOCAL)
    }
}

impl InRepo for Path {
    fn git_fed(
        &self,
        args: &[&str],
        stdin: &str,
        deadline: Duration,
    ) -> Result<String, WorkError> {
        // Reads take no lock and fetch no object; a remote that asks for a password has not answered.
        let mut env = Env::current().real().for_repo();
        let parent = self.parent().unwrap_or(self);
        for (name, value) in [
            ("GIT_OPTIONAL_LOCKS", OsStr::new("0")),
            ("GIT_NO_LAZY_FETCH", OsStr::new("1")),
            ("GIT_TERMINAL_PROMPT", OsStr::new("0")),
            ("GIT_CEILING_DIRECTORIES", parent.as_os_str()),
        ] {
            env.0.insert(OsString::from(name), value.to_owned());
        }
        // A bare one takes `--git-dir=.`, for a folder of a cloned tree can look like one and its `config` can name a
        // command.
        let cwd = self.to_string_lossy();
        let lead = [
            "git",
            "-C",
            &cwd,
            "-c",
            "core.fsmonitor=false",
            "-c",
            "safe.bareRepository=explicit",
        ]
        .map(str::to_owned);
        let argv = lead.into_iter().chain(args.iter().map(|a| (*a).to_owned()));
        let command = Command::new(argv, deadline).env(env).input(stdin);
        let failed = |stderr: String| WorkError::Git {
            cwd: self.to_path_buf(),
            command: args
                .iter()
                .find(|a| !a.starts_with('-'))
                .map(|a| (*a).to_owned())
                .unwrap_or_default(),
            stderr: stderr.one_line(),
        };
        let done = System::default()
            .run(&command)
            .map_err(|e| failed(e.to_string()))?;
        if !done.succeeded() {
            return Err(failed(String::from_utf8_lossy(&done.stderr).into_owned()));
        }
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}

/// A clone, linked worktree or submodule; or, without files, a bare clone or the git folder of a submodule whose work
/// tree is gone.
#[derive(Clone, Debug)]
struct Repo {
    path: PathBuf,
    git_dir: PathBuf,
    common: PathBuf,
    files: bool,
}

impl Repo {
    /// The repository whose work tree `path` is; without files when its `.git` is bare.
    fn at(path: &Path) -> Result<Repo, WorkError> {
        let args = [
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
            "--is-bare-repository",
        ];
        let out = path.git(&args)?;
        let lines: Vec<&str> = out.lines().collect();
        let [git_dir, common, bare] = lines[..] else {
            return Err(WorkError::Git {
                cwd: path.to_path_buf(),
                command: "rev-parse".to_owned(),
                stderr: format!("printed {} lines, not 3", lines.len()),
            });
        };
        Ok(Repo {
            path: path.to_path_buf(),
            git_dir: Path::new(git_dir).realpath(),
            common: Path::new(common).realpath(),
            files: bare == "false",
        })
    }

    /// The bare repository or git folder at `path`. `trusted`: git made the folder, not whoever wrote a tree unpacked
    /// here.
    fn in_git_dir(path: &Path, trusted: bool) -> Result<Repo, WorkError> {
        if !trusted {
            // Listing a config runs nothing it names.
            let names = path.git(&[
                "--git-dir=.",
                "config",
                "--local",
                "--includes",
                "--name-only",
                "--list",
            ])?;
            if let Some(odd) = names.lines().find(|name| !PLAIN.is_match(name)) {
                return Err(WorkError::Config {
                    path: path.to_path_buf(),
                    name: odd.to_owned(),
                });
            }
        }
        let git_dir = Path::new(
            path.git(&["--git-dir=.", "rev-parse", "--absolute-git-dir"])?
                .trim(),
        )
        .realpath();
        Ok(Repo {
            path: path.to_path_buf(),
            git_dir: git_dir.clone(),
            common: git_dir,
            files: false,
        })
    }

    fn git_fed(
        &self,
        args: &[&str],
        stdin: &str,
        deadline: Duration,
    ) -> Result<String, WorkError> {
        let mut all = if self.files {
            vec![]
        } else {
            vec!["--git-dir=."]
        };
        all.extend_from_slice(args);
        self.path.git_fed(&all, stdin, deadline)
    }

    fn git(&self, args: &[&str]) -> Result<String, WorkError> {
        self.git_fed(args, "", LOCAL)
    }

    fn linked(&self) -> bool {
        self.git_dir != self.common
    }

    fn locked(&self) -> bool {
        self.linked() && self.git_dir.join("locked").exists()
    }

    /// The files git would commit or lists as untracked; what it ignores is not work.
    fn changed(&self, runner: &dyn CommandRunner) -> Result<Vec<String>, WorkError> {
        if !self.files {
            return Ok(Vec::new());
        }
        let status = [
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--ignore-submodules=none",
        ];
        let done = OthersClone::at(&self.path, runner, LOCAL).git(&status);
        let done = done
            .and_then(Done::checked)
            .map_err(|error| WorkError::Git {
                cwd: self.path.clone(),
                command: "status".to_owned(),
                stderr: error.to_string().one_line(),
            })?;
        Ok(String::from_utf8_lossy(&done.stdout)
            .lines()
            .map(str::to_owned)
            .collect())
    }

    fn stashes(&self) -> Result<u64, WorkError> {
        if self.git(&["for-each-ref", "refs/stash"])?.is_empty() {
            return Ok(0);
        }
        // `git stash list` needs a work tree, which a bare clone lacks.
        let count = self.git(&["rev-list", "--walk-reflogs", "--count", "refs/stash"])?;
        count.trim().parse().map_err(|_| WorkError::Git {
            cwd: self.path.clone(),
            command: "rev-list".to_owned(),
            stderr: format!("counted {:?}", count.trim()),
        })
    }

    /// The commits a shallow clone was cut at: fetched, though none of its refs reaches them.
    fn boundary(&self) -> Result<Vec<String>, WorkError> {
        let cut = self.common.join("shallow");
        let text = fs::read_to_string(&cut)
            .if_there()
            .map_err(|source| WorkError::Unreadable { path: cut, source })?
            .unwrap_or_default();
        Ok(text.split_whitespace().map(str::to_owned).collect())
    }

    fn worktrees(&self) -> Result<Vec<PathBuf>, WorkError> {
        let out = self.git(&["worktree", "list", "--porcelain"])?;
        Ok(out
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .map(PathBuf::from)
            .collect())
    }

    /// Each remote's name and url, in git's order.
    fn remotes(&self) -> Result<Vec<(String, String)>, WorkError> {
        let names = self.git(&["remote"])?;
        names
            .lines()
            .map(|name| {
                Ok((
                    name.to_owned(),
                    self.git(&["remote", "get-url", "--", name])?
                        .trim()
                        .to_owned(),
                ))
            })
            .collect()
    }

    /// The folder a remote's url names, or none for another machine's.
    fn local(&self, url: &str) -> Option<PathBuf> {
        if let Some(rest) = url.strip_prefix("file://") {
            let path = rest.find('/').map_or("", |slash| &rest[slash..]);
            let path = path.split(['?', '#']).next().unwrap_or_default();
            return Some(
                Path::new(&*percent_decode_str(path).decode_utf8_lossy()).realpath(),
            );
        }
        if url.contains("://")
            || url.split('/').next().is_some_and(|head| head.contains(':'))
        {
            return None;
        }
        Some(self.path.join(url).realpath())
    }

    /// Whether `HEAD` is a commit, not a branch without one yet. A branch git cannot read is an error.
    fn born(&self) -> Result<bool, WorkError> {
        let head = self.git(&["rev-parse", "--verify", "--quiet", "HEAD"]);
        if head.is_ok_and(|head| !head.is_empty()) {
            return Ok(true);
        }
        Ok(self.git(&["branch", "--show-current"])?.trim().is_empty())
    }
}

/// A folder's entries, as `os.walk` sorts them: folders, a link to one included, and the rest.
struct Listing {
    /// The folders, and whether each is a link the walk does not enter.
    dirs: Vec<(OsString, bool)>,
    files: Vec<OsString>,
}

impl Listing {
    fn of(path: &Path) -> Result<Listing, WorkError> {
        let unreadable = |source| WorkError::Unreadable {
            path: path.to_path_buf(),
            source,
        };
        let mut listing = Listing {
            dirs: Vec::new(),
            files: Vec::new(),
        };
        for entry in fs::read_dir(path).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            if fs::metadata(entry.path()).is_ok_and(|meta| meta.is_dir()) {
                listing.dirs.push((entry.file_name(), link));
            } else {
                listing.files.push(entry.file_name());
            }
        }
        Ok(listing)
    }

    fn has_dir(&self, name: &str) -> bool {
        self.dirs.iter().any(|(dir, _)| dir == name)
    }

    fn has_file(&self, name: &str) -> bool {
        self.files.iter().any(|file| file == name)
    }
}

/// The repositories a walk of the folder met, work trees first, and what it could not open.
#[derive(Default)]
struct Found {
    trees: Vec<Repo>,
    git_dirs: Vec<Repo>,
    unreadable: Vec<String>,
}

impl Found {
    /// Walks `root`; `trusted`: git made it, so a folder in it that looks like a git folder is one.
    fn walk(&mut self, root: &Path, trusted: bool) -> Result<(), WorkError> {
        // The work trees and `.git` folders around a folder, and whether each is a `.git`.
        let mut around = if trusted {
            vec![(root.to_path_buf(), true)]
        } else {
            Vec::new()
        };
        self.visit(root, &mut around)
    }

    fn visit(
        &mut self,
        path: &Path,
        around: &mut Vec<(PathBuf, bool)>,
    ) -> Result<(), WorkError> {
        let mut listing = Listing::of(path)?;
        let depth = around.len();
        let mut gits = around.last().map(|(_, git)| *git);
        if path.file_name() == Some(OsStr::new(".git")) {
            around.push((path.to_path_buf(), true));
            gits = Some(true);
        }
        if listing.has_dir(".git") || listing.has_file(".git") {
            around.push((path.to_path_buf(), false));
            match Repo::at(path) {
                Ok(repo) if repo.files => self.trees.push(repo),
                Ok(_) => {}
                Err(e) => self.unreadable_in(e, &mut listing),
            }
        // A tracked folder that looks like a git folder is its tree's files.
        } else if gits != Some(false)
            && listing.has_file("HEAD")
            && listing.has_dir("objects")
            && listing.has_dir("refs")
        {
            match Repo::in_git_dir(path, gits == Some(true)) {
                Ok(repo) => {
                    self.git_dirs.push(repo);
                    listing.dirs.retain(|(dir, _)| {
                        !INTERNAL.iter().any(|internal| dir == internal)
                    });
                }
                Err(e) => self.unreadable_in(e, &mut listing),
            }
        } else if listing.has_file("CACHEDIR.TAG") {
            let tag = path.join("CACHEDIR.TAG");
            let text = fs::read(&tag)
                .map_err(|source| WorkError::Unreadable { path: tag, source })?;
            if text.starts_with(CACHE) {
                listing.dirs.clear();
            }
        }
        for (dir, link) in &listing.dirs {
            if !link {
                self.visit(&path.join(dir), around)?;
            }
        }
        around.truncate(depth);
        Ok(())
    }

    fn unreadable_in(&mut self, e: WorkError, listing: &mut Listing) {
        self.unreadable.push(format!("  {e}"));
        listing.dirs.retain(|(dir, _)| dir != ".git");
    }
}

/// The folder in which each member has its work folder, and what starts the git that lists the changed files there.
#[derive(Clone)]
pub struct Folders<'a> {
    /// The folder.
    pub work: PathBuf,
    /// What starts git.
    pub runner: &'a dyn CommandRunner,
}

impl<'a> Folders<'a> {
    /// The work folder of member `name`, or why it is refused.
    pub fn of(&self, name: &MemberName) -> Result<Folder<'a>, WorkError> {
        let path = self.work.join(name.as_str());
        if path.is_symlink() {
            return Err(WorkError::Link(path));
        }
        Ok(Folder {
            path,
            runner: self.runner,
        })
    }
}

/// One session's work folder.
#[derive(Clone)]
pub struct Folder<'a> {
    path: PathBuf,
    runner: &'a dyn CommandRunner,
}

impl Folder<'_> {
    /// Removes the folder, each linked worktree of a repository outside it through that repository; none when there is
    /// no folder. Refuses, removing nothing, while it holds unsaved work.
    pub fn remove(&self) -> Result<Option<PathBuf>, WorkError> {
        if !self.path.exists() {
            return Ok(None);
        }
        let found = self.found()?;
        let lines = self.unsaved_in(&found);
        if !lines.is_empty() {
            return Err(WorkError::Unsaved {
                path: self.path.clone(),
                lines,
            });
        }
        for repo in found.trees.iter().chain(&found.git_dirs) {
            if repo.linked() && !self.inside(&repo.common) {
                // The repository drops the worktree from its list too.
                let tree = repo.path.to_string_lossy();
                repo.common.git(&[
                    "--git-dir=.",
                    "worktree",
                    "remove",
                    "--force",
                    &tree,
                ])?;
            }
        }
        if self.path.exists() {
            fs::remove_dir_all(&self.path).map_err(|source| WorkError::Remove {
                path: self.path.clone(),
                source,
            })?;
        }
        Ok(Some(self.path.clone()))
    }

    fn unsaved_in(&self, found: &Found) -> Vec<String> {
        let mut audit = Audit {
            folder: self,
            tips: HashMap::new(),
        };
        let mut lines = found.unreadable.clone();
        let mut seen = HashSet::new();
        for repo in found.trees.iter().chain(&found.git_dirs) {
            let first = seen.insert(repo.common.clone());
            let shown = match repo.path.strip_prefix(&self.path) {
                Ok(inside) if inside.as_os_str().is_empty() => PathBuf::from("."),
                Ok(inside) => inside.to_path_buf(),
                Err(_) => repo.path.clone(),
            };
            match audit.lost(repo, first) {
                Ok(lost) => lines.extend(
                    lost.iter()
                        .map(|why| format!("  {}: {why}", shown.display())),
                ),
                Err(e) => lines.push(format!("  {e}")),
            }
        }
        lines
    }

    fn inside(&self, path: &Path) -> bool {
        path.starts_with(self.path.realpath())
    }

    fn found(&self) -> Result<Found, WorkError> {
        let mut found = Found::default();
        found.walk(&self.path, false)?;
        let mut next = 0;
        while let Some(repo) = found.trees.get(next).cloned() {
            next += 1;
            // The submodules of a worktree whose repository is outside go with it.
            let modules = repo.git_dir.join("modules");
            if repo.linked() && !self.inside(&repo.git_dir) && modules.exists() {
                found.walk(&modules, true)?;
            }
        }
        Ok(found)
    }
}

/// One check of a folder's repositories, with the ref lists each remote answered.
struct Audit<'a> {
    folder: &'a Folder<'a>,
    /// The shas a remote's refs name, by url, or none when it did not answer.
    tips: HashMap<String, Option<HashSet<String>>>,
}

impl Audit<'_> {
    /// What removing `repo` loses; `first`: no earlier repository shares its refs.
    fn lost(&mut self, repo: &Repo, first: bool) -> Result<Vec<String>, WorkError> {
        let mut lost = Vec::new();
        let changed = repo.changed(self.folder.runner)?;
        if let Some(line) = changed.first() {
            lost.push(format!("{} changed or untracked: {line}", changed.len()));
        }
        if repo.linked() && !self.folder.inside(&repo.common) {
            // Its repository stays with every branch, tag and stash: only a detached HEAD goes.
            if repo.locked() {
                lost.push("a locked worktree: git worktree unlock it first".to_owned());
            }
            let at = repo.path.realpath();
            if !repo.worktrees()?.iter().any(|tree| tree.realpath() == at) {
                lost.push(format!(
                    "a copied or moved worktree of {}: git worktree repair, or remove its .git file",
                    repo.common.display()
                ));
            }
            lost.extend(self.unpushed(repo, &["HEAD", "--not", "--branches", "--tags"])?);
        } else if first {
            lost.extend(self.unpushed(repo, &["--exclude=refs/stash", "--all"])?);
            let stashes = repo.stashes()?;
            if stashes > 0 {
                lost.push(format!("{stashes} stashed"));
            }
            if self.folder.inside(&repo.common) {
                for tree in repo.worktrees()? {
                    if tree.exists() && !self.folder.inside(&tree.realpath()) {
                        lost.push(format!(
                            "its worktree {} is outside the folder: remove it first",
                            tree.display()
                        ));
                    }
                }
            }
        }
        Ok(lost)
    }

    /// The commits of `revs` no remote has. A remote inside the folder is removed with it, so it has none.
    fn unpushed(
        &mut self,
        repo: &Repo,
        revs: &[&str],
    ) -> Result<Option<String>, WorkError> {
        let remotes: Vec<(String, String)> = repo
            .remotes()?
            .into_iter()
            .filter(|(_, url)| repo.local(url).is_none_or(|at| !self.folder.inside(&at)))
            .collect();
        let mut known: Vec<String> = ["log", "--source", "--format=%h on %S"]
            .map(str::to_owned)
            .to_vec();
        known.extend(revs.iter().map(|rev| (*rev).to_owned()));
        if !revs.contains(&"--not") {
            known.push("--not".to_owned());
        }
        known.extend(remotes.iter().map(|(name, _)| format!("--remotes={name}")));
        known.extend(repo.boundary()?);
        if revs.contains(&"HEAD") && !repo.born()? {
            return Ok(None);
        }
        let mut probe: Vec<&str> = known.iter().map(String::as_str).collect();
        probe.push("-1");
        if repo.git(&probe)?.is_empty() {
            return Ok(None);
        }
        // The clone's copy of the remote's refs holds no release tag and no pull request's head.
        let tips: Vec<(&str, Option<HashSet<String>>)> = remotes
            .iter()
            .map(|(name, url)| (name.as_str(), self.advertised(repo, name, url)))
            .collect();
        let at_remote: String = tips
            .iter()
            .flat_map(|(_, shas)| shas.iter().flatten())
            .map(|sha| format!("^{sha}\n"))
            .collect();
        let mut listed: Vec<&str> = vec![known[0].as_str(), "--ignore-missing"];
        listed.extend(known[1..].iter().map(String::as_str));
        listed.push("--stdin");
        let out = repo.git_fed(&listed, &at_remote, LOCAL)?;
        let found: Vec<&str> = out.lines().collect();
        let Some(newest) = found.first() else {
            return Ok(None);
        };
        let silent: Vec<&str> = tips
            .iter()
            .filter(|(_, shas)| shas.is_none())
            .map(|(name, _)| *name)
            .collect();
        let mut line = format!("{} unpushed, the newest {newest}", found.len());
        if !silent.is_empty() {
            line.push_str(&format!("; {} did not answer", silent.join(", ")));
        }
        Ok(Some(line))
    }

    /// The shas a remote's refs name, or none when it did not answer.
    fn advertised(
        &mut self,
        repo: &Repo,
        name: &str,
        url: &str,
    ) -> Option<HashSet<String>> {
        self.tips
            .entry(url.to_owned())
            .or_insert_with(|| {
                let out = repo
                    .git_fed(&["ls-remote", "--quiet", "--", name], "", REMOTE)
                    .ok()?;
                Some(
                    out.lines()
                        .filter_map(|line| line.split('\t').next())
                        .map(str::to_owned)
                        .collect(),
                )
            })
            .clone()
    }
}

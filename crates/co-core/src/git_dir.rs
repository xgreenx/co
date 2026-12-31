//! A checkout's git folders, read from the files git keeps there, so finding the main checkout or a shared ref starts
//! no git process.

use std::{
    collections::BTreeSet,
    fs,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use crate::{
    IfThere as _,
    Repo,
    Sha,
    process::{
        Command,
        CommandRunner,
        Env,
        RunError,
    },
};

/// A checkout's git entry: the git folder in the main checkout, a file naming it in a linked work tree.
const DOT_GIT: &str = ".git";
/// The line of a linked work tree's `.git` file that names its git folder.
const GITDIR: &str = "gitdir: ";
/// The file of a linked work tree's git folder that names the git folder its work trees share.
const COMMONDIR: &str = "commondir";
/// The refs git packed into one file, one `<commit> <ref>` line each.
const PACKED_REFS: &str = "packed-refs";
/// The section of a git folder's `config` that says where `origin` is.
const ORIGIN: &str = r#"[remote "origin"]"#;

/// How long git may take to say where a checkout's shared folder is.
const DEADLINE: Duration = Duration::from_secs(60);

/// A checkout's own folder and the git folder its work trees share, as the checkout's own files name them.
pub struct GitDir {
    top: PathBuf,
    own: PathBuf,
    pub(crate) common: PathBuf,
}

/// Where git fetches a repository from. It may hold a password, so nothing prints it.
struct Address(String);

impl Address {
    fn github(&self) -> Option<Repo> {
        Repo::of_remote(&self.0)
    }

    /// The checkout in the folder that it names; `clone` has it as its origin, and git reads a relative one from there.
    fn checkout(&self, clone: &GitDir) -> Option<GitDir> {
        let folder = self.0.strip_prefix("file://").unwrap_or(&self.0);
        GitDir::of(&clone.top.join(folder))
    }

    /// The host and the path there, which are the same over https and ssh; none for a folder.
    fn place(&self) -> Option<(String, &str)> {
        let (host, path) = match self.0.split_once("://") {
            Some(("file", _)) => return None,
            Some((_, rest)) => rest.split_once('/')?,
            // git's short form for ssh: `git@host:path`.
            None => self
                .0
                .split_once(':')
                .filter(|(host, _)| !host.contains('/'))?,
        };
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        Some((host.to_lowercase(), path))
    }
}

/// Where the remote `origin` of a checkout is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// This repository on GitHub.
    GitHub(Repo),
    /// Another host, a folder, or an address that does not read as one of GitHub.
    Elsewhere,
}

/// The refs of a git folder that work trees share, or that has none, by its files: nothing above the folder is looked at.
#[derive(Clone, Copy, Debug)]
pub struct RefFiles<'g>(pub &'g Path);

impl RefFiles<'_> {
    /// The commit that a ref names; none where [`GitDir::commit`] gives none.
    pub fn commit(&self, reference: &str) -> Option<Sha> {
        if let Some(text) = fs::read_to_string(self.0.join(reference)).if_there().ok()? {
            return text.trim_end().parse().ok();
        }
        let packed = fs::read_to_string(self.0.join(PACKED_REFS)).ok()?;
        packed.lines().find_map(|line| {
            let (id, name) = line.split_once(' ')?;
            (name == reference).then(|| id.parse().ok())?
        })
    }
}

impl GitDir {
    /// The git folders of the checkout holding `path`, found as git finds them: the nearest `.git` up from it, then a
    /// linked work tree's `gitdir:` line and its `commondir`. None for a layout these files do not answer, such as a
    /// git folder without `HEAD` or a file that names none; git answers those.
    pub fn of(path: &Path) -> Option<GitDir> {
        let path = fs::canonicalize(path).ok()?;
        let (top, dot) = path
            .ancestors()
            .map(|dir| (dir, dir.join(DOT_GIT)))
            .find(|(_, dot)| fs::symlink_metadata(dot).is_ok())?;
        let git = if dot.is_dir() {
            dot
        } else {
            let text = fs::read_to_string(&dot).ok()?;
            let named = text.trim_end().strip_prefix(GITDIR)?;
            fs::canonicalize(top.join(named)).ok()?
        };
        if !git.join("HEAD").is_file() {
            return None;
        }
        let common = match fs::read_to_string(git.join(COMMONDIR)).if_there().ok()? {
            Some(text) => fs::canonicalize(git.join(text.trim_end())).ok()?,
            None => git.clone(),
        };
        Some(GitDir {
            top: top.to_path_buf(),
            own: git,
            common,
        })
    }

    /// The git folder the work trees of the checkout holding `path` share: from the checkout's files, and asked of git
    /// only in a layout they do not answer.
    pub fn shared(
        path: &Path,
        runner: &(impl CommandRunner + ?Sized),
    ) -> Result<PathBuf, RunError> {
        if let Some(git) = GitDir::of(path) {
            return Ok(git.common);
        }
        let argv = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
        let command = Command::git(argv, DEADLINE)
            .cwd(path)
            .env(Env::current().real().for_repo());
        let done = runner.run(&command)?.checked()?;
        Ok(PathBuf::from(String::from_utf8_lossy(&done.stdout).trim()))
    }

    /// The checkout itself, a linked work tree or a main one: the folder that holds its `.git`.
    pub fn checkout(&self) -> &Path {
        &self.top
    }

    /// The checkout's own git folder, which holds its index and `HEAD`.
    pub fn own(&self) -> &Path {
        &self.own
    }

    /// Whether both are checkouts of one repository, by [`GitDir::is_from`] or [`GitDir::shares_origin`].
    pub fn same_repository(&self, other: &GitDir) -> bool {
        self.is_from(other) || other.is_from(self) || self.shares_origin(other)
    }

    /// Whether it is a work tree of `other`, or a clone of its folder, or a clone of such a clone.
    pub fn is_from(&self, other: &GitDir) -> bool {
        let mut passed = BTreeSet::from([self.common.clone()]);
        let mut next = self.source();
        while let Some(source) =
            next.take_if(|source| passed.insert(source.common.clone()))
        {
            next = source.source();
        }
        passed.contains(&other.common)
    }

    /// Whether the `origin` of both is one repository of one host, however each reaches it.
    pub fn shares_origin(&self, other: &GitDir) -> bool {
        let (own, its) = (self.origin_address(), other.origin_address());
        own.zip(its).is_some_and(|(own, its)| {
            let same = own.place().is_some_and(|place| its.place() == Some(place));
            same || own.github().is_some_and(|repo| its.github() == Some(repo))
        })
    }

    /// The checkout whose folder its `origin` is.
    fn source(&self) -> Option<GitDir> {
        self.origin_address()?.checkout(self)
    }

    /// The GitHub repository the remote `origin` names in the shared `config`; none without one, or of another host.
    pub fn github_origin(&self) -> Option<Repo> {
        self.origin_address()?.github()
    }

    /// Where the remote `origin` is; none without one.
    pub fn origin_at(&self) -> Option<Origin> {
        let address = self.origin_address()?;
        Some(address.github().map_or(Origin::Elsewhere, Origin::GitHub))
    }

    /// Where the shared `config` says that the remote `origin` is; none without one.
    fn origin_address(&self) -> Option<Address> {
        let config = fs::read_to_string(self.common.join("config")).ok()?;
        let mut lines = config
            .lines()
            .map(str::trim)
            .skip_while(|line| *line != ORIGIN)
            .skip(1);
        let url = lines
            .by_ref()
            .take_while(|line| !line.starts_with('['))
            .find_map(|line| line.strip_prefix("url")?.trim_start().strip_prefix('='))?;
        Some(Address(url.trim().to_owned()))
    }

    /// The commit that the checkout stands at, by its files; none where [`GitDir::commit`] gives none for its branch.
    pub fn head(&self) -> Option<Sha> {
        let head = fs::read_to_string(self.own.join("HEAD")).ok()?;
        match head.trim_end().strip_prefix("ref: ") {
            Some(branch) => self.commit(branch),
            None => head.trim_end().parse().ok(),
        }
    }

    /// The commit a ref every work tree shares names, such as `refs/remotes/origin/main`, from its own file or else
    /// `packed-refs`. None where neither holds a commit id for it: a symbolic ref, an unreadable file, or a ref git
    /// keeps elsewhere.
    pub fn commit(&self, reference: &str) -> Option<Sha> {
        RefFiles(&self.common).commit(reference)
    }
}

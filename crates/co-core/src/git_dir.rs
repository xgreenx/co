//! A checkout's git folders, read from the files git keeps there, so finding the main checkout or a shared ref starts
//! no git process.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use crate::{Repo, Sha};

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
/// A GitHub address of a repository, as a remote's `url` writes it.
static GITHUB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"github\.com[:/]([\w.-]+)/([\w.-]+?)(?:\.git)?/?$").expect("a valid pattern"));

/// A checkout's own folder and the git folder its work trees share, as the checkout's own files name them.
pub struct GitDir {
    top: PathBuf,
    common: PathBuf,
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
        let git = match dot.is_dir() {
            true => dot,
            false => {
                let text = fs::read_to_string(&dot).ok()?;
                let named = text.trim_end().strip_prefix(GITDIR)?;
                fs::canonicalize(top.join(named)).ok()?
            }
        };
        if !git.join("HEAD").is_file() {
            return None;
        }
        let common = match fs::read_to_string(git.join(COMMONDIR)) {
            Ok(text) => fs::canonicalize(git.join(text.trim_end())).ok()?,
            Err(e) if e.kind() == ErrorKind::NotFound => git,
            Err(_) => return None,
        };
        Some(GitDir {
            top: top.to_path_buf(),
            common,
        })
    }

    /// The checkout itself, a linked work tree or a main one: the folder that holds its `.git`.
    pub fn checkout(&self) -> &Path {
        &self.top
    }

    /// Whether both are checkouts of one repository: work trees of one git folder, or clones of one `origin`.
    pub fn same_repository(&self, other: &GitDir) -> bool {
        self.common == other.common || self.origin().is_some_and(|origin| other.origin() == Some(origin))
    }

    /// The main checkout: the folder that holds the shared git folder.
    pub fn main_checkout(&self) -> PathBuf {
        self.common
            .parent()
            .map_or_else(|| self.common.clone(), Path::to_path_buf)
    }

    /// The GitHub repository the remote `origin` names in the shared `config`; none without one, or of another host.
    pub fn origin(&self) -> Option<Repo> {
        let config = fs::read_to_string(self.common.join("config")).ok()?;
        let mut lines = config.lines().map(str::trim).skip_while(|line| *line != ORIGIN).skip(1);
        let url = lines
            .by_ref()
            .take_while(|line| !line.starts_with('['))
            .find_map(|line| line.strip_prefix("url")?.trim_start().strip_prefix('='))?;
        let found = GITHUB.captures(url.trim())?;
        format!("{}/{}", &found[1], &found[2]).parse().ok()
    }

    /// The commit a ref every work tree shares names, such as `refs/remotes/origin/main`, from its own file or else
    /// `packed-refs`. None where neither holds a commit id for it: a symbolic ref, an unreadable file, or a ref git
    /// keeps elsewhere.
    pub fn commit(&self, reference: &str) -> Option<Sha> {
        match fs::read_to_string(self.common.join(reference)) {
            Ok(text) => return text.trim_end().parse().ok(),
            Err(e) if e.kind() != ErrorKind::NotFound => return None,
            Err(_) => {}
        }
        let packed = fs::read_to_string(self.common.join(PACKED_REFS)).ok()?;
        packed.lines().find_map(|line| {
            let (id, name) = line.split_once(' ')?;
            (name == reference).then(|| id.parse().ok())?
        })
    }
}

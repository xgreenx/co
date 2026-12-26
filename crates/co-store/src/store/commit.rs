//! The commit of a write, made by one git from the bytes the write holds: it moves the branch and then the mark, or, where
//! a file only co writes was not its last commit's, neither.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use co_core::{IfThere as _, Say};
use jiff::Timestamp;

use super::files::Blob;
use super::mark::MARK;
use super::write::Change;
use super::{HEADS, Store, StoreError};

/// The mode of a file that no commit has yet.
const PLAIN: &str = "100644";
/// The call that makes the commit. Its objects stand each for itself, as git's own commits leave them, until the
/// publisher packs them.
const IMPORT: [&str; 4] = ["-c", "fastimport.unpackLimit=100", "fast-import", "--quiet"];

/// The files of one commit, and what git says of them at the commit it goes on from.
struct Commit {
    /// Each file with its content before and after.
    changes: Vec<Change>,
    /// The branch's file, which tells whether the branch moved.
    branch: PathBuf,
    /// What git is told first: whose commit it is, what it says and what it goes on from.
    head: Vec<u8>,
}

impl Commit {
    /// The mode of each file that git told in `heard`, and its content's id; none for one that no commit has.
    fn stood(heard: &str) -> impl Iterator<Item = Option<(&str, Blob)>> {
        heard.lines().map(|line| {
            let mut told = line.split_whitespace();
            let (mode, blob) = (told.next()?, told.nth(1)?);
            (mode != "missing").then(|| (mode, Blob::from(blob)))
        })
    }

    /// The first file only co writes that the last commit has otherwise than the write read it, by what git told of each.
    fn edited(&self, heard: &str) -> Option<&str> {
        let stood = Commit::stood(heard).zip(&self.changes);
        let mut owned = stood.filter(|(_, (path, ..))| Store::owned(path));
        let edited = owned.find(|(stood, (_, before, _))| match (stood, before) {
            (None, None) => false,
            (Some((_, blob)), Some(before)) => *blob != Blob::of(Some(before)),
            _ => true,
        });
        edited.map(|(_, (path, ..))| path.as_str())
    }

    /// `path` as git reads it here, whatever letters it has.
    fn quoted(path: &str) -> String {
        let escaped = path.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
        format!("\"{escaped}\"")
    }

    /// What git is told next by what it `heard` from it: whose files these are, then their contents, then, once the branch
    /// moved, the mark. A talk that ends without `done` moves nothing more.
    fn next(&self, heard: &[u8]) -> Say {
        let heard = String::from_utf8_lossy(heard);
        let told = heard.lines().count();
        let files = self.changes.len();
        if told == 0 {
            let mut text = self.head.clone();
            for (path, ..) in &self.changes {
                text.extend(format!("ls {}\n", Commit::quoted(path)).into_bytes());
            }
            return Say::Ask(text, files);
        }
        if told == files {
            if self.edited(&heard).is_some() {
                return Say::Last(Vec::new());
            }
            let mut text = Vec::new();
            for (stood, (path, _, after)) in Commit::stood(&heard).zip(&self.changes) {
                let path = Commit::quoted(path);
                let Some(after) = after else {
                    text.extend(format!("D {path}\n").into_bytes());
                    continue;
                };
                let mode = stood.map_or(PLAIN, |(mode, _)| mode);
                text.extend(format!("M {mode} inline {path}\ndata {}\n", after.len()).into_bytes());
                text.extend(after);
                text.push(b'\n');
            }
            // The branch moves here, and the mark after it: a mark ahead of the branch would stop every write.
            text.extend(b"\ncheckpoint\nget-mark :1\n");
            return Say::Ask(text, 1);
        }
        let moved = fs::read_to_string(&self.branch).ok();
        let new = heard.lines().last();
        Say::Last(match moved.as_deref().map(str::trim) == new {
            true => format!("reset {MARK}\nfrom :1\n\ndone\n").into_bytes(),
            false => Vec::new(),
        })
    }
}

impl Store {
    /// Commits `changes` onto `tip`, the branch's last commit as this write knows it, and moves the mark to the commit;
    /// its id. What it holds is what the write holds: an edit made meanwhile is no part of it, and stays on the disk for
    /// the next write. A file only co writes that was not its last commit's when the write added to it stops the write.
    pub(crate) fn commit(&self, tip: &str, changes: Vec<Change>, message: &str) -> Result<String, StoreError> {
        if !self.git || changes.is_empty() {
            return Ok(tip.to_owned());
        }
        let message = message.trim();
        let mut head = format!("feature done\ncommit {HEADS}\nmark :1\n");
        let _ = write!(
            head,
            "committer {} {} +0000\ndata {}\n{message}\n\nfrom {tip}\n",
            self.committer()?,
            Timestamp::now().as_second(),
            message.len() + 1,
        );
        let commit = Arc::new(Commit {
            changes,
            branch: self.shared_folder()?.join(HEADS),
            head: head.into_bytes(),
        });
        let talk = Arc::clone(&commit);
        let git = self.git_in(&self.root).holding(self.held()?);
        let done = git.talk(&IMPORT, move |heard| talk.next(heard))?;
        self.drop_report(&done.said());
        let heard = String::from_utf8_lossy(&done.stdout).into_owned();
        if let Some(path) = commit.edited(&heard).filter(|_| !done.succeeded()) {
            return Err(StoreError::EditedOutside {
                path: self.root.join(path),
            });
        }
        done.checked()?;
        Ok(heard.lines().last().unwrap_or(tip).to_owned())
    }

    /// Who the commits are by, as git writes them: by the user's own settings, else as git itself names them; asked once.
    pub(crate) fn committer(&self) -> Result<&str, StoreError> {
        if let Some(committer) = self.committer.get() {
            return Ok(committer);
        }
        let mut args: Vec<String> = Vec::new();
        for (key, value) in self.identity() {
            args.extend(["-c".to_owned(), format!("{key}={value}")]);
        }
        args.extend(["var", "GIT_COMMITTER_IDENT"].map(str::to_owned));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let named = self.run(&args, None)?;
        // Its time and its zone stand last.
        let named = named.trim().rsplitn(3, ' ').last().unwrap_or_default().to_owned();
        Ok(self.committer.get_or_init(|| named))
    }

    /// Removes the report that a git leaves in its folder when a talk with it ends early.
    fn drop_report(&self, said: &str) {
        let named = said.lines().find_map(|line| line.split_once("crash report to "));
        let Some((_, path)) = named else { return };
        let report = self.root.join(path.trim());
        let named = report.file_name().and_then(|name| name.to_str());
        if named.is_some_and(|name| name.starts_with("fast_import_crash_"))
            && let Err(error) = fs::remove_file(&report).if_there()
        {
            tracing::debug!(%error, report = %report.display(), "co-store: git's report stays");
        }
    }

    /// The commit the branch stands at.
    pub(crate) fn tip(&self) -> Result<String, StoreError> {
        let branch = self.shared_folder()?.join(HEADS);
        let named = fs::read_to_string(&branch).if_there().map_err(|e| self.io(HEADS, e))?;
        match named {
            Some(commit) => Ok(commit.trim().to_owned()),
            // git packed it.
            None => Ok(self.run(&["rev-parse", "--verify", HEADS], None)?.trim().to_owned()),
        }
    }

    /// The git folder that holds the branches, which a work tree's own folder names.
    pub(crate) fn shared_folder(&self) -> Result<PathBuf, StoreError> {
        let own = self.git_folder()?;
        let named = fs::read_to_string(own.join("commondir")).if_there();
        let named = named.map_err(|e| self.io(".git", e))?;
        Ok(named.map_or(own.clone(), |named| own.join(Path::new(named.trim()))))
    }
}

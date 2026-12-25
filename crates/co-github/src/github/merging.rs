//! What a merge of two commits gives, tried by git in a bare repository: no checkout, no question to GitHub.

use std::path::Path;
use std::time::Duration;
use std::{fs, io};

use crate::github::Result;
use crate::github::process::{Run, Tool};

/// How long one merge may take.
const DEADLINE: Duration = Duration::from_secs(600);

/// What git makes of merging one commit into another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merging {
    /// The tree of the merge.
    Clean(String),
    /// Both sides changed the same files otherwise.
    Conflicts {
        /// The tree git leaves, with both sides' lines in those files.
        tree: String,
        /// The files, as git names them.
        files: Vec<String>,
    },
}

impl Merging {
    /// The `info/attributes` of a repository merges are tried in, which outranks every `.gitattributes`: each file is
    /// stored as its bytes and diffs as text, so no attribute turns its lines into "Binary files differ", a textconv or
    /// a filter's output, and merges by git's three-way merge, so none settles a conflict.
    const ATTRIBUTES: &'static str = "* diff merge -text -eol -filter -ident -working-tree-encoding\n";

    /// Gives the bare repository at `repo` the `info/attributes` merges are tried under, over any `.gitattributes`.
    pub fn prepare(repo: &Path) -> io::Result<()> {
        let info = repo.join("info");
        fs::create_dir_all(&info)?;
        fs::write(info.join("attributes"), Merging::ATTRIBUTES)
    }

    /// Merges `theirs` into `ours` in the bare repository at `repo`, under no setting of the user's. A git that cannot
    /// make the merge is an error, never a conflict.
    pub fn of(repo: &Path, ours: &str, theirs: &str) -> Result<Merging> {
        Merging::tried(repo, &[ours, theirs])
    }

    /// What `git revert -m 1` of `landed` gives on top of `ours`: the way from it back to its first parent.
    pub fn without(repo: &Path, ours: &str, landed: &str) -> Result<Merging> {
        Merging::tried(repo, &[&format!("--merge-base={landed}"), ours, &format!("{landed}^1")])
    }

    fn tried(repo: &Path, sides: &[&str]) -> Result<Merging> {
        let git = Tool::own_git().with_deadline(DEADLINE);
        let args = ["merge-tree", "--write-tree", "--name-only", "--no-messages", "-z"];
        let command = git.command(&[&args[..], sides].concat()).cwd(repo);
        let done = command.within(&git.process)?;
        let mut parts = done.stdout.split('\0').filter(|part| !part.is_empty());
        let tree = parts.next().map(str::to_owned);
        match (done.code, tree) {
            (Some(0), Some(tree)) => Ok(Merging::Clean(tree)),
            (Some(1), Some(tree)) => Ok(Merging::Conflicts {
                tree,
                files: parts.map(str::to_owned).collect(),
            }),
            _ => Err(done.failed(command.line())),
        }
    }
}

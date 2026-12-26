//! What a merge of two commits gives, tried by git in a bare repository: no checkout, no question to GitHub.

use std::{
    fs,
    io,
    path::Path,
    time::Duration,
};

use co_core::Sha;

use crate::github::{
    Result,
    process::{
        Run,
        Tool,
    },
};

/// How long one git may take over its merges.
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
    const ATTRIBUTES: &'static str =
        "* diff merge -text -eol -filter -ident -working-tree-encoding\n";

    /// Gives the bare repository at `repo` the `info/attributes` merges are tried under, over any `.gitattributes`.
    pub fn prepare(repo: &Path) -> io::Result<()> {
        let info = repo.join("info");
        fs::create_dir_all(&info)?;
        fs::write(info.join("attributes"), Merging::ATTRIBUTES)
    }

    /// Merges `theirs` into `ours` in the bare repository at `repo`, under no setting of the user's. A git that cannot
    /// make the merge is an error, never a conflict.
    pub fn of(repo: &Path, ours: &str, theirs: &str) -> Result<Merging> {
        Merging::tried(repo, &[format!("{ours} {theirs}")])?.remove(0)
    }

    /// What git's own revert of the way from `start` to `landed` gives on top of `ours`.
    pub fn without(
        repo: &Path,
        ours: &str,
        (start, landed): (&str, &str),
    ) -> Result<Merging> {
        Merging::tried(repo, &[format!("{landed} -- {ours} {start}")])?.remove(0)
    }

    /// Merges the second into the first of each of `pairs` as [`Merging::of`] does, all in one git; an answer for each,
    /// in their order.
    pub fn all(repo: &Path, pairs: &[(&Sha, &Sha)]) -> Result<Vec<Result<Merging>>> {
        let lines: Vec<String> = pairs
            .iter()
            .map(|(ours, theirs)| format!("{ours} {theirs}"))
            .collect();
        Merging::tried(repo, &lines)
    }

    /// An answer for each of `lines`, a merge as git's `--stdin` takes it. git ends at the first that it cannot make, so
    /// those after it go to another.
    fn tried(repo: &Path, lines: &[String]) -> Result<Vec<Result<Merging>>> {
        let git = Tool::own_git().with_deadline(DEADLINE);
        let mut tried = Vec::with_capacity(lines.len());
        while let Some(left) = lines.get(tried.len()..).filter(|left| !left.is_empty()) {
            let args = [
                "merge-tree",
                "--stdin",
                "--name-only",
                "--no-messages",
                "-z",
            ];
            let command = git.command(&args).cwd(repo).input(left.join("\n") + "\n");
            let done = command.within(&git.process)?;
            let mut parts = done.stdout.split('\0');
            let made = left
                .iter()
                .map_while(|_| Merging::printed(&mut parts))
                .map(Ok);
            tried.extend(made);
            if let Some(line) = lines.get(tried.len()) {
                tried.push(Err(done.failed(format!("{} <<< '{line}'", command.line()))));
            }
        }
        Ok(tried)
    }

    /// The next merge of what git printed: whether it is clean, its tree, its files with a conflict, and an empty part
    /// that ends it. None where git ended before it was through.
    fn printed<'p>(parts: &mut impl Iterator<Item = &'p str>) -> Option<Merging> {
        let (clean, tree) = (parts.next()?, parts.next()?.to_owned());
        let mut files = Vec::new();
        loop {
            match parts.next()? {
                "" => break,
                file => files.push(file.to_owned()),
            }
        }
        match clean {
            "1" => Some(Merging::Clean(tree)),
            "0" => Some(Merging::Conflicts { tree, files }),
            _ => None,
        }
    }
}

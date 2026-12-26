//! The text of a commit's files, as git holds it.

use co_core::{Command, CommandRunner, RunError, Sha};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// How long git may take to read them.
const GIT: Duration = Duration::from_secs(60);

/// The text of each file of a commit, by its path.
pub(crate) type Texts = BTreeMap<String, String>;

/// The path of each file of `commit` in `clone`, one a line; a path with a line's end in it is in quotes.
pub(crate) fn files(clone: &Path, commit: &Sha, runner: &dyn CommandRunner) -> Result<String, RunError> {
    let command = Command::git(["ls-tree", "-r", "--name-only", &commit.to_string()], GIT).cwd(clone);
    let listed = runner.run(&command)?.checked()?.stdout;
    Ok(String::from_utf8_lossy(&listed).into_owned())
}

/// Reads the files of `commit` in `clone`.
pub(crate) fn read<'f>(
    clone: &Path,
    commit: &Sha,
    files: impl IntoIterator<Item = &'f str>,
    runner: &dyn CommandRunner,
) -> Result<Texts, RunError> {
    let files: Vec<&str> = files.into_iter().filter(|file| !file.contains('\n')).collect();
    if files.is_empty() {
        return Ok(Texts::new());
    }
    let asks: String = files.iter().map(|file| format!("{commit}:{file}\n")).collect();
    let command = Command::git(["cat-file", "--batch"], GIT).cwd(clone).input(asks);
    let answered = runner.run(&command)?.checked()?.stdout;
    let (mut texts, mut rest) = (Texts::new(), answered.as_slice());
    for file in files {
        // `<id> blob <size>`, the bytes and a line's end; or `<what was asked> missing`.
        let Some(end) = rest.iter().position(|byte| *byte == b'\n') else {
            break;
        };
        let (head, after) = rest.split_at(end);
        let head = String::from_utf8_lossy(head);
        let size = head
            .rsplit_once(" blob ")
            .and_then(|(_, size)| size.parse::<usize>().ok());
        let after = after.get(1..).unwrap_or_default();
        let Some(bytes) = size.and_then(|size| after.get(..size)) else {
            rest = after;
            continue;
        };
        texts.insert(file.to_owned(), String::from_utf8_lossy(bytes).into_owned());
        rest = after.get(bytes.len() + 1..).unwrap_or_default();
    }
    Ok(texts)
}

//! The text of a commit's files, as git holds it.

use co_core::{
    Command,
    CommandRunner,
    Env,
    RunError,
    Sha,
};
use std::{
    collections::BTreeMap,
    path::Path,
    time::Duration,
};

/// How long git may take to read them.
const GIT: Duration = Duration::from_secs(60);

/// The text of each file of a commit, by its path.
pub(crate) type Texts = BTreeMap<String, String>;

/// The files of a commit in a clone.
pub struct Files<'c> {
    /// The clone, or its git folder.
    pub clone: &'c Path,
    /// The commit.
    pub commit: &'c Sha,
    /// What starts git.
    pub runner: &'c dyn CommandRunner,
}

impl Files<'_> {
    /// The path of each, one a line; a path with a line's end in it is in quotes.
    pub(crate) fn paths(&self) -> Result<String, RunError> {
        let command = Command::git(
            ["ls-tree", "-r", "--name-only", &self.commit.to_string()],
            GIT,
        )
        .cwd(self.clone)
        .env(Env::current().real().for_repo());
        let listed = self.runner.run(&command)?.checked()?.stdout;
        Ok(String::from_utf8_lossy(&listed).into_owned())
    }

    /// The text of each of `files` that the commit holds.
    pub fn texts<'f>(
        &self,
        files: impl IntoIterator<Item = &'f str>,
    ) -> Result<Texts, RunError> {
        let files: Vec<&str> = files
            .into_iter()
            .filter(|file| !file.contains('\n'))
            .collect();
        if files.is_empty() {
            return Ok(Texts::new());
        }
        let asks: String = files
            .iter()
            .map(|file| format!("{}:{file}\n", self.commit))
            .collect();
        let command = Command::git(["cat-file", "--batch"], GIT)
            .cwd(self.clone)
            .env(Env::current().real().for_repo())
            .input(asks);
        let answered = self.runner.run(&command)?.checked()?.stdout;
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
}

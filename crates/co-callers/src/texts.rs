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

/// The most bytes of text that one reader holds of a commit. Git gives a file once for each path that names it, so a small
/// commit may name a lot.
pub(crate) const MOST_TEXT: u64 = 64 << 20;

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
    /// The path of each, as it stands: git ends each with a zero byte, so that it quotes none.
    pub fn paths(&self) -> Result<Vec<String>, RunError> {
        let command = Command::git(
            [
                "ls-tree",
                "-r",
                "-z",
                "--name-only",
                &self.commit.to_string(),
            ],
            GIT,
        )
        .cwd(self.clone)
        .env(Env::current().real().for_repo());
        let listed = self.runner.run(&command)?.checked()?.stdout;
        let paths = listed
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty());
        Ok(paths
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .collect())
    }

    /// What `git cat-file` with `batch` says of each of `files`, in their order.
    fn asked(&self, batch: &str, files: &[&str]) -> Result<Vec<u8>, RunError> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let asks: String = files
            .iter()
            .map(|file| format!("{}:{file}\n", self.commit))
            .collect();
        let command = Command::git(["cat-file", batch], GIT)
            .cwd(self.clone)
            .env(Env::current().real().for_repo())
            .input(asks);
        Ok(self.runner.run(&command)?.checked()?.stdout)
    }

    /// Those of `files` that git can be asked for: a path with a line's end in it is none.
    fn askable<'f>(files: impl IntoIterator<Item = &'f str>) -> Vec<&'f str> {
        let files = files.into_iter();
        files.filter(|file| !file.contains('\n')).collect()
    }

    /// The bytes of each of `files` that the commit holds, without their text.
    pub fn sizes<'f>(
        &self,
        files: impl IntoIterator<Item = &'f str>,
    ) -> Result<BTreeMap<&'f str, u64>, RunError> {
        let files = Files::askable(files);
        let told = self.asked("--batch-check=%(objecttype) %(objectsize)", &files)?;
        let told = String::from_utf8_lossy(&told);
        // `blob <size>`, or `<what was asked> missing`.
        let sizes = files.into_iter().zip(told.lines());
        Ok(sizes
            .filter_map(|(file, told)| Some((file, told.strip_prefix("blob ")?)))
            .filter_map(|(file, size)| Some((file, size.parse().ok()?)))
            .collect())
    }

    /// The text of each of `files` that the commit holds. Its reader holds them all at once: [`Files::sizes`] tells how
    /// much that is.
    pub fn texts<'f>(
        &self,
        files: impl IntoIterator<Item = &'f str>,
    ) -> Result<Texts, RunError> {
        let files = Files::askable(files);
        let answered = self.asked("--batch", &files)?;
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

    /// The same where they take no more than `most` bytes; else none.
    pub(crate) fn texts_within<'f>(
        &self,
        files: impl IntoIterator<Item = &'f str>,
        most: u64,
    ) -> Result<Option<Texts>, RunError> {
        let files = Files::askable(files);
        let sizes = self.sizes(files.iter().copied())?;
        if sizes.values().sum::<u64>() > most {
            return Ok(None);
        }
        self.texts(files).map(Some)
    }
}

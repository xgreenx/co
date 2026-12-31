//! What a command line reads, and where: files at a commit, or as they stand in the folder.

use std::{
    collections::BTreeSet,
    mem,
};

use co_core::Sha;

use crate::cmd::hook::{
    call::ToolInput,
    plain::{
        Line,
        is_file,
    },
    searched::{
        GREP,
        Git,
        SEARCHES,
    },
    values::{
        Valued,
        set_by,
    },
};

/// The programs that print their words, and read no file.
const SILENT: [&str; 2] = ["echo", "printf"];

/// What a line reads, by its words.
#[derive(Default)]
pub(crate) struct Named {
    /// The commits, each as it stands there: one that the line does not tell has its `$` still.
    pub commits: BTreeSet<String>,
    /// The files that it reads at a commit.
    pub at_commit: BTreeSet<String>,
    /// Those that it reads as they stand in the folder.
    pub in_folder: BTreeSet<String>,
    /// Whether it searches at a commit.
    searches_commit: bool,
    /// Whether it searches the files of the folder.
    searches_folder: bool,
    /// The files that a function or a loop of the line is given.
    given: BTreeSet<String>,
    /// Whether one of these reads them at a commit, as `git show "${H}:$1"`.
    takes_given: bool,
}

/// Where a command reads the files that it names alone.
enum Where {
    AtCommit,
    InFolder,
    /// In the function or the loop that it hands them to.
    Given,
    /// It reads none of them as it stands.
    Nowhere,
}

/// `commit` as one spelling: `${H}` is `$H`.
fn spelled(commit: &str) -> String {
    commit.replace(['{', '}'], "")
}

impl Named {
    /// The `file` alone, as it stands in the folder.
    pub(crate) fn in_folder(file: &str) -> Named {
        Named {
            in_folder: BTreeSet::from([file.to_owned()]),
            ..Named::default()
        }
    }

    /// What `valued` reads, whose answer has the `hits`.
    pub(crate) fn of(valued: &Valued, hits: &[Line<'_>]) -> Named {
        let mut named = Named::default();
        for words in &valued.commands {
            let set = words.iter().take_while(|word| set_by(word).is_some());
            let words = words.get(set.count()..).unwrap_or_default();
            named.takes(valued, words, hits);
        }
        let given = mem::take(&mut named.given);
        match named.takes_given {
            true => named.at_commit.extend(given),
            false => named.in_folder.extend(given),
        }
        named
    }

    /// Takes the command of these `words`.
    fn takes(&mut self, valued: &Valued, words: &[String], hits: &[Line<'_>]) {
        let Some(program) = words.first().map(String::as_str) else {
            return;
        };
        if SILENT.contains(&program) {
            return;
        }
        let is_deep = |word: &String| {
            word.starts_with('-') && !word.starts_with("--") && word.contains(['r', 'R'])
        };
        self.searches_folder |= SEARCHES.contains(&program) && words.iter().any(is_deep);
        let gives = program == "for" || valued.functions.contains(program);
        let git = Git::among(words);
        let is_git = git.is_some();
        let reads = match git {
            _ if gives => Where::Given,
            None => Where::InFolder,
            Some(git) if git.command == GREP => {
                let is_hit = |word: &str| hits.iter().any(|hit| hit.commit == Some(word));
                let commits = git.searched_at(is_hit);
                let is_at_commit = !commits.is_empty();
                self.searches_commit |= is_at_commit;
                self.commits.extend(commits.into_iter().map(spelled));
                match is_at_commit {
                    true => Where::AtCommit,
                    false => Where::InFolder,
                }
            }
            // `git show` names its files behind a commit, and another command shows none as it stands.
            Some(_) => Where::Nowhere,
        };
        for word in words.iter().flat_map(|word| ToolInput::split(word)) {
            match word.split_once(':') {
                Some((commit, path)) if is_git || gives => {
                    self.takes_file_at(commit, path);
                }
                None if is_file(word) => self.takes_file(word, &reads),
                _ => {}
            }
        }
    }

    /// Takes `<commit>:<path>`, whose path a function or a loop may be given.
    fn takes_file_at(&mut self, commit: &str, path: &str) {
        if path.starts_with('$') {
            self.takes_given = true;
        } else if is_file(path) {
            self.at_commit.insert(path.to_owned());
        } else {
            return;
        }
        self.commits.insert(spelled(commit));
    }

    fn takes_file(&mut self, file: &str, reads: &Where) {
        let files = match reads {
            Where::AtCommit => &mut self.at_commit,
            Where::InFolder => &mut self.in_folder,
            Where::Given => &mut self.given,
            Where::Nowhere => return,
        };
        files.insert(file.to_owned());
    }

    /// Takes the hashes that stand before the files of `hits`: one alone is what a name stands for whose value the line does not
    /// tell.
    pub(crate) fn takes_hashes(&mut self, hits: &[Line<'_>]) {
        let hashes = hits.iter().filter_map(|hit| hit.commit);
        let hashes: BTreeSet<&str> = hashes
            .filter(|commit| commit.parse::<Sha>().is_ok())
            .collect();
        let is_untold = |commit: &&String| commit.contains('$');
        if hashes.len() == 1 && self.commits.iter().filter(is_untold).count() == 1 {
            self.commits.retain(|commit| !commit.contains('$'));
        }
        self.commits.extend(hashes.into_iter().map(str::to_owned));
    }

    /// Whether it names a file.
    pub(crate) fn has_files(&self) -> bool {
        !(self.at_commit.is_empty() && self.in_folder.is_empty())
    }

    /// Whether a line of the answer that names its file alone is of a search at the commit.
    pub(crate) fn is_searched_at_commit(&self) -> bool {
        self.searches_commit && !self.searches_folder
    }
}

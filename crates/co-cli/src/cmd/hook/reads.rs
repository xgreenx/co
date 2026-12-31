//! What a command line reads, and where: files at a commit, or as they stand in the folder.

use std::{
    collections::BTreeSet,
    mem,
};

use co_core::Globs;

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
        Sought,
        is_like_a_commit,
    },
    values::{
        Typed,
        Valued,
        is_of_name,
        set_by,
    },
};

/// The commands that a look passes over: those whose files are not of this machine, and those of `co` that print code, which
/// know what they printed.
const PASSED_OVER: [&[&str]; 5] = [
    &["ssh"],
    &["docker"],
    &["co", "code"],
    &["co", "pr", "diff"],
    &["co", "pr", "take"],
];
/// The programs that show nothing of a file that they are given.
const SHOW_NOTHING: [&str; 8] =
    ["echo", "printf", "cd", "ls", "mkdir", "test", "[", "sleep"];

/// Whether the shell may put `file`, a path from the clone's top, in the place of `wide`, which it may read in a folder of the
/// clone, or behind a path that leads there. A `*` alone tells nothing: it may be a multiplication.
fn may_be(wide: &str, file: &str) -> bool {
    let mut ways = vec![format!("**/{wide}")];
    if wide.starts_with(['/', '~', '$', '.']) {
        let behind = wide
            .match_indices('/')
            .filter_map(|(at, _)| wide.get(at + 1..));
        ways.extend(behind.map(str::to_owned));
    }
    let ways = ways.into_iter().filter(|way| way != "*" && way != "**/*");
    ways.map(|way| Globs::new(vec![way]))
        .any(|globs| globs.is_ok_and(|globs| globs.holds(file)))
}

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
    /// Whether a command reads a file by a name whose value the line does not tell, as it stands in the folder.
    reads_untold: bool,
    /// The words for which the shell puts files, as `src/*.rs`, that a command reads as they stand in the folder.
    wide: BTreeSet<String>,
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

impl Valued {
    /// Whether a look passes over the line, since it holds one of [`PASSED_OVER`].
    pub(crate) fn is_passed_over(&self) -> bool {
        self.commands.iter().any(|command| {
            let words = command
                .words
                .iter()
                .skip_while(|word| set_by(word).is_some());
            let words: Vec<&str> = words
                .enumerate()
                .map(|(nth, word)| match (nth, word.rsplit_once('/')) {
                    // A program may be named by its path.
                    (0, Some((_, program))) => program,
                    _ => word,
                })
                .collect();
            PASSED_OVER.iter().any(|passed| words.starts_with(passed))
        })
    }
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
        for command in &valued.commands {
            named.takes(valued, command, hits);
        }
        let given = mem::take(&mut named.given);
        match named.takes_given {
            true => named.at_commit.extend(given),
            false => named.in_folder.extend(given),
        }
        // A file that the line does not tell may be each of those that it reads at a commit, and `src/*.rs` each that fits.
        let may_be_read = |file: &&String| {
            named.reads_untold || named.wide.iter().any(|wide| may_be(wide, file))
        };
        let files = named.at_commit.iter().filter(may_be_read);
        let files: Vec<String> = files.cloned().collect();
        named.in_folder.extend(files);
        named
    }

    fn takes(&mut self, valued: &Valued, command: &Typed, hits: &[Line<'_>]) {
        let words = &command.words;
        let set = words.iter().take_while(|word| set_by(word).is_some());
        let words = words.get(set.count()..).unwrap_or_default();
        let Some(program) = words.first().map(String::as_str) else {
            return;
        };
        if SHOW_NOTHING.contains(&program) {
            return;
        }
        let gives = program == "for" || valued.functions.contains(program);
        let git = Git::among(words);
        let is_git = git.is_some();
        let reads = match git {
            _ if gives => Where::Given,
            None => {
                self.takes_program(program, words, command);
                Where::InFolder
            }
            Some(git) if git.command == GREP => {
                let is_hit = |word: &str| hits.iter().any(|hit| hit.commit == Some(word));
                let commits = git.searched_at(is_hit);
                let is_at_commit = !commits.is_empty();
                self.commits.extend(commits.into_iter().map(str::to_owned));
                match is_at_commit {
                    true => {
                        self.searches_commit = true;
                        Where::AtCommit
                    }
                    false => {
                        self.searches_folder = true;
                        Where::InFolder
                    }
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

    /// Takes a program other than git, by what `command` has it read without naming it.
    fn takes_program(&mut self, program: &str, words: &[String], command: &Typed) {
        let is_search = SEARCHES.contains(&program);
        let is_deep = |word: &String| {
            let is_short = word.starts_with('-') && !word.starts_with("--");
            is_short && word.contains(['r', 'R']) || word == "--recursive"
        };
        let is_wide = |word: &str| command.wide.contains(word);
        let files: Vec<&str> = match is_search {
            true => {
                let given = words.iter().skip(1).map(String::as_str);
                let Sought { named, files } = Sought::of(given);
                named.into_iter().chain(files.unwrap_or_default()).collect()
            }
            // Behind an option of another program may stand its value, which is no file unless the shell makes files of it.
            false => words
                .windows(2)
                .filter_map(|pair| match pair {
                    [before, word] if !before.starts_with('-') || is_wide(word) => {
                        Some(word.as_str())
                    }
                    _ => None,
                })
                .collect(),
        };
        let wide = files.iter().filter(|file| is_wide(file));
        let wide: Vec<String> = wide.map(|&file| file.to_owned()).collect();
        let is_of_folder = !wide.is_empty() || program == "rg" && !command.is_piped;
        self.searches_folder |= is_search && (is_of_folder || words.iter().any(is_deep));
        let is_untold = |word: &&str| {
            let name = word.strip_prefix('$');
            name.is_some_and(|name| !name.is_empty() && name.chars().all(is_of_name))
        };
        self.reads_untold |= files.iter().any(is_untold);
        self.wide.extend(wide);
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
        self.commits.insert(commit.to_owned());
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

    /// Takes the commits that stand before the files of `hits`: one alone is what a name stands for whose value the line does not
    /// tell.
    pub(crate) fn takes_hits(&mut self, hits: &[Line<'_>]) {
        let commits = hits.iter().filter_map(|hit| hit.commit);
        let commits: BTreeSet<&str> =
            commits.filter(|commit| is_like_a_commit(commit)).collect();
        let is_untold = |commit: &&String| commit.contains('$');
        if commits.len() == 1 && self.commits.iter().filter(is_untold).count() == 1 {
            self.commits.retain(|commit| !commit.contains('$'));
        }
        self.commits.extend(commits.into_iter().map(str::to_owned));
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

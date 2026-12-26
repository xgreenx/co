//! The paths with a star that a Bash line gives `git grep` for a folder, and the line that searches that folder's files.
//!
//! git holds such a path against whole file names: `'crates/*/src'` names no file, so the search is empty and tells no
//! error. With `/*` behind it the path names each file below the folder.

use co_watch::listed::FirstFew;

use crate::cmd::hook::misread::Simple;

/// How many of a line's paths the member reads.
const NAMED: usize = 5;
/// What makes a part of a path a pattern.
const WILD: [char; 3] = ['*', '?', '['];
/// git's own options that take a value as the word after them.
const VALUED: [&str; 5] = ["--git-dir", "--namespace", "--work-tree", "-C", "-c"];

/// The quoted paths after the `--` of a line's `git grep` that have a star and end at a name without an ending: a
/// folder's. An unquoted one is the shell's to expand, and what stands before `--` may be the pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Starred(Vec<Folder>);

/// One such path.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Folder {
    /// Where it ends in the line.
    end: usize,
    /// The path of the files below it, quoted as it is.
    below: String,
}

impl Starred {
    /// Those of `line`; empty where there is none, or the line does not read to its end.
    pub fn of(line: &str) -> Starred {
        let commands = match line.contains("grep") {
            true => Simple::all(line),
            false => Vec::new(),
        };
        let mut folders: Vec<Folder> = commands.iter().flat_map(Simple::starred).collect();
        folders.sort_unstable_by_key(|folder| folder.end);
        Starred(folders)
    }

    /// Whether the line gives none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `line`, the one it was read from, with the files below each folder beside it: a path that names a file after all
    /// still finds it.
    pub fn put_right(&self, line: &str) -> String {
        let mut whole = line.to_owned();
        for Folder { end, below } in self.0.iter().rev() {
            whole.insert_str(*end, &format!(" {below}"));
        }
        whole
    }

    /// What the member reads of them.
    pub fn told(&self) -> String {
        let mut added: Vec<String> = self.0.iter().map(|folder| format!("`{}`", folder.below)).collect();
        added.dedup();
        format!(
            "In `git grep` a path with a star names files, not a folder, so it also ran with {}.",
            FirstFew::<NAMED>::of(added)
        )
    }
}

impl Simple {
    /// The folders it gives `git grep` by a path with a star, without those whose files it names itself.
    fn starred(&self) -> Vec<Folder> {
        let Some(mut given) = self.given_to("git") else {
            return Vec::new();
        };
        while let Some((word, _)) = given.next() {
            match word.as_str() {
                "grep" => {
                    let paths: Vec<_> = given.skip_while(|(word, _)| *word != "--").collect();
                    let named = |below: &str| paths.iter().any(|(word, _)| *word == below);
                    let folders = paths.iter().filter_map(|(word, end)| Folder::of(word, **end));
                    return folders.filter(|folder| !named(&folder.below)).collect();
                }
                option if VALUED.contains(&option) => drop(given.next()),
                option if option.starts_with('-') => {}
                _ => break,
            }
        }
        Vec::new()
    }
}

impl Folder {
    /// The folder that `word`, which ends at `end`, names by a star.
    fn of(word: &str, end: usize) -> Option<Folder> {
        let quote = word.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        let path = word.strip_prefix(quote)?.strip_suffix(quote)?;
        // Of git's signs before a path, only the one that leaves it out keeps what a star means.
        let plain = path.strip_prefix(":!").or_else(|| path.strip_prefix(":^"));
        let plain = plain.or_else(|| path.strip_prefix(":(exclude)")).unwrap_or(path);
        let (above, name) = plain.trim_end_matches('/').rsplit_once('/')?;
        let folder = !name.contains(WILD) && !name.contains('.') && above.contains(WILD);
        let other = plain.starts_with(':') || path.contains([quote, '$', '`', '\\']);
        (folder && !other).then(|| Folder {
            end,
            below: format!("{quote}{}/*{quote}", path.trim_end_matches('/')),
        })
    }
}

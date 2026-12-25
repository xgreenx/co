//! The `co` commands and options that the company's texts name, each held against this program's command line.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use clap::{Arg, Command};

/// The texts below a checkout that tell a member which command to run: role texts, briefs, cards and the flow. A file
/// or folder that a company lacks is passed over.
const TEXTS: [&str; 7] = [
    "MANAGER.md",
    "agents",
    "build/roles",
    "build/templates",
    "build/briefs",
    "docs/flow.md",
    "docs/flow-steps.md",
];
/// The text of a skill, in each skill's folder.
const SKILL: &str = "SKILL.md";
/// The words a command may stand behind at the start of a shell's command, besides none.
const BEFORE: [&str; 11] = ["&&", "||", "|", ";", "(", "$(", "!", "then", "do", "exec", "time"];

/// The texts that name commands, each with the path it is told by.
pub(crate) struct Texts(Vec<(String, PathBuf)>);

impl Texts {
    /// The checkout `root`'s texts and each skill's below `skills`, in order of their paths.
    pub(crate) fn of(root: &Path, skills: &Path) -> Texts {
        let mut texts = Vec::new();
        for place in TEXTS {
            let mut files = Vec::new();
            Texts::markdown(&root.join(place), &mut files);
            texts.extend(
                files
                    .into_iter()
                    .map(|file| (Texts::relative(&file, root, place), file)),
            );
        }
        let mut folders: Vec<PathBuf> = fs::read_dir(skills)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path().join(SKILL))
            .filter(|file| file.is_file())
            .collect();
        folders.sort();
        texts.extend(folders.into_iter().map(|file| (file.display().to_string(), file)));
        Texts(texts)
    }

    /// Each command or option that a text names and `cli` lacks.
    pub(crate) fn unknown(&self, cli: &Command) -> Vec<Unknown> {
        let mut cli = cli.clone();
        cli.build();
        let mut unknown = Vec::new();
        for (told, file) in &self.0 {
            let Ok(text) = fs::read_to_string(file) else { continue };
            for (number, code) in Texts::code(&text) {
                for named in Named::in_code(code) {
                    if let Some(why) = named.wrong(&cli) {
                        unknown.push(Unknown {
                            file: told.clone(),
                            line: number,
                            named: named.words.join(" "),
                            why,
                        });
                    }
                }
            }
        }
        unknown
    }

    /// Each line of `text` with its number, holding only what stands in code: inside backticks, or in a fenced block.
    fn code(text: &str) -> Vec<(usize, &str)> {
        let mut code = Vec::new();
        let mut fenced = false;
        for (index, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                continue;
            }
            if fenced {
                code.push((index + 1, line));
                continue;
            }
            code.extend(line.split('`').skip(1).step_by(2).map(|span| (index + 1, span)));
        }
        code
    }

    /// The markdown files at `path`, a file or a folder walked whole, in order of their paths.
    fn markdown(path: &Path, files: &mut Vec<PathBuf>) {
        if path.is_file() && path.extension().is_some_and(|ending| ending == "md") {
            files.push(path.to_owned());
            return;
        }
        let mut entries: Vec<PathBuf> = fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        entries.sort();
        for entry in entries {
            Texts::markdown(&entry, files);
        }
    }

    /// `file`'s path below `root`, as a text names it.
    fn relative(file: &Path, root: &Path, place: &str) -> String {
        file.strip_prefix(root)
            .map_or_else(|_| place.to_owned(), |below| below.display().to_string())
    }
}

/// A command or option that a text names and this program lacks.
#[derive(Debug)]
pub(crate) struct Unknown {
    file: String,
    line: usize,
    named: String,
    why: String,
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: `{}`: {}", self.file, self.line, self.named, self.why)
    }
}

/// One `co` command line in a text: its words behind `co`.
struct Named<'a> {
    words: Vec<&'a str>,
}

impl<'a> Named<'a> {
    /// Each command line of `co` in a span of code; one that stands behind a word like `cd` is a folder's name.
    fn in_code(code: &'a str) -> Vec<Named<'a>> {
        let words: Vec<&str> = code.split_whitespace().collect();
        let mut named = Vec::new();
        for (at, word) in words.iter().enumerate() {
            // A brief writes `$co` for the program's path.
            let program = matches!(*word, "co" | "$co" | "${co}") || word.ends_with("bin/co");
            let first = at == 0 || BEFORE.contains(&words[at - 1]) || words[at - 1].contains('=');
            if program && first {
                let line = words[at + 1..]
                    .iter()
                    .take_while(|word| !BEFORE.contains(word) && !word.starts_with('>') && !word.starts_with("2>"))
                    .copied()
                    .collect();
                named.push(Named { words: line });
            }
        }
        named
    }

    /// Why `cli` refuses these words, none where it takes them.
    fn wrong(&self, cli: &Command) -> Option<String> {
        let mut command = cli;
        let mut path = vec![cli.get_name()];
        // A positional argument ends the walk down the commands; options are still asked of the last one.
        let mut positional = false;
        let mut words = self.words.iter();
        while let Some(&word) = words.next() {
            let word = word.trim_end_matches([',', '.', ')', '`']);
            if let Some(long) = word.strip_prefix("--") {
                if long.is_empty() {
                    break;
                }
                let (name, valued) = match long.split_once('=') {
                    Some((name, _)) => (name, true),
                    None => (long, false),
                };
                let Some(arg) = command.get_arguments().find(|arg| arg.longs().any(|one| one == name)) else {
                    return Some(format!("{} has no option --{name}", path.join(" ")));
                };
                if arg.get_action().takes_values() && !valued {
                    words.next();
                }
            } else if !Named::placeholder(word)
                && !positional
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
            {
                match command.find_subcommand(word) {
                    Some(sub) => {
                        command = sub;
                        path.push(sub.get_name());
                    }
                    None if command.has_subcommands()
                        && command.get_positionals().next().is_none()
                        && !command.is_allow_external_subcommands_set() =>
                    {
                        return Some(format!("{} has no command {word}", path.join(" ")));
                    }
                    None => positional = true,
                }
            } else {
                positional = true;
            }
        }
        None
    }

    /// A word that stands for a value the reader fills in: `<task>`, `…`, `$TASK`, `"text"`.
    fn placeholder(word: &str) -> bool {
        word.starts_with(['<', '[', '{', '$', '"', '\'']) || word.contains('…') || word.contains("...")
    }
}

/// The long names an option is called by.
trait Longs {
    fn longs(&self) -> impl Iterator<Item = &str>;
}

impl Longs for Arg {
    fn longs(&self) -> impl Iterator<Item = &str> {
        self.get_long()
            .into_iter()
            .chain(self.get_all_aliases().unwrap_or_default())
    }
}

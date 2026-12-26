//! The `co` commands and options that the company's texts name, each held against this program's command line.

use std::{
    fmt,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use clap::{
    Arg,
    Command,
};

/// The text of a skill, in each skill's folder.
const SKILL: &str = "SKILL.md";
/// The words a command may stand behind at the start of a shell's command, besides none.
const BEFORE: [&str; 11] = [
    "&&", "||", "|", ";", "(", "$(", "!", "then", "do", "exec", "time",
];

/// The texts that name commands, each with the path it is told by.
pub(crate) struct Texts(Vec<(String, PathBuf)>);

impl Texts {
    /// The markdown at each of `places` below the checkout `root`, a file or a folder walked whole, in their order; a
    /// place that is not there, or leads out of the checkout, is passed over: [`Texts::missing`] names it.
    pub(crate) fn of(root: &Path, places: &[String]) -> Texts {
        let mut texts = Vec::new();
        for place in places.iter().filter(|place| Texts::within(root, place)) {
            let mut files = Vec::new();
            Texts::markdown(&root.join(place), &mut files);
            texts.extend(
                files
                    .into_iter()
                    .map(|file| (Texts::relative(&file, root, place), file)),
            );
        }
        Texts(texts)
    }

    /// Each of `places` that is not below the checkout `root`.
    pub(crate) fn missing<'p>(root: &Path, places: &'p [String]) -> Vec<&'p str> {
        places
            .iter()
            .filter(|place| !Texts::within(root, place))
            .map(String::as_str)
            .collect()
    }

    /// The text of each skill below `skills`, in order of their folders.
    pub(crate) fn skills(skills: &Path) -> Texts {
        let mut files: Vec<PathBuf> = fs::read_dir(skills)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path().join(SKILL))
            .filter(|file| file.is_file())
            .collect();
        files.sort();
        Texts(
            files
                .into_iter()
                .map(|file| (file.display().to_string(), file))
                .collect(),
        )
    }

    /// Whether `place` is there below `root`, through no link that leads out of it, as the system resolves both.
    fn within(root: &Path, place: &str) -> bool {
        match (root.join(place).canonicalize(), root.canonicalize()) {
            (Ok(path), Ok(root)) => path.starts_with(root),
            _ => false,
        }
    }

    /// Each command or option that a text names and `cli` lacks.
    pub(crate) fn unknown(&self, cli: &Command) -> Vec<Unknown> {
        let mut cli = cli.clone();
        cli.build();
        let mut unknown = Vec::new();
        for (told, file) in &self.0 {
            let Ok(text) = fs::read_to_string(file) else {
                continue
            };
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
            code.extend(
                line.split('`')
                    .skip(1)
                    .step_by(2)
                    .map(|span| (index + 1, span)),
            );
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
        write!(
            f,
            "{}:{}: `{}`: {}",
            self.file, self.line, self.named, self.why
        )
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
            let program =
                matches!(*word, "co" | "$co" | "${co}") || word.ends_with("bin/co");
            let first =
                at == 0 || BEFORE.contains(&words[at - 1]) || words[at - 1].contains('=');
            if program && first {
                let line = words[at + 1..]
                    .iter()
                    .take_while(|word| {
                        !BEFORE.contains(word)
                            && !word.starts_with('>')
                            && !word.starts_with("2>")
                    })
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
            if command.passes_on() {
                return None;
            }
            let word = word.trim_end_matches([',', '.', ')', '`']);
            if let Some(long) = word.strip_prefix("--") {
                if long.is_empty() {
                    break;
                }
                let (name, valued) = match long.split_once('=') {
                    Some((name, _)) => (name, true),
                    None => (long, false),
                };
                let Some(arg) = command
                    .get_arguments()
                    .find(|arg| arg.longs().any(|one| one == name))
                else {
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
        word.starts_with(['<', '[', '{', '$', '"', '\''])
            || word.contains('…')
            || word.contains("...")
    }
}

/// What a command takes of the words behind it.
trait Takes {
    /// Whether it hands the words from its first argument on to another program, as `co claude` does: they are no
    /// options of co.
    fn passes_on(&self) -> bool;
}

impl Takes for Command {
    fn passes_on(&self) -> bool {
        // A command behind `--`, as `co run add` takes one, ends the walk there; the words before it are co's.
        self.get_positionals()
            .any(|arg| arg.is_trailing_var_arg_set())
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

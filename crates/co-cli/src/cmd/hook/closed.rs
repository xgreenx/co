//! The paths `.claude/settings.json` closes to every session, and the first of them a Bash line names.
//!
//! It judges a line as it is written. A path that no program may reach is closed in the system.

use std::fmt;
use std::fs;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use co_core::shell::{Heredoc, Ran, Script};
use co_core::{Globs, Refusal, pattern};
use regex::Regex;
use serde::Deserialize;

use crate::cmd::hook::heard::{Asked, Inner, SAYS, SHELLS, commands};
use crate::cmd::hook::write::at;

/// The settings in a company's main checkout.
const SETTINGS: &str = ".claude/settings.json";
/// What a path can follow inside a word, as in `--file=PATH`, `@PATH` and `<PATH`.
const LEADS: [char; 7] = ['=', '@', ':', ',', '<', '>', '('];
/// The programs that change or remove each file they name.
const CHANGERS: [&str; 6] = ["mv", "rm", "rmdir", "touch", "truncate", "unlink"];
/// The programs that take the text of a message as an option.
const SPEAKERS: [&str; 3] = ["co", "gh", "git"];
/// The programs whose first bare argument is a pattern.
const SEARCHERS: [&str; 4] = ["egrep", "grep", "rg", "ugrep"];
/// The most words that one word's lists are read as.
const MOST: usize = 256;
/// A path in quotes, in code.
static QUOTED: LazyLock<Regex> = pattern!(r#"["']([^"'\s]*/[^"'\s]*)["']"#);

/// `.claude/settings.json`, the key read here.
#[derive(Default, Deserialize)]
struct Settings {
    #[serde(default)]
    permissions: Permissions,
}

#[derive(Default, Deserialize)]
struct Permissions {
    #[serde(default)]
    deny: Vec<String>,
}

/// One rule that closes paths.
struct Rule {
    /// As the settings spell it.
    spelled: String,
    /// Whether the paths are closed to a read too, not to a change alone.
    reads: bool,
    paths: Globs,
}

/// The closed paths.
pub struct Closed(Vec<Rule>);

/// What a line names of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The path.
    pub path: String,
    /// The rule that closes it, as the settings spell it.
    pub rule: String,
}

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "This command names {}, which `{}` in {SETTINGS} closes to every session. Run it without that path. To leave a \
             folder out of a search, name the folders beside it. What you need from there, ask your lead.",
            self.path, self.rule
        )
    }
}

impl Closed {
    /// Those the settings of the company's checkout `main` close; none without the file.
    pub fn of(main: &Path, home: &Path) -> Result<Closed, Refusal> {
        let file = main.join(SETTINGS);
        let unread = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let settings: Settings = match fs::read_to_string(&file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Settings::default(),
            read => {
                let text = read.map_err(|e| unread(e.to_string()))?;
                serde_json::from_str(&text).map_err(|e| unread(e.to_string()))?
            }
        };
        let rules = settings.permissions.deny.into_iter();
        let rules = rules.filter_map(|spelled| Rule::of(spelled, main, home).transpose());
        Ok(Closed(rules.collect::<Result<_, String>>().map_err(unread)?))
    }

    /// The first closed path that `line`, run in `folder`, reads or changes.
    pub fn named(&self, line: &str, folder: &Path, home: &Path) -> Option<Named> {
        Look {
            closed: self,
            home,
            folder: folder.to_owned(),
        }
        .line(line)
    }
}

impl Rule {
    /// The rule `spelled`; none for one that closes no path.
    fn of(spelled: String, main: &Path, home: &Path) -> Result<Option<Rule>, String> {
        let Some((tool, path)) = spelled.strip_suffix(')').and_then(|rule| rule.split_once('(')) else {
            return Ok(None);
        };
        let reads = match tool {
            "Read" => true,
            "Edit" | "Write" => false,
            _ => return Ok(None),
        };
        let path = match (path.strip_prefix("//"), path.strip_prefix("~/")) {
            (Some(path), _) => Path::new("/").join(path),
            (_, Some(path)) => home.join(path),
            _ => main.join(path.trim_start_matches('/')),
        };
        let path = path.to_string_lossy().into_owned();
        // A folder closed whole is closed under its own name too.
        let folder = path.strip_suffix("/**").map(str::to_owned);
        let paths = folder.into_iter().chain([path]).collect::<Vec<_>>();
        let paths = Globs::try_from(paths).map_err(|e| format!("{spelled}: {e}"))?;
        Ok(Some(Rule { spelled, reads, paths }))
    }
}

/// A look through one line.
struct Look<'c> {
    closed: &'c Closed,
    home: &'c Path,
    /// Where its next command runs.
    folder: PathBuf,
}

impl Look<'_> {
    fn line(&mut self, line: &str) -> Option<Named> {
        let filled = Ran::with_variables(line, &self.home.to_string_lossy());
        let ran = commands(&filled).into_iter().map(|Inner { ran, .. }| ran);
        let named = ran.into_iter().find_map(|ran| self.command(ran));
        let named = named.or_else(|| {
            Script::from(line)
                .heredocs
                .iter()
                .find_map(|heredoc| self.heredoc(heredoc))
        });
        if named.is_some() || Ran::reads_whole(line) {
            return named;
        }
        // Where a quote stays open, each word counts, whatever command it stands in.
        let ends = |c: char| c.is_whitespace() || "\"'`;|&()".contains(c);
        filled.split(ends).find_map(|word| self.word(word, false))
    }

    /// The closed path in what a heredoc hands a shell or an interpreter.
    fn heredoc(&mut self, heredoc: &Heredoc) -> Option<Named> {
        let readers = heredoc.readers();
        if readers.iter().any(Ran::interprets) {
            return self.code(&heredoc.body);
        }
        let run = readers.iter().any(|ran| SHELLS.contains(&ran.program.as_str()));
        run.then(|| self.line(&heredoc.body)).flatten()
    }

    fn command(&mut self, ran: Ran) -> Option<Named> {
        let named = ran.args.iter().map(String::as_str).filter(|arg| !arg.starts_with('-'));
        let named = named.filter(|_| CHANGERS.contains(&ran.program.as_str()));
        let mut changed = ran.written().into_iter().chain(ran.edited()).chain(named);
        if let Some(named) = changed.find_map(|word| self.word(word, true)) {
            return Some(named);
        }
        if let Some(named) = ran.set.iter().find_map(|set| self.word(set, false)) {
            return Some(named);
        }
        let mut searches = SEARCHERS.contains(&ran.program.as_str());
        let speaks = SPEAKERS.contains(&ran.program.as_str());
        let mut before = "";
        for word in &ran.args {
            let said = SAYS.contains(&mem::replace(&mut before, word));
            if speaks && said || !word.starts_with('-') && mem::take(&mut searches) {
                // The text of a message, or a pattern.
                continue;
            }
            let named = match word.contains(char::is_whitespace) {
                true if ran.program == "eval" => self.line(word),
                true => substituted(word).find_map(|line| self.line(line)),
                false => self.word(word, false),
            };
            if named.is_some() {
                return named;
            }
        }
        if ran.program == "cd"
            && let Some(to) = ran.args.first()
        {
            self.folder = at(self.home, &self.folder, to);
        }
        ran.inline().and_then(|code| self.code(&code))
    }

    /// The closed path in the text of a program.
    fn code(&self, code: &str) -> Option<Named> {
        QUOTED.captures_iter(code).find_map(|path| self.path(&path[1], false))
    }

    /// The closed path that `word` is, or that stands in it after a sign such as `=`.
    fn word(&self, word: &str, changes: bool) -> Option<Named> {
        braced(word).iter().find_map(|word| {
            let after = word.char_indices().filter(|(_, c)| LEADS.contains(c));
            let mut starts = [0].into_iter().chain(after.map(|(at, c)| at + c.len_utf8()));
            starts.find_map(|start| self.path(&word[start..], changes))
        })
    }

    fn path(&self, path: &str, changes: bool) -> Option<Named> {
        if path.is_empty() {
            return None;
        }
        let whole = at(self.home, &self.folder, path);
        let whole = whole.to_string_lossy();
        let mut rules = self.closed.0.iter().filter(|rule| rule.reads || changes);
        let rule = rules.find(|rule| rule.paths.holds(&whole))?;
        Some(Named {
            path: path.to_owned(),
            rule: rule.spelled.clone(),
        })
    }
}

/// The words that the lists of `word` make, as `a/b` and `a/c` of `a/{b,c}`: [`MOST`] at most.
fn braced(word: &str) -> Vec<String> {
    let mut open = vec![word.to_owned()];
    let mut whole = Vec::new();
    while let Some(word) = open.pop() {
        match List::of(&word) {
            Some(List { before, items, after }) if open.len() + whole.len() + items.len() <= MOST => {
                open.extend(items.iter().map(|item| format!("{before}{item}{after}")));
            }
            _ => whole.push(word),
        }
    }
    whole
}

/// The first `{…,…}` of a word.
struct List<'w> {
    before: &'w str,
    items: Vec<&'w str>,
    after: &'w str,
}

impl List<'_> {
    fn of(word: &str) -> Option<List<'_>> {
        word.match_indices('{').find_map(|(open, _)| {
            let mut depth = 0;
            let mut items = Vec::new();
            let mut start = open + 1;
            for (at, c) in word[open..].char_indices().map(|(at, c)| (open + at, c)) {
                match c {
                    '{' => depth += 1,
                    ',' if depth == 1 => {
                        items.push(&word[start..at]);
                        start = at + 1;
                    }
                    '}' if depth == 1 => {
                        items.push(&word[start..at]);
                        let (before, after) = (&word[..open], &word[at + 1..]);
                        return (items.len() > 1).then_some(List { before, items, after });
                    }
                    '}' => depth -= 1,
                    _ => {}
                }
            }
            None
        })
    }
}

/// The commands `word` holds in `$(…)` and in backticks.
fn substituted(word: &str) -> impl Iterator<Item = &str> {
    let dollar = word.match_indices("$(").map(|(at, open)| {
        let inner = &word[at + open.len()..];
        let mut depth = 1;
        let end = inner.find(|c| {
            depth += match c {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            depth == 0
        });
        &inner[..end.unwrap_or(inner.len())]
    });
    dollar.chain(word.split('`').skip(1).step_by(2))
}

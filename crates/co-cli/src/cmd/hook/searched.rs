//! `co code` named to a member who searches the code for a name that the index holds: once in a conversation, and again after
//! a compaction.

use std::{
    path::{
        Path,
        PathBuf,
    },
    sync::mpsc,
    thread,
    time::Duration,
    vec,
};

use co_callers::{
    Index,
    Meant,
};
use co_core::{
    Home,
    Refusal,
};

use crate::{
    Company,
    cmd::{
        callers::Here,
        code::Shelves,
        hook::{
            call::ToolCall,
            lines::Lines,
            post::Conversation,
            values::Valued,
            workplace::{
                Shown,
                Workplace,
            },
        },
    },
};

/// The mark of a conversation that knows the command.
const KNOWN: &str = "code.known";
/// What the mark of a name begins with that was looked for and is no item of its own.
const MISSED: &str = "code.missed.";
/// How long the index is looked for: the call's result waits on it, and Claude Code ends the hook after 10 s.
const LOOK: Duration = Duration::from_secs(1);
/// The programs that search files.
pub(crate) const SEARCHES: [&str; 4] = ["grep", "rg", "egrep", "ugrep"];
/// The words before a name where it is defined.
const DEFINES: [&str; 10] = [
    "fn", "struct", "enum", "trait", "impl", "type", "const", "function", "class",
    "contract",
];
/// The options of these programs whose value is the next word, by their last letters or whole.
const VALUED: [&str; 6] = ["A", "B", "C", "m", "t", "g"];
const VALUED_LONG: [&str; 6] = [
    "--after-context",
    "--before-context",
    "--context",
    "--max-count",
    "--type",
    "--glob",
];
/// The command of git that searches.
pub(crate) const GREP: &str = "grep";
/// What the names of commits begin with, beside a hash.
const COMMITS: [&str; 3] = ["HEAD", "origin/", "refs/"];
/// The fewest digits of a hash that git writes.
const SHORT: usize = 7;
/// The options of git before its command whose value is the next word.
const GIT_VALUED: [&str; 2] = ["-C", "-c"];
/// The most names of one search that are looked for.
const MOST: usize = 4;

/// A search of a tool call.
pub trait Searches {
    /// The names that it looks for in files, as code writes them. A search in what another program prints has none.
    fn searched(&self) -> Vec<String>;

    /// Whether it searches files, for whatever text.
    fn searches(&self) -> bool;

    /// Whether it reads code by its name, with `co code`.
    fn reads_by_name(&self) -> bool;

    /// The folder that it works in, by its own words, else `cwd`, where its shell stands.
    fn works_in(&self, cwd: Option<&str>, home: &Home) -> Option<PathBuf>;
}

impl Searches for ToolCall {
    fn searches(&self) -> bool {
        !self.patterns().is_empty()
    }

    fn reads_by_name(&self) -> bool {
        let typed: Vec<&str> = self.tool_input.typed().collect();
        typed
            .windows(2)
            .any(|two| two[0].rsplit('/').next() == Some("co") && two[1] == "code")
    }

    fn searched(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for name in self.patterns().into_iter().flat_map(names_in) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.truncate(MOST);
        names
    }

    fn works_in(&self, cwd: Option<&str>, home: &Home) -> Option<PathBuf> {
        let shown = Workplace::of_call(self, home).and_then(|place| match place.by {
            Shown::Path(path) => Some(path),
            Shown::Named | Shown::Task | Shown::Folder => None,
        });
        // The folder that git itself is given counts before one that the shell went to.
        let valued = self.tool_input.valued();
        let given = valued
            .gits()
            .find_map(|git| Workplace::path(git.folder?, home));
        let path = given.or(shown).or_else(|| cwd.map(PathBuf::from))?;
        path.ancestors()
            .find(|part| part.is_dir())
            .map(Path::to_owned)
    }
}

/// What a search is given behind its options and its pattern.
#[derive(Default)]
pub(crate) struct Sought<'w> {
    /// The words before `--`: files, and commits for git.
    pub named: Vec<&'w str>,
    /// The files behind `--`; none without it.
    pub files: Option<Vec<&'w str>>,
}

impl<'w> Sought<'w> {
    /// That of the `words` behind the program.
    pub(crate) fn of(mut words: impl Iterator<Item = &'w str>) -> Sought<'w> {
        let mut has_pattern = false;
        let mut sought = Sought::default();
        while let Some(word) = words.next() {
            match (word, &mut sought.files) {
                ("--", None) => sought.files = Some(Vec::new()),
                (_, None) if word.starts_with('-') => {
                    // `-e` names the pattern.
                    let names = !word.starts_with("--") && word.ends_with('e');
                    has_pattern |= names;
                    if names || is_valued(word) {
                        words.next();
                    }
                }
                _ if !has_pattern => has_pattern = true,
                (_, Some(files)) => files.push(word),
                (_, None) => sought.named.push(word),
            }
        }
        sought
    }
}

/// A call of git.
pub(crate) struct Git<'w> {
    /// The folder that `-C` names.
    folder: Option<&'w str>,
    /// Its command.
    pub command: &'w str,
    /// The words behind that.
    words: vec::IntoIter<&'w str>,
}

impl<'w> Git<'w> {
    /// The one among the `words` of a command.
    pub(crate) fn among(words: &'w [String]) -> Option<Git<'w>> {
        let words = words.iter().map(String::as_str);
        let behind = words.skip_while(|word| *word != "git").skip(1);
        Git::of(behind.collect::<Vec<_>>().into_iter())
    }

    /// The one whose `words` stand behind `git`.
    fn of(mut words: vec::IntoIter<&'w str>) -> Option<Git<'w>> {
        let mut folder = None;
        loop {
            let word = words.next()?;
            if !word.starts_with('-') {
                return Some(Git {
                    folder,
                    command: word,
                    words,
                });
            }
            if GIT_VALUED.contains(&word) {
                let value = words.next();
                folder = value.filter(|_| word == "-C").or(folder);
            }
        }
    }

    /// The words of a `git grep` that may name a commit: those between its pattern and `--`. Without that, nothing tells one from
    /// a folder, but its form or `is_commit`.
    pub(crate) fn searched_at(self, is_commit: impl Fn(&str) -> bool) -> Vec<&'w str> {
        let Sought {
            named: mut commits,
            files,
        } = Sought::of(self.words);
        if files.is_some() {
            return commits;
        }
        commits.retain(|word| is_like_a_commit(word) || is_commit(word));
        commits
    }
}

/// Whether `word` has the form of a commit, or is a name whose value nobody knows.
pub(crate) fn is_like_a_commit(word: &str) -> bool {
    let is_sha = word.len() >= SHORT && word.chars().all(|sign| sign.is_ascii_hexdigit());
    is_sha || word.contains('$') || COMMITS.iter().any(|begins| word.starts_with(begins))
}

/// Whether the value of the option `word` of a search is the next word.
fn is_valued(word: &str) -> bool {
    let is_short = !word.starts_with("--");
    let takes = |letter: &&str| is_short && word.ends_with(*letter);
    VALUED_LONG.contains(&word) || VALUED.iter().any(takes)
}

impl Valued {
    /// The calls of git that show what files hold.
    fn gits(&self) -> impl Iterator<Item = Git<'_>> {
        let calls = self.commands.iter();
        let calls = calls.filter_map(|command| Git::among(&command.words));
        calls.filter(|git| ["show", GREP].contains(&git.command))
    }
}

impl ToolCall {
    /// What it searches files for, each search of it.
    fn patterns(&self) -> Vec<&str> {
        match &*self.tool_name {
            "Grep" => self.tool_input.pattern.as_deref().into_iter().collect(),
            "Bash" => {
                let line = self.tool_input.command.as_deref().unwrap_or_default();
                let line = line.split("<<").next().unwrap_or_default();
                line.split([';', '&', '\n']).filter_map(pattern).collect()
            }
            _ => Vec::new(),
        }
    }
}

/// What `command` searches files for; none where it is no search, or searches what a program before it prints.
fn pattern(command: &str) -> Option<&str> {
    let command = command.trim_start();
    let mut words = command.split_whitespace().collect::<Vec<_>>().into_iter();
    let mut program = words.next()?;
    if program == "git" {
        let git = Git::of(words)?;
        program = git.command;
        words = git.words;
    }
    if !SEARCHES.contains(&program.rsplit('/').next()?) {
        return None;
    }
    let first = loop {
        let word = words.next()?;
        if !word.starts_with('-') {
            break word;
        }
        if is_valued(word) {
            words.next();
        }
    };
    // The word stands in the command: from there on up to its closing quote.
    let from = first.as_ptr().addr() - command.as_ptr().addr();
    let rest = command.get(from..)?;
    match rest.chars().next()? {
        quote @ ('"' | '\'') => rest.get(1..)?.split(quote).next(),
        _ => Some(first),
    }
}

/// The names in the regular expression `pattern` that only code has: of several parts, with a sign or a capital in them, or
/// behind a word that defines one.
fn names_in(pattern: &str) -> Vec<String> {
    let mut names = Vec::new();
    for way in pattern.split('|') {
        let is_around = |c: char| "\\()^$".contains(c);
        // An expression may ask for the ends of a word.
        let way = way.trim_start_matches("\\b").trim_start_matches(is_around);
        let way = way.trim_end_matches(is_around).trim_end_matches("\\b");
        let mut words = way.split_whitespace().peekable();
        let mut is_defined = false;
        let leads = |word: &&str| {
            DEFINES.contains(word) || *word == "pub" || word.starts_with("pub(")
        };
        while words.next_if(leads).is_some() {
            is_defined = true;
        }
        let (Some(name), None) = (words.next(), words.next()) else {
            continue;
        };
        let name = name.trim_end_matches(|c: char| "\\(<{.*".contains(c));
        let is_name = name.len() > 2
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name
                .split("::")
                .all(|part| !part.is_empty() && part.chars().all(is_sign));
        let is_code = is_defined
            || name.contains("::")
            || name.trim_matches('_').contains('_')
            || name.chars().any(char::is_uppercase)
                && name.chars().any(char::is_lowercase);
        if is_name && is_code {
            names.push(name.to_owned());
        }
    }
    names
}

fn is_sign(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Here {
    /// The first of `names` that is one item alone in the last index of the clone, in the daemon's folder `state`; none past
    /// [`LOOK`], or where nothing reads, logged.
    fn one_item(self, state: PathBuf, names: Vec<String>) -> Option<String> {
        let (tells, told) = mpsc::channel();
        thread::spawn(move || {
            let look = || -> Result<Option<String>, Refusal> {
                let index = Shelves::of(&self, &state, None).last()?;
                let is_one = |index: &Index, name: &str| {
                    matches!(index.meant(name, None), Meant::One(..))
                };
                Ok(index.and_then(|index| {
                    names.into_iter().find(|name| is_one(&index, name))
                }))
            };
            // Past the time nobody listens.
            drop(tells.send(look()));
        });
        match told.recv_timeout(LOOK) {
            Ok(Ok(name)) => name,
            Ok(Err(error)) => {
                tracing::debug!(%error, "co hook: no index tells the searched names");
                None
            }
            Err(error) => {
                tracing::debug!(%error, "co hook: the searched names were not found in time");
                None
            }
        }
    }
}

impl Lines {
    /// The line that names `co code`, where `call` searches the clone that it works in for a name which is one item of its index, and
    /// `conversation` was not told and never used it. One that does not `fit` waits for a later search. A name that was not found
    /// is looked for once.
    pub(crate) fn names_code(
        &self,
        company: &Company<'_>,
        conversation: &Conversation,
        (call, cwd): (&ToolCall, Option<&str>),
        (home, fits): (&Home, impl FnOnce(&str) -> bool),
    ) -> Option<String> {
        if call.reads_by_name() {
            self.marks(conversation, KNOWN);
            return None;
        }
        let mut names = call.searched();
        let missed = |name: &str| format!("{MISSED}{name}");
        names.retain(|name| !self.is_marked(conversation, &missed(name)));
        if names.is_empty() || self.is_marked(conversation, KNOWN) {
            return None;
        }
        let folder = call.works_in(cwd, home)?;
        let here = Here::of(&folder, &company.records_home().ok()?).ok()?;
        let Some(name) = here.one_item(company.state_dir().ok()?, names.clone()) else {
            for name in &names {
                self.marks(conversation, &missed(name));
            }
            return None;
        };
        self.tells_code(conversation, &name, fits)
    }

    /// The line that names `co code` to who searched for `name`, which is one item of an index, where `conversation` does not know the
    /// command. One that does not `fit` waits for a later search.
    pub(crate) fn tells_code(
        &self,
        conversation: &Conversation,
        name: &str,
        fits: impl FnOnce(&str) -> bool,
    ) -> Option<String> {
        if self.is_marked(conversation, KNOWN) {
            return None;
        }
        let line = format!(
            "`co code {name}`, typed in the clone, prints it whole with the places that call it, in one call. `--in <file or \
             folder>` looks there alone, for a text too, and `--around` adds its types and its tests. It takes several names, \
             and of a long file it prints the outline."
        );
        (fits(&line) && self.marks(conversation, KNOWN)).then_some(line)
    }

    /// Whether the mark `what` of `conversation` is new, now that it stands; one that does not write is logged, and is none.
    fn marks(&self, conversation: &Conversation, what: &str) -> bool {
        self.mark(conversation, what).unwrap_or_else(|error| {
            tracing::warn!(%error, what, "co hook: a mark of `co code` did not write");
            false
        })
    }
}

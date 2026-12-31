//! `co code` named to a member who searches the code for a name that the index holds: once in a conversation, and again after
//! a compaction.

use std::path::{
    Path,
    PathBuf,
};

use co_core::Home;

use crate::{
    Company,
    cmd::{
        code::Indexed,
        hook::{
            call::ToolCall,
            lines::Lines,
            post::Conversation,
            workplace::{
                Shown,
                Workplace,
            },
        },
    },
};

/// The mark of a conversation that knows the command.
const KNOWN: &str = "code.known";
/// The programs that search files.
const SEARCHES: [&str; 4] = ["grep", "rg", "egrep", "ugrep"];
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
/// The most names of one search that are looked for.
const MOST: usize = 4;

/// A search of a tool call.
pub trait Searches {
    /// The names that it looks for in files, as code writes them. A search in what another program prints has none.
    fn searched(&self) -> Vec<String>;

    /// The folder that it works in, by its own words, else `cwd`, where its shell stands.
    fn works_in(&self, cwd: Option<&str>, home: &Home) -> Option<PathBuf>;
}

impl Searches for ToolCall {
    fn searched(&self) -> Vec<String> {
        let patterns: Vec<&str> = match &*self.tool_name {
            "Grep" => self.tool_input.pattern.as_deref().into_iter().collect(),
            "Bash" => {
                let line = self.tool_input.command.as_deref().unwrap_or_default();
                let line = line.split("<<").next().unwrap_or_default();
                line.split([';', '&', '\n']).filter_map(pattern).collect()
            }
            _ => Vec::new(),
        };
        let mut names: Vec<String> = Vec::new();
        for name in patterns.into_iter().flat_map(names_in) {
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
        let path = shown.or_else(|| cwd.map(PathBuf::from))?;
        path.ancestors()
            .find(|part| part.is_dir())
            .map(Path::to_owned)
    }
}

/// What `command` searches files for; none where it is no search, or searches what a program before it prints.
fn pattern(command: &str) -> Option<&str> {
    let command = command.trim_start();
    let mut words = command.split_whitespace();
    let mut program = words.next()?;
    if program == "git" {
        program = words.find(|word| SEARCHES.contains(word))?;
    }
    if !SEARCHES.contains(&program.rsplit('/').next()?) {
        return None;
    }
    let first = loop {
        let word = words.next()?;
        if !word.starts_with('-') {
            break word;
        }
        let is_short = !word.starts_with("--");
        let takes = |letter: &&str| is_short && word.ends_with(*letter);
        if VALUED_LONG.contains(&word) || VALUED.iter().any(takes) {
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

impl Lines {
    /// The line that names `co code`, where `call` searches the clone that it works in for a name which its index holds, and
    /// `conversation` was not told and never used it. One that does not `fit` waits for a later search. What does not read says
    /// nothing, logged.
    pub(crate) fn names_code(
        &self,
        company: &Company<'_>,
        conversation: &Conversation,
        (call, cwd): (&ToolCall, Option<&str>),
        (home, fits): (&Home, impl FnOnce(&str) -> bool),
    ) -> Option<String> {
        let typed: Vec<&str> = call.tool_input.typed().collect();
        let uses = typed
            .windows(2)
            .any(|two| two[0].rsplit('/').next() == Some("co") && two[1] == "code");
        let names = call.searched();
        if !uses && (names.is_empty() || self.is_marked(conversation, KNOWN)) {
            return None;
        }
        if uses {
            self.knows_code(conversation);
            return None;
        }
        let folder = call.works_in(cwd, home)?;
        let indexed = Indexed::at(&folder, None, company, |_| None)
            .inspect_err(|error| {
                tracing::debug!(%error, "co hook: no index tells the searched names");
            })
            .ok()??;
        self.tells_code(conversation, &indexed.knows(&names)?, fits)
    }

    /// The line that names `co code` to who searched for `name`, which an index holds, where `conversation` does not know the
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
             and of a file it prints the outline."
        );
        (fits(&line) && self.knows_code(conversation)).then_some(line)
    }

    /// Notes that `conversation` knows the command, and says whether that is new.
    fn knows_code(&self, conversation: &Conversation) -> bool {
        self.mark(conversation, KNOWN).unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook: the mark of `co code` did not write");
            false
        })
    }
}

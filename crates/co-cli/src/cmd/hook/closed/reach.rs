//! Which commands of a line hand the names they print to one that deletes them: those of its own pipe or loop, and
//! those that fill a variable it deletes by.

use std::{
    collections::BTreeSet,
    sync::LazyLock,
};

use co_core::pattern;
use co_usage::shell::Ran;
use regex::Regex;

use super::{
    REMOVERS,
    deletes,
    started_on_names,
};

/// The words that open a statement of several, each closed by one of [`CLOSES`].
const OPENS: [&str; 7] = ["{", "for", "if", "repeat", "select", "until", "while"];
const CLOSES: [&str; 3] = ["done", "fi", "}"];
/// The words behind which the next is a command as well.
const BEFORE: [&str; 10] = [
    "!", "do", "elif", "else", "if", "then", "time", "until", "while", "{",
];
/// The words that open what is not read here.
const UNREAD: [&str; 3] = ["case", "coproc", "function"];
/// A variable read, by its name.
static READ: LazyLock<Regex> = pattern!(r"\$\{?[#!=^~]*(\w+|[@*])");

/// A loop's own variables: that of a `for` with the list it goes through, and those that a `read` fills.
static BINDS: LazyLock<Regex> =
    pattern!(r"\b(?:(?:for|select)\s+(\w+)\s+in\b([^;\n]*)|read\s+([^;&|<>\n]*))");

/// A statement of a line.
#[derive(Debug)]
pub(crate) struct Statement {
    text: String,
    /// How many commands it runs, by the way a line is read.
    commands: usize,
    /// Whether a name that a pipe or a loop of it hands on is deleted.
    pub(crate) handed: bool,
    /// Whether what a command inside its words prints is.
    pub(crate) inner: bool,
}

/// The statements of a line.
#[derive(Debug)]
pub(crate) struct Reach(Vec<Statement>);

impl Reach {
    /// The statements of `filled`, which is `whole_line` without its heredocs. `all` are its commands, as `read` gives
    /// them. A line that is not told apart for sure is one statement.
    pub(crate) fn of(
        whole_line: &str,
        filled: &str,
        all: &[Ran],
        read: impl Fn(&str) -> Vec<Ran>,
    ) -> Reach {
        let line = Ran::without_heredocs(filled);
        let apart = statements(&line).map(|parts| {
            parts
                .into_iter()
                .map(|part| (part, read(part)))
                .collect::<Vec<_>>()
        });
        let alike = |(one, other): (&Ran, &Ran)| {
            one.program == other.program && one.args == other.args
        };
        let whole = |parts: &Vec<(&str, Vec<Ran>)>| {
            let commands = parts.iter().flat_map(|(_, commands)| commands);
            commands.clone().count() == all.len() && commands.zip(all).all(alike)
        };
        let parts = apart
            .filter(whole)
            .unwrap_or_else(|| vec![(&line, all.to_vec())]);
        // From the last on: the variables that a deletion behind them takes its names from.
        let mut wanted = BTreeSet::new();
        let hidden = all.iter().any(hides_names);
        let mut statements = Vec::new();
        for (text, commands) in parts.iter().rev() {
            let filled_here =
                hidden || wanted.iter().any(|name: &String| mentions(text, name));
            let mut inner = filled_here;
            let own = bound_in(text);
            let from_before = |name: &&str| !own.contains(name);
            for arg in commands
                .iter()
                .filter(|ran| deletes(ran))
                .flat_map(|ran| &ran.args)
            {
                // The numbers of a process name no file that another command printed.
                let arg = arg.replace("$$", "").replace("$!", "");
                let names = read_in(&arg).collect::<Vec<_>>();
                // A sign without a name opens a command.
                inner |= arg.contains('`') || arg.matches('$').count() > names.len();
                inner |= names
                    .iter()
                    .any(|name| is_given(name) || mentions(text, name));
                wanted.extend(names.into_iter().filter(from_before).map(str::to_owned));
            }
            let loops = commands.iter().any(|ran| ran.program == "read");
            let handed = filled_here
                || loops && inner
                || commands
                    .iter()
                    .flat_map(started_on_names)
                    .any(|ran| deletes(&ran));
            if inner || handed {
                // A heredoc's text stands in no statement.
                let from = if whole_line.contains("<<") {
                    whole_line
                } else {
                    text
                };
                wanted.extend(read_in(from).filter(from_before).map(str::to_owned));
            }
            // The command that sets those that have no name of their own.
            if wanted.iter().any(|name| is_given(name)) {
                wanted.extend(["read", "set"].map(str::to_owned));
            }
            statements.push(Statement {
                text: (*text).to_owned(),
                commands: commands.len(),
                handed,
                inner,
            });
        }
        statements.reverse();
        Reach(statements)
    }

    /// Whether names that the command at the place `at` of the line prints into its pipe are deleted.
    pub(crate) fn handed(&self, at: usize) -> bool {
        let mut left = at;
        let own = self.0.iter().find(|statement| {
            let holds = left < statement.commands;
            left = left.saturating_sub(statement.commands);
            holds
        });
        own.is_none_or(|statement| statement.handed)
    }

    /// Whether what `line`, which stands inside the words of a command, prints is deleted.
    pub(crate) fn inner(&self, line: &str) -> bool {
        let mut own = self
            .0
            .iter()
            .filter(|statement| statement.text.contains(line))
            .peekable();
        // One in a heredoc stands in no statement.
        own.peek().is_none() || own.any(|statement| statement.inner || statement.handed)
    }
}

/// Whether the names that `ran` deletes can't be followed: by a variable that another names, or a text run as a line.
pub(crate) fn hides_names(ran: &Ran) -> bool {
    let of_another = |arg: &String| arg.contains("${!") || arg.contains("${(");
    let removes =
        |word: &str| REMOVERS.contains(&word.rsplit('/').next().unwrap_or_default());
    match ran.program == "eval" {
        true => ran
            .args
            .iter()
            .flat_map(|arg| arg.split_whitespace())
            .any(removes),
        false => deletes(ran) && ran.args.iter().any(of_another),
    }
}

/// The variables that `text` reads.
fn read_in(text: &str) -> impl Iterator<Item = &str> {
    READ.captures_iter(text)
        .map(|name| name.extract::<1>().1[0])
}

/// The variables that a loop of `text` sets anew, so that none keeps what an earlier statement put there.
fn bound_in(text: &str) -> BTreeSet<&str> {
    let mut bound = BTreeSet::new();
    for loops in BINDS.captures_iter(text) {
        let list = loops.get(2).map_or("", |list| list.as_str());
        let name = loops.get(1).map(|name| name.as_str());
        bound.extend(name.filter(|name| read_in(list).all(|read| read != *name)));
        bound.extend(
            loops
                .get(3)
                .into_iter()
                .flat_map(|names| names.as_str().split_whitespace()),
        );
    }
    bound
}

/// Whether the shell sets `name` by itself, as `$1`, `$@` and `$REPLY`.
fn is_given(name: &str) -> bool {
    name == "REPLY" || !name.starts_with(char::is_alphabetic) && !name.starts_with('_')
}

/// Whether `text` holds `name` other than to read it.
fn mentions(text: &str, name: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).any(|(at, _)| {
        let before = &text[..at];
        !before.ends_with(part)
            && !before.ends_with('$')
            && !before.ends_with("${")
            && !text[at + name.len()..].starts_with(part)
    })
}

/// The statements of `line`, a loop or a condition with all in it as one, and so is a pipe; none where the end of one
/// can't be told.
fn statements(line: &str) -> Option<Vec<&str>> {
    let mut found = Vec::new();
    // What is open: a quote, a bracket or a backtick, by the sign that closes it.
    let mut open: Vec<char> = Vec::new();
    let mut deep = 0_usize;
    let mut begins = 0;
    // Where the word that is read began, and whether it can be a command.
    let mut word = None;
    let mut commands = true;
    // Whether a pipe waits for its next command, on the next line too.
    let mut pipes = false;
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let last = open.last().copied();
        if c == '\\' && last != Some('\'') {
            if chars.next().is_some_and(|(_, next)| next == '\n') {
                continue;
            }
            word = word.or(Some(at));
            continue;
        }
        if last == Some(c) {
            open.pop();
            continue;
        }
        if matches!(last, Some('\'')) || last == Some('"') && !matches!(c, '`' | '$') {
            continue;
        }
        let next = chars.peek().map(|(_, next)| *next);
        match c {
            '$' if next == Some('(') => {
                chars.next();
                open.push(')');
                word = word.or(Some(at));
                continue;
            }
            '$' => {
                word = word.or(Some(at));
                continue;
            }
            '`' | '"' | '\'' => {
                open.push(c);
                word = word.or(Some(at));
                continue;
            }
            '(' => {
                // A function runs where its name stands.
                if next == Some(')') {
                    return None;
                }
                open.push(')');
                word = word.or(Some(at));
                continue;
            }
            '#' if open.is_empty() && word.is_none() => {
                while chars.next_if(|(_, next)| *next != '\n').is_some() {}
                continue;
            }
            _ if !open.is_empty() => continue,
            _ => {}
        }
        let before = line[..at].chars().next_back();
        let redirects = matches!(c, '&' | '|')
            && (matches!(before, Some('>' | '<')) || c == '&' && next == Some('>'));
        let ends = matches!(c, ';' | '\n' | '&' | '|') && !redirects;
        if !ends && !c.is_whitespace() {
            word = word.or(Some(at));
            continue;
        }
        let read = word.take();
        pipes &= read.is_none();
        if let Some(from) = read.filter(|_| commands) {
            let word = &line[from..at];
            if UNREAD.contains(&word) {
                return None;
            }
            deep = (deep + usize::from(OPENS.contains(&word)))
                .checked_sub(usize::from(CLOSES.contains(&word)))?;
            commands = BEFORE.contains(&word);
        }
        if !ends || pipes && c == '\n' {
            continue;
        }
        commands = true;
        let twice = chars.next_if(|(_, next)| *next == c && c != '\n').is_some();
        pipes = c == '|' && !twice;
        if pipes {
            // `|&` is a pipe as well.
            chars.next_if(|(_, next)| *next == '&');
        }
        if deep == 0 && (c != '|' || twice) {
            let to = at + if twice { 2 } else { 1 };
            found.push(&line[begins..to]);
            begins = to;
        }
    }
    if let Some(from) = word.filter(|_| commands) {
        deep = deep.checked_sub(usize::from(CLOSES.contains(&&line[from..])))?;
    }
    if deep > 0 || !open.is_empty() {
        return None;
    }
    found.push(&line[begins..]);
    Some(found)
}

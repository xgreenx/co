//! Which commands of a line hand the names they print to one that deletes them: those of its own pipe or loop, and those
//! that fill a variable it deletes by.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use co_core::pattern;
use co_usage::shell::Ran;
use regex::Regex;

use super::{deletes, started_on_names};

/// The words that open a statement of several, each closed by one of [`CLOSES`].
const OPENS: [&str; 7] = ["{", "for", "if", "repeat", "select", "until", "while"];
const CLOSES: [&str; 3] = ["done", "fi", "}"];
/// The words behind which the next is a command as well.
const BEFORE: [&str; 10] = ["!", "do", "elif", "else", "if", "then", "time", "until", "while", "{"];
/// The words that open what is not read here.
const UNREAD: [&str; 3] = ["case", "coproc", "function"];
/// A variable read, by its name.
static READ: LazyLock<Regex> = pattern!(r"\$\{?[#!=^~]*(\w+|[@*])");
/// What sets a variable of that name for the commands of its own statement.
static SETS: LazyLock<Regex> = pattern!(r"(?:^|[\s;&|(])(?:(?:for|select)\s+(\w+)\b|read\s+([^;&|<>\n]*)|(\w+)\+?=)");

/// A statement of a line.
#[derive(Debug)]
pub(super) struct Statement {
    text: String,
    /// How many commands it runs, by the way a line is read.
    commands: usize,
    /// Whether a name that a pipe or a loop of it hands on is deleted.
    pub(super) handed: bool,
    /// Whether what a command inside its words prints is.
    pub(super) inner: bool,
}

/// The statements of a line.
#[derive(Debug)]
pub(super) struct Reach(Vec<Statement>);

impl Reach {
    /// The statements of `filled`, whose commands `all` are, as `read` gives them. A line that is not told apart for
    /// sure is one.
    pub(super) fn of(filled: &str, all: &[Ran], read: impl Fn(&str) -> Vec<Ran>) -> Reach {
        let line = Ran::without_heredocs(filled);
        let apart = statements(&line).map(|parts| parts.into_iter().map(|part| (part, read(part))).collect::<Vec<_>>());
        let alike = |(one, other): (&Ran, &Ran)| one.program == other.program && one.args == other.args;
        let whole = |parts: &Vec<(&str, Vec<Ran>)>| {
            let commands = parts.iter().flat_map(|(_, commands)| commands);
            commands.clone().count() == all.len() && commands.zip(all).all(alike)
        };
        let parts = apart.filter(whole).unwrap_or_else(|| vec![(&line, all.to_vec())]);
        let own = |text: &str| -> BTreeSet<String> {
            let names = SETS.captures_iter(text).flat_map(|sets| {
                let names = sets.iter().skip(1).flatten().map(|names| names.as_str().to_owned());
                names.collect::<Vec<_>>()
            });
            names
                .flat_map(|names| names.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
                .collect()
        };
        let mut statements = Vec::new();
        for (at, (text, commands)) in parts.iter().enumerate() {
            let mut inner = false;
            for arg in commands.iter().filter(|ran| deletes(ran)).flat_map(|ran| &ran.args) {
                // The numbers of a process name no file that another command printed.
                let arg = &arg.replace("$$", "").replace("$!", "");
                let read = READ.captures_iter(arg).map(|name| name.extract::<1>().1[0]);
                let mut unnamed = arg.contains('`');
                let mut signs = arg.matches('$').count();
                for name in read {
                    signs -= 1;
                    // The shell sets those that no line does.
                    let given = name.starts_with(|c: char| !c.is_alphabetic()) || name == "REPLY";
                    unnamed |= given || mentions(text, name);
                    if given || own(text).contains(name) {
                        continue;
                    }
                    let before = parts.iter().take(at).map(|(before, _)| *before);
                    for (statement, _) in statements
                        .iter_mut()
                        .zip(before)
                        .filter(|(_, text)| mentions(text, name))
                    {
                        let Statement { handed, inner, .. }: &mut Statement = statement;
                        (*handed, *inner) = (true, true);
                    }
                }
                inner |= unnamed || signs > 0;
            }
            let loops = commands.iter().any(|ran| ran.program == "read");
            statements.push(Statement {
                text: (*text).to_owned(),
                commands: commands.len(),
                handed: loops && inner || commands.iter().flat_map(started_on_names).any(|ran| deletes(&ran)),
                inner,
            });
        }
        Reach(statements)
    }

    /// Whether names that the command at the place `at` of the line prints into its pipe are deleted.
    pub(super) fn handed(&self, at: usize) -> bool {
        let mut left = at;
        let own = self.0.iter().find(|statement| {
            let holds = left < statement.commands;
            left = left.saturating_sub(statement.commands);
            holds
        });
        own.is_none_or(|statement| statement.handed)
    }

    /// Whether what `line`, which stands inside the words of a command, prints is deleted.
    pub(super) fn inner(&self, line: &str) -> bool {
        let mut own = self
            .0
            .iter()
            .filter(|statement| statement.text.contains(line))
            .peekable();
        // One in a heredoc stands in no statement.
        own.peek().is_none() || own.any(|statement| statement.inner || statement.handed)
    }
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
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let last = open.last().copied();
        if c == '\\' && last != Some('\'') {
            chars.next();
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
        let redirects = matches!(c, '&' | '|') && (matches!(before, Some('>' | '<')) || c == '&' && next == Some('>'));
        let ends = matches!(c, ';' | '\n' | '&' | '|') && !redirects;
        if !ends && !c.is_whitespace() {
            word = word.or(Some(at));
            continue;
        }
        if let Some(from) = word.take().filter(|_| commands) {
            let word = &line[from..at];
            if UNREAD.contains(&word) {
                return None;
            }
            deep = (deep + usize::from(OPENS.contains(&word))).checked_sub(usize::from(CLOSES.contains(&word)))?;
            commands = BEFORE.contains(&word);
        }
        if !ends {
            continue;
        }
        commands = true;
        let twice = chars.next_if(|(_, next)| *next == c && c != '\n').is_some();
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

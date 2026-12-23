//! The places of a Bash line that zsh reads another way than bash, and the line with them put right.
//!
//! - **A path after a variable:** zsh takes the letter after `$NAME:` for a modifier, so `$REV:crates/a.rs` loses its
//!   `c`. It becomes `${REV}:crates/a.rs`.
//! - **A list in a variable:** zsh hands `for x in $LIST` the whole list as one word. It becomes `for x in ${=LIST}`.
//!
//! What may be meant as written stays: a lone modifier as in `$FILE:h`, a chain of them, text in single quotes, in a
//! heredoc, behind a backslash, in a comment, or handed to another program. A line that does not read to its end stays
//! whole.

use std::collections::HashSet;
use std::mem;
use std::ops::Range;

/// The letters zsh takes off after `$NAME:`, each a modifier.
const MODIFIERS: &str = "acehlqrstuAPQ";
/// The letters that repeat or spread the modifier after them.
const SPREADERS: &str = "fgw";
/// The programs that read an argument as code of their own.
const READERS: [&str; 16] = [
    "awk",
    "docker",
    "eval",
    "gawk",
    "jq",
    "kubectl",
    "mawk",
    "osascript",
    "parallel",
    "perl",
    "psql",
    "sed",
    "sqlite3",
    "ssh",
    "watch",
    "xargs",
];
/// The programs that read the argument after `-c`, `-e` or `-p` as code.
const INTERPRETERS: [&str; 10] = [
    "bash", "bun", "dash", "deno", "ksh", "node", "python", "ruby", "sh", "zsh",
];
/// What ends a simple command.
const ENDS: &str = ";|&\n()";
/// What a list that splits into plain words never holds: more to expand, or a pattern.
const NOT_PLAIN: &str = "$`\\*?[]{}~<>()'\"";
/// The words that change how zsh splits a list.
const SPLITTERS: [&str; 5] = ["IFS", "emulate", "setopt", "shwordsplit", "unsetopt"];

/// One place put right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repair {
    /// Where it stands in the line.
    at: Range<usize>,
    /// As the line spells it.
    pub written: String,
    /// As it runs.
    pub ran: String,
}

/// The places of a line that zsh misreads, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misread(Vec<Repair>);

impl Misread {
    /// What zsh surely misreads in `line`; empty when there is nothing, or the line does not read to its end.
    pub fn of(line: &str) -> Misread {
        let mut reader = Reader::new(line);
        if reader.code(None).is_none() || !reader.heredocs.is_empty() {
            return Misread(Vec::new());
        }
        let mut repairs = reader.repairs;
        repairs.extend(reader.loops.into_iter().filter_map(|list| {
            let name = &line[list.start + 1..list.end];
            splits_alone(line, name).then(|| Repair {
                written: line[list.clone()].to_owned(),
                ran: format!("${{={name}}}"),
                at: list,
            })
        }));
        repairs.sort_by_key(|repair| repair.at.start);
        Misread(repairs)
    }

    /// The places.
    pub fn repairs(&self) -> &[Repair] {
        &self.0
    }

    /// `line`, the one it was read from, with each place put right.
    pub fn put_right(&self, line: &str) -> String {
        let mut whole = line.to_owned();
        for repair in self.0.iter().rev() {
            whole.replace_range(repair.at.clone(), &repair.ran);
        }
        whole
    }
}

/// Whether nothing else in `line` can give `name` another value, or split it another way: its one assignment is the
/// only place that names it without reading it.
fn splits_alone(line: &str, name: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let words = |wanted: &str| {
        line.match_indices(wanted)
            .filter(|(at, found)| !line[..*at].ends_with(word) && !line[at + found.len()..].starts_with(word))
            .map(|(at, _)| at)
            .collect::<Vec<_>>()
    };
    let named = words(name)
        .into_iter()
        .filter(|at| {
            let read =
                line[..*at].ends_with('$') || line[..*at].ends_with("${") && line[at + name.len()..].starts_with('}');
            !read
        })
        .count();
    named == 1 && SPLITTERS.iter().all(|splitter| words(splitter).is_empty())
}

/// A heredoc whose body starts at the next line.
struct Heredoc {
    /// The line that ends it.
    end: String,
    /// Whether tabs before that line are dropped, as after `<<-`.
    tabs: bool,
}

/// The simple command being read.
#[derive(Default)]
struct Simple {
    /// Its words so far, quotes included.
    words: Vec<String>,
}

impl Simple {
    /// Whether an argument of it is another program's code.
    fn hands_on(&self) -> bool {
        let mut interpreter = false;
        self.words.iter().any(|word| {
            let program = word.rsplit('/').next().unwrap_or(word);
            let program = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
            interpreter |= INTERPRETERS.contains(&program);
            let short = word.starts_with('-') && !word.starts_with("--");
            READERS.contains(&program) || interpreter && short && word.contains(['c', 'e', 'p'])
        })
    }
}

/// Reads a line as zsh does, as far as quotes, substitutions and comments go. Each step answers none where the line does
/// not read.
struct Reader<'l> {
    line: &'l str,
    at: usize,
    /// How deep in substitutions and subshells it stands.
    depth: usize,
    heredocs: Vec<Heredoc>,
    repairs: Vec<Repair>,
    /// Each `$NAME` that is the whole list of a loop, `NAME` set to plain words before.
    loops: Vec<Range<usize>>,
    /// The variables the line itself sets to plain words.
    lists: HashSet<String>,
}

impl<'l> Reader<'l> {
    fn new(line: &'l str) -> Reader<'l> {
        Reader {
            line,
            at: 0,
            depth: 0,
            heredocs: Vec::new(),
            repairs: Vec::new(),
            loops: Vec::new(),
            lists: HashSet::new(),
        }
    }

    fn rest(&self) -> &'l str {
        &self.line[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn skip(&mut self, c: char) {
        self.at += c.len_utf8();
    }

    /// Goes past the next `end`.
    fn past(&mut self, end: &str) -> Option<()> {
        self.at += self.rest().find(end)? + end.len();
        Some(())
    }

    /// Goes past a backslash and what it holds.
    fn escaped(&mut self) -> Option<()> {
        self.at += 1;
        let held = self.peek()?;
        self.skip(held);
        Some(())
    }

    /// Reads commands up to `close`, or to the line's end when there is none.
    fn code(&mut self, close: Option<char>) -> Option<()> {
        let mut simple = Simple::default();
        loop {
            let Some(c) = self.peek() else {
                return close.is_none().then_some(());
            };
            if Some(c) == close {
                self.skip(c);
                return Some(());
            }
            match c {
                '\n' => {
                    self.at += 1;
                    self.bodies()?;
                    simple = Simple::default();
                }
                '(' => {
                    self.nested()?;
                    simple = Simple::default();
                }
                '&' if self.rest().starts_with("&>") => self.at += 2,
                _ if ENDS.contains(c) => {
                    self.at += 1;
                    simple = Simple::default();
                }
                _ if c.is_whitespace() => self.skip(c),
                '#' => self.at += self.rest().find('\n').unwrap_or(self.rest().len()),
                '<' if self.rest().starts_with("<<<") => self.at += 3,
                '<' if self.rest().starts_with("<<") => self.heredoc()?,
                // `>&` and `>|` go on with the command.
                '<' | '>' => {
                    self.at += 1;
                    self.taken(|c| "<>&|!".contains(c));
                }
                _ => {
                    let from = self.at;
                    self.word(&simple)?;
                    let word = &self.line[from..self.at];
                    // The patterns of a `case` close brackets nothing opened.
                    if word == "case" && close.is_some() {
                        return None;
                    }
                    self.sets(&simple, word);
                    self.loops_over(&simple, from);
                    simple.words.push(word.to_owned());
                }
            }
        }
    }

    /// Reads a subshell, or goes past an arithmetic one.
    fn nested(&mut self) -> Option<()> {
        if self.rest().starts_with("((") {
            return self.arithmetic();
        }
        // `(#i)` is a pattern's flag, no comment.
        if self.rest().starts_with("(#") {
            return None;
        }
        self.at += 1;
        self.depth += 1;
        self.code(Some(')'))?;
        self.depth -= 1;
        Some(())
    }

    /// Goes past `((…))`, which must end as it began.
    fn arithmetic(&mut self) -> Option<()> {
        let mut open = 0_usize;
        loop {
            let c = self.peek()?;
            match c {
                '(' => open += 1,
                ')' => open -= 1,
                '\'' | '"' | '`' | '\n' | '\\' => return None,
                _ => {}
            }
            if open == 1 && c == ')' && !self.rest().starts_with("))") {
                return None;
            }
            self.skip(c);
            if open == 0 {
                return Some(());
            }
        }
    }

    /// Reads one word of `simple`, quotes and substitutions within it.
    fn word(&mut self, simple: &Simple) -> Option<()> {
        while let Some(c) = self.peek() {
            match c {
                '(' => {
                    // A function's `name()`, an array's or a pattern's brackets.
                    self.nested()?;
                }
                _ if c.is_whitespace() || ENDS.contains(c) || c == '<' || c == '>' => break,
                '\\' => self.escaped()?,
                '\'' => {
                    self.at += 1;
                    self.past("'")?;
                }
                '"' => {
                    self.at += 1;
                    self.double(simple)?;
                }
                '`' => self.backquoted()?,
                '$' => self.dollar(simple, false)?,
                _ => self.skip(c),
            }
        }
        Some(())
    }

    /// Reads on to the closing double quote.
    fn double(&mut self, simple: &Simple) -> Option<()> {
        loop {
            match self.peek()? {
                '"' => {
                    self.at += 1;
                    return Some(());
                }
                '\\' => self.escaped()?,
                '`' => self.backquoted()?,
                '$' => self.dollar(simple, true)?,
                // A heredoc's body would start inside the quotes.
                '\n' if !self.heredocs.is_empty() => return None,
                c => self.skip(c),
            }
        }
    }

    /// Goes past a command in backquotes.
    fn backquoted(&mut self) -> Option<()> {
        self.at += 1;
        loop {
            match self.peek()? {
                '`' => {
                    self.at += 1;
                    return Some(());
                }
                '\\' => self.escaped()?,
                c => self.skip(c),
            }
        }
    }

    /// Reads what a `$` starts, and notes a variable that loses the letter after its colon.
    fn dollar(&mut self, simple: &Simple, quoted: bool) -> Option<()> {
        let from = self.at;
        self.at += 1;
        match self.peek() {
            Some('(') if self.rest().starts_with("((") => self.arithmetic(),
            Some('(') => self.nested(),
            Some('{') => {
                self.at += 1;
                self.braced(simple)
            }
            Some('\'') if !quoted => {
                self.at += 1;
                loop {
                    match self.peek()? {
                        '\'' => {
                            self.at += 1;
                            return Some(());
                        }
                        '\\' => self.escaped()?,
                        c => self.skip(c),
                    }
                }
            }
            Some('$') => {
                self.at += 1;
                Some(())
            }
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                let name = self.taken(|c| c.is_ascii_alphanumeric() || c == '_');
                if let Some(after) = self.rest().strip_prefix(':') {
                    let letters = &after[..after.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(after.len())];
                    if eaten(letters) && !simple.hands_on() {
                        let to = self.at + 1 + letters.len();
                        self.repairs.push(Repair {
                            at: from..to,
                            written: self.line[from..to].to_owned(),
                            ran: format!("${{{name}}}:{letters}"),
                        });
                    }
                }
                Some(())
            }
            _ => Some(()),
        }
    }

    /// Goes past the characters `held` takes, and answers them.
    fn taken(&mut self, held: impl Fn(char) -> bool) -> &'l str {
        let rest = self.rest();
        let taken = &rest[..rest.find(|c| !held(c)).unwrap_or(rest.len())];
        self.at += taken.len();
        taken
    }

    /// Reads on to the brace that closes `${`. A single quote in there means one thing in quotes and another outside.
    fn braced(&mut self, simple: &Simple) -> Option<()> {
        loop {
            match self.peek()? {
                '}' => {
                    self.at += 1;
                    return Some(());
                }
                '\'' => return None,
                '"' => {
                    self.at += 1;
                    self.double(simple)?;
                }
                '\\' => self.escaped()?,
                '`' => self.backquoted()?,
                '$' => self.dollar(simple, true)?,
                c => self.skip(c),
            }
        }
    }

    /// Notes the heredoc a `<<` opens.
    fn heredoc(&mut self) -> Option<()> {
        self.at += 2;
        let tabs = self.rest().starts_with('-');
        if tabs {
            self.at += 1;
        }
        self.taken(|c| c == ' ' || c == '\t');
        let word = self.taken(|c| !c.is_whitespace() && !ENDS.contains(c) && c != '<' && c != '>');
        let end = word.replace(['\'', '"', '\\'], "");
        if end.is_empty() || end.contains(['$', '`']) {
            return None;
        }
        self.heredocs.push(Heredoc { end, tabs });
        Some(())
    }

    /// Goes past the bodies of the heredocs the line before opened.
    fn bodies(&mut self) -> Option<()> {
        for heredoc in mem::take(&mut self.heredocs) {
            loop {
                let rest = self.rest();
                if rest.is_empty() {
                    return None;
                }
                let text = rest.split('\n').next().unwrap_or(rest);
                let last = text.len() == rest.len();
                let ends = if heredoc.tabs {
                    text.trim_start_matches('\t')
                } else {
                    text
                } == heredoc.end;
                // The line end after the last body stays, as it ends the command too.
                self.at += text.len() + usize::from(!last);
                if ends {
                    break;
                }
            }
        }
        Some(())
    }

    /// Notes the variable `word` sets to plain words, when it is a command of its own that always runs in this shell.
    fn sets(&mut self, simple: &Simple, word: &str) {
        let Some((name, value)) = word.split_once('=') else {
            return;
        };
        let after = self.rest().trim_start_matches([' ', '\t']);
        let alone = after.starts_with([';', '\n']) || after.starts_with("&&");
        let quoted = ['"', '\'']
            .into_iter()
            .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote));
        if self.depth == 0
            && simple.words.is_empty()
            && alone
            && is_name(name)
            && let Some(list) = quoted
            && list.split_whitespace().nth(1).is_some()
            && !list.contains(|c| NOT_PLAIN.contains(c))
        {
            self.lists.insert(name.to_owned());
        }
    }

    /// Notes the word from `from` on when it is `$NAME` and the whole list of a `for`.
    fn loops_over(&mut self, simple: &Simple, from: usize) {
        if let [.., start, name, between] = &simple.words[..]
            && start == "for"
            && between == "in"
            && is_name(name)
        {
            self.list(from);
        }
    }

    /// Notes the `$NAME` from `from` to here, when nothing else follows it in the list.
    fn list(&mut self, from: usize) {
        let ends = self.rest().trim_start_matches([' ', '\t']).starts_with([';', '\n']);
        let set = self.line[from..self.at]
            .strip_prefix('$')
            .is_some_and(|name| self.lists.contains(name));
        if ends && set {
            self.loops.push(from..self.at);
        }
    }
}

/// Whether zsh takes the first of `letters`, the ones after `$NAME:`, though more follow than a modifier has.
fn eaten(letters: &str) -> bool {
    let mut each = letters.chars();
    match (each.next(), each.next(), each.next()) {
        (Some(first), Some(_), _) if MODIFIERS.contains(first) => true,
        (Some(first), Some(second), Some(_)) => SPREADERS.contains(first) && MODIFIERS.contains(second),
        _ => false,
    }
}

/// Whether `text` is a variable's name.
fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

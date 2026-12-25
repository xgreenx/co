//! The places of a Bash line that zsh reads another way than bash, and the line with them put right.
//!
//! zsh takes the letter after `$NAME:` for a modifier, so `$REV:crates/a.rs` loses its `c`. It becomes
//! `${REV}:crates/a.rs`.
//!
//! What may be meant as written stays: a lone modifier as in `$FILE:h`, a chain of them, text in single quotes, in a
//! heredoc, behind a backslash, in a comment, or handed to another program. A line that does not read to its end stays
//! whole.

use std::mem;
use std::ops::Range;

/// The letters zsh takes off after `$NAME:`, each a modifier.
const MODIFIERS: &str = "acehlqrstuAPQ";
/// The letters that repeat or spread the modifier after them.
const SPREADERS: &str = "Ffgw";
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
        Misread(reader.repairs)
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

/// A heredoc whose body starts at the next line.
struct Heredoc {
    /// The line that ends it.
    end: String,
    /// Whether tabs before that line are dropped, as after `<<-`.
    tabs: bool,
}

/// The simple command being read.
#[derive(Debug, Default)]
pub(super) struct Simple {
    /// Its words so far, quotes included.
    pub(super) words: Vec<String>,
    /// Where each of them ends in the line.
    pub(super) ends: Vec<usize>,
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
    heredocs: Vec<Heredoc>,
    repairs: Vec<Repair>,
    /// The simple commands read to their end, a substitution's before the one that holds it.
    commands: Vec<Simple>,
}

impl Simple {
    /// The simple commands of `line`, those of its substitutions too; none where it does not read to its end.
    pub(super) fn all(line: &str) -> Vec<Simple> {
        let mut reader = Reader::new(line);
        if reader.code(None).is_none() || !reader.heredocs.is_empty() {
            return Vec::new();
        }
        reader.commands
    }
}

impl<'l> Reader<'l> {
    fn new(line: &'l str) -> Reader<'l> {
        Reader {
            line,
            at: 0,
            heredocs: Vec::new(),
            repairs: Vec::new(),
            commands: Vec::new(),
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
                self.commands.push(simple);
                return close.is_none().then_some(());
            };
            if Some(c) == close {
                self.skip(c);
                self.commands.push(simple);
                return Some(());
            }
            match c {
                '\n' => {
                    self.at += 1;
                    self.bodies()?;
                    self.commands.push(mem::take(&mut simple));
                }
                '(' => {
                    self.nested()?;
                    self.commands.push(mem::take(&mut simple));
                }
                '&' if self.rest().starts_with("&>") => self.at += 2,
                _ if ENDS.contains(c) => {
                    self.at += 1;
                    self.commands.push(mem::take(&mut simple));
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
                    simple.words.push(word.to_owned());
                    simple.ends.push(self.at);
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
        self.code(Some(')'))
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

//! The simple commands of a Bash line, as far as quotes, substitutions, heredocs and comments go.

use std::mem;

/// What ends a simple command.
const ENDS: &str = ";|&\n()";

/// A heredoc whose body starts at the next line.
struct Heredoc {
    /// The line that ends it.
    end: String,
    /// Whether tabs before that line are dropped, as after `<<-`.
    tabs: bool,
}

/// A command of a line.
#[derive(Debug, Default)]
pub(crate) struct Simple {
    /// Its words, quotes included.
    pub(crate) words: Vec<String>,
    /// Where each of them ends in the line.
    pub(crate) ends: Vec<usize>,
}

/// Reads a line as a shell does, as far as quotes, substitutions and comments go. Each step answers none where the line does
/// not read.
struct Reader<'l> {
    line: &'l str,
    at: usize,
    heredocs: Vec<Heredoc>,
    /// The simple commands read to their end, a substitution's before the one that holds it.
    commands: Vec<Simple>,
}

impl Simple {
    /// The simple commands of `line`, those of its substitutions too; none where it does not read to its end.
    pub(crate) fn all(line: &str) -> Vec<Simple> {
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

    /// Reads commands to `close`, or to the line's end without one.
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
                    self.word()?;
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

    /// Reads the commands in brackets, or goes past an arithmetic one.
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

    /// Reads one word, quotes and substitutions within it.
    fn word(&mut self) -> Option<()> {
        let start = self.at;
        while let Some(c) = self.peek() {
            match c {
                '(' if is_name_set(&self.line[start..self.at]) => {
                    self.at += 1;
                    self.list()?;
                }
                // A function's `name()`, process substitution `=(…)`, or a pattern's brackets.
                '(' => self.nested()?,
                _ if c.is_whitespace() || ENDS.contains(c) || c == '<' || c == '>' => {
                    break
                }
                '\\' => self.escaped()?,
                '\'' => {
                    self.at += 1;
                    self.past("'")?;
                }
                '"' => {
                    self.at += 1;
                    self.double()?;
                }
                '`' => self.backquoted()?,
                '$' => self.dollar(false)?,
                _ => self.skip(c),
            }
        }
        Some(())
    }

    /// Reads the words of a list `NAME=( … )` up to its closing `)`.
    fn list(&mut self) -> Option<()> {
        loop {
            match self.peek()? {
                ')' => {
                    self.at += 1;
                    return Some(());
                }
                '\n' => {
                    self.at += 1;
                    self.bodies()?;
                }
                '#' => self.at += self.rest().find('\n').unwrap_or(self.rest().len()),
                c if c.is_whitespace() => self.skip(c),
                _ => self.word()?,
            }
        }
    }

    /// Reads on to the closing double quote.
    fn double(&mut self) -> Option<()> {
        loop {
            match self.peek()? {
                '"' => {
                    self.at += 1;
                    return Some(());
                }
                '\\' => self.escaped()?,
                '`' => self.backquoted()?,
                '$' => self.dollar(true)?,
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

    /// Reads what a `$` starts.
    fn dollar(&mut self, quoted: bool) -> Option<()> {
        self.at += 1;
        match self.peek() {
            Some('(') if self.rest().starts_with("((") => self.arithmetic(),
            Some('(') => self.nested(),
            Some('{') => {
                self.at += 1;
                self.braced()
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
    fn braced(&mut self) -> Option<()> {
        loop {
            match self.peek()? {
                '}' => {
                    self.at += 1;
                    return Some(());
                }
                '\'' => return None,
                '"' => {
                    self.at += 1;
                    self.double()?;
                }
                '\\' => self.escaped()?,
                '`' => self.backquoted()?,
                '$' => self.dollar(true)?,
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
        let word = self
            .taken(|c| !c.is_whitespace() && !ENDS.contains(c) && c != '<' && c != '>');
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

/// Whether `word` is `NAME=` or `NAME+=`, behind which a bracket opens a list.
fn is_name_set(word: &str) -> bool {
    let Some(name) = word.strip_suffix('=') else {
        return false;
    };
    let name = name.strip_suffix('+').unwrap_or(name);
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

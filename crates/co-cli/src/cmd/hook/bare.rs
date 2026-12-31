//! What a command line types itself: its text without quotes, comments and the texts that it hands a command with `<<`.

use std::{
    iter::Peekable,
    str::Chars,
};

/// What the text being read stands in.
enum Within {
    /// Double quotes.
    Quotes,
    /// A `$(…)` in double quotes, with so many brackets open in it.
    Command(usize),
}

/// A text that a command is handed: the line that ends it, and whether tabs may stand before that.
struct Text {
    end: String,
    tabs: bool,
}

/// Reads a command line as a shell does, as far as that tells what is typed.
pub(crate) struct Bare<'a> {
    line: Peekable<Chars<'a>>,
    within: Vec<Within>,
    /// The texts that begin at the next line.
    texts: Vec<Text>,
    typed: String,
}

impl Bare<'_> {
    /// What stands in place of a quoted text, so that what touches it is no word of its own.
    const QUOTED: char = '_';

    /// What `line` types itself.
    pub(crate) fn of(line: &str) -> String {
        let mut bare = Bare {
            line: line.chars().peekable(),
            within: Vec::new(),
            texts: Vec::new(),
            typed: String::new(),
        };
        while let Some(next) = bare.line.next() {
            match bare.within.last() {
                Some(Within::Quotes) => bare.quoted(next),
                Some(Within::Command(_)) | None => bare.code(next),
            }
        }
        bare.typed
    }

    /// Reads `next` in double quotes.
    fn quoted(&mut self, next: char) {
        match next {
            '\\' => drop(self.line.next()),
            '"' => drop(self.within.pop()),
            '$' if self.line.next_if_eq(&'(').is_some() => {
                match self.line.next_if_eq(&'(') {
                    Some(_) => self.sum(),
                    None => {
                        self.typed.push(' ');
                        self.within.push(Within::Command(0));
                    }
                }
            }
            _ => {}
        }
    }

    /// Reads `next` outside of quotes.
    fn code(&mut self, next: char) {
        match next {
            '\\' => match self.line.next() {
                Some('\n') | None => self.typed.push(' '),
                Some(escaped) => self.typed.push(escaped),
            },
            '\'' => {
                self.typed.push(Self::QUOTED);
                self.line.by_ref().find(|one| *one == '\'');
            }
            '$' if self.line.next_if_eq(&'\'').is_some() => {
                self.typed.push(Self::QUOTED);
                self.escaped();
            }
            '"' => {
                self.typed.push(Self::QUOTED);
                self.within.push(Within::Quotes);
            }
            '#' if self.begins_word() => {
                while self.line.next_if(|one| *one != '\n').is_some() {}
            }
            '(' if self.line.next_if_eq(&'(').is_some() => self.sum(),
            '(' => self.bracket(true),
            ')' => self.bracket(false),
            '<' if self.line.next_if_eq(&'<').is_some() => {
                // `<<<` hands over a word of the same line.
                if self.line.next_if_eq(&'<').is_none() {
                    self.text();
                }
                self.typed.push(' ');
            }
            '\n' => {
                self.typed.push('\n');
                self.skip_texts();
            }
            _ => self.typed.push(next),
        }
    }

    /// Passes over the rest of a `$'…'`, where a backslash keeps the quote behind it.
    fn escaped(&mut self) {
        while let Some(next) = self.line.next() {
            match next {
                '\\' => drop(self.line.next()),
                '\'' => return,
                _ => {}
            }
        }
    }

    fn begins_word(&self) -> bool {
        let last = self.typed.chars().next_back();
        last.is_none_or(|last| last.is_whitespace() || ";|&()".contains(last))
    }

    /// Passes over what two brackets hold, where `<<` moves bits.
    fn sum(&mut self) {
        let mut open = 2_usize;
        while open > 0 {
            match self.line.next() {
                Some('(') => open += 1,
                Some(')') => open -= 1,
                Some(_) => {}
                None => return,
            }
        }
        self.typed.push(' ');
    }

    /// Reads a bracket that `opens`, or closes: the last one of a command in quotes goes back to these.
    fn bracket(&mut self, opens: bool) {
        self.typed.push(if opens { '(' } else { ')' });
        let Some(Within::Command(open)) = self.within.last_mut() else {
            return;
        };
        match (opens, *open) {
            (true, _) => *open += 1,
            (false, 0) => drop(self.within.pop()),
            (false, _) => *open -= 1,
        }
    }

    /// Reads behind a `<<` which line ends the text.
    fn text(&mut self) {
        let tabs = self.line.next_if_eq(&'-').is_some();
        while self.line.next_if(|one| [' ', '\t'].contains(one)).is_some() {}
        let mut end = String::new();
        let in_word = |one: &char| !one.is_whitespace() && !";|&()<>".contains(*one);
        while let Some(one) = self.line.next_if(in_word) {
            match one {
                '\'' | '"' => {
                    let rest = self.line.by_ref().take_while(|other| *other != one);
                    end.extend(rest);
                }
                '\\' => end.extend(self.line.next()),
                _ => end.push(one),
            }
        }
        self.texts.push(Text { end, tabs });
    }

    /// Passes over the texts that begin at this line. One without its end goes on to the end of all.
    fn skip_texts(&mut self) {
        for Text { end, tabs } in self.texts.drain(..) {
            while self.line.peek().is_some() {
                let read = self.line.by_ref().take_while(|one| *one != '\n');
                let read: String = read.collect();
                let read = match tabs {
                    true => read.trim_start_matches('\t'),
                    false => &read,
                };
                if read == end {
                    break;
                }
            }
        }
    }
}

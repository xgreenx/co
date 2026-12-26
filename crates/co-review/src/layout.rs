//! The hunks of a patch in which only the layout of Rust code changes: its spaces, its line breaks, the comma that a
//! formatter puts at the end of a broken list and the braces that it puts around a long closure or arm.

use std::{
    borrow::Cow,
    iter::Peekable,
    mem,
    str::Chars,
};

/// One file's patch, as GitHub gives it.
pub(crate) struct Patch<'p> {
    /// The file.
    pub(crate) path: &'p str,
    /// Its hunks.
    pub(crate) text: &'p str,
}

impl<'p> Patch<'p> {
    /// The patch without its hunks that change the layout alone. In a language whose layout means something, and in one
    /// that this can't read, every hunk stays.
    pub(crate) fn beside_layout(&self) -> Cow<'p, str> {
        if !self.path.ends_with(".rs") {
            return self.text.into();
        }
        let mut hunks: Vec<Vec<&str>> = Vec::new();
        for line in self.text.split_inclusive('\n') {
            match hunks.last_mut() {
                Some(hunk) if !line.starts_with("@@ ") => hunk.push(line),
                _ => hunks.push(vec![line]),
            }
        }
        let all = hunks.len();
        hunks.retain(|hunk| !Code::is_laid_out_anew(hunk));
        if hunks.len() == all {
            return self.text.into();
        }
        hunks.concat().concat().into()
    }
}

/// Whether `c` may be one sign together with another.
fn is_sign(c: char) -> bool {
    "&|<>=+-*/.:!%^?$".contains(c)
}

/// A bracket that is open.
struct Open {
    /// Whether it follows a name, as the arguments of a call do: a comma after a single one means nothing there.
    call: bool,
    /// How many commas it holds.
    commas: usize,
    /// Where it stands in the text.
    at: usize,
    /// Whose body it is; none for a bracket of another kind.
    body: Option<Body>,
    /// Whether it holds a statement: its braces then mean something.
    statement: bool,
}

/// What a formatter puts braces around.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Body {
    Arm,
    Closure,
}

/// Rust code without its layout: two texts that a compiler reads alike and that only a formatter tells apart are equal.
#[derive(Default)]
struct Code {
    text: String,
    open: Vec<Open>,
    /// The `#` that end the text in quotes that is open; none inside where a `\` escapes in it.
    quote: Option<Option<usize>>,
    /// Whether white space stood since the last character.
    gap: bool,
    /// Whose braces ended just now and were taken away.
    ended: Option<Body>,
}

impl Code {
    /// Whether the lines that `hunk` removes hold the code of those it adds.
    fn is_laid_out_anew(hunk: &[&str]) -> bool {
        let (mut base, mut head) = (Code::default(), Code::default());
        for line in hunk.iter().skip(1) {
            let Some((sign, text)) = line.split_at_checked(1) else {
                continue;
            };
            match sign {
                "-" => base.add(text),
                "+" => head.add(text),
                " " => {
                    base.add(text);
                    head.add(text);
                }
                // git's own word, or the line break that ends the patch.
                _ => {}
            }
        }
        base.text == head.text
    }

    /// Adds `line` with its line break.
    fn add(&mut self, line: &str) {
        let line = line.trim_end_matches(['\n', '\r']);
        let mut left = line.chars().peekable();
        while let Some(next) = left.next() {
            if self.quote.is_some() {
                self.quoted(next, &mut left);
            } else if next.is_whitespace() {
                self.gap = true;
            } else if next == '/' && left.peek() == Some(&'/') {
                // What follows on the line is no code, and what stands on the next line is.
                self.text.push(next);
                self.text.extend(left);
                self.text.push('\n');
                self.gap = false;
                return;
            } else {
                self.code(next, &mut left);
            }
        }
        match self.quote {
            Some(_) => self.text.push('\n'),
            None => self.gap = true,
        }
    }

    /// Adds `next`, which stands in quotes.
    fn quoted(&mut self, next: char, left: &mut Peekable<Chars<'_>>) {
        self.text.push(next);
        match self.quote {
            Some(None) if next == '\\' => self.text.extend(left.next()),
            Some(hashes) if next == '"' => {
                let hashes = hashes.unwrap_or(0);
                let ends = left.clone().take(hashes).filter(|c| *c == '#').count();
                if ends == hashes {
                    self.text.extend(left.by_ref().take(hashes));
                    self.quote = None;
                }
            }
            _ => {}
        }
    }

    /// Adds `next`, a character of the code.
    fn code(&mut self, next: char, left: &mut Peekable<Chars<'_>>) {
        match self.ended.take() {
            // It stands in place of the arm's braces already.
            Some(Body::Arm) if next == ',' => return,
            // What follows takes the whole block, and without the braces the end of its expression alone.
            Some(Body::Closure) if !",;)]}".contains(next) => self.text.push('}'),
            _ => {}
        }
        let last = self.text.chars().next_back();
        let gap = mem::take(&mut self.gap);
        let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '"' | '\'' | '#');
        match next {
            ')' | ']' | '}' => {
                let open = self.open.pop();
                let idle = |open: &Open| next != ')' || open.call || open.commas > 1;
                if open.as_ref().is_some_and(idle) && last == Some(',') {
                    self.text.pop();
                }
                if next == '}' && open.is_some_and(|open| self.unwraps(&open)) {
                    return;
                }
            }
            '>' if last == Some(',') => {
                self.text.pop();
            }
            '(' | '[' | '{' => {
                let named = |c| word(c) || matches!(c, '!' | '>' | ')' | ']');
                let body = match next {
                    '{' if self.text.ends_with("=>") => Some(Body::Arm),
                    '{' if self.text.ends_with('|') => Some(Body::Closure),
                    _ => None,
                };
                self.open.push(Open {
                    call: !gap && last.is_some_and(named),
                    commas: 0,
                    at: self.text.len(),
                    body,
                    statement: false,
                });
            }
            ',' => {
                if let Some(open) = self.open.last_mut() {
                    open.commas += 1;
                }
            }
            ';' => {
                if let Some(open) = self.open.last_mut() {
                    open.statement = true;
                }
            }
            // A gap between two words, or between two signs that are another one together, parts them.
            _ if gap
                && last.is_some_and(|last| {
                    (word(last) && word(next)) || (is_sign(last) && is_sign(next))
                }) =>
            {
                self.text.push(' ');
            }
            _ => {}
        }
        self.text.push(next);
        match next {
            '"' => self.quote = Some(self.hashes()),
            // A quote as a character opens no text, and neither does one after a `\`.
            '\'' if left.peek() == Some(&'\\') => {
                self.text.extend(left.by_ref().take(2));
            }
            '\'' if left.clone().take(2).eq(['"', '\'']) => {
                self.text.extend(left.by_ref().take(2));
            }
            _ => {}
        }
    }

    /// Takes the braces of `open`, which ends now, away where they hold one expression as the body of a closure or an arm.
    fn unwraps(&mut self, open: &Open) -> bool {
        let Some(body) = open.body.filter(|_| !open.statement) else {
            return false;
        };
        let Some(first) = self.text[open.at + 1..].chars().next() else {
            return false;
        };
        // Without a brace the expression stands after a gap, which parts two signs.
        let gap = if is_sign(first) { " " } else { "" };
        self.text.replace_range(open.at..=open.at, gap);
        if body == Body::Arm {
            self.text.push(',');
        }
        self.ended = Some(body);
        true
    }

    /// How many `#` stand before the quote that was just added, where it opens a raw text; none where it opens another.
    fn hashes(&self) -> Option<usize> {
        let before = self.text.strip_suffix('"')?;
        let raw = before.trim_end_matches('#');
        let prefix = raw.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
        matches!(&raw[prefix.len()..], "r" | "br" | "cr")
            .then(|| before.len() - raw.len())
    }
}

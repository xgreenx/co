//! The hunks of a patch in which only the layout of Rust code changes: its spaces, its line breaks, the comma that a
//! formatter puts at the end of a broken list and the braces that it puts around a long closure or arm.

use std::{
    borrow::Cow,
    iter::Peekable,
    mem,
    str::{
        Chars,
        Lines,
    },
};

/// One file's patch, as GitHub gives it.
pub(crate) struct Patch<'p, 'h> {
    /// The file.
    pub(crate) path: &'p str,
    /// Its hunks.
    pub(crate) text: &'p str,
    /// The file's text after it, which tells what a hunk begins in; empty where the patch removes the file.
    pub(crate) head: &'h str,
}

impl<'p> Patch<'p, '_> {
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
        let mut before = Before::of(self.head);
        hunks.retain(|hunk| !before.is_laid_out_anew(hunk));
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

/// What a place in the code stands in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Within {
    /// The code itself.
    #[default]
    Code,
    /// A text in quotes, ended by a quote and so many `#`; none where a `\` escapes in it.
    Quotes(Option<usize>),
    /// So many comments, one in the other.
    Comment(usize),
}

/// The file's lines before a hunk, read as far as its hunks were.
struct Before<'h> {
    lines: Lines<'h>,
    /// How many are read.
    read: usize,
    code: Code,
    /// Whether an earlier hunk left the two sides within different things: what stands after it reads otherwise on each.
    apart: bool,
}

impl<'h> Before<'h> {
    fn of(head: &'h str) -> Before<'h> {
        Before {
            lines: head.lines(),
            read: 0,
            code: Code::default(),
            apart: false,
        }
    }

    /// What the first line of `hunk` stands within; none where its heading does not say where it stands.
    fn within(&mut self, hunk: &[&str]) -> Option<Within> {
        let (_, after) = hunk.first()?.split_once(" +")?;
        let (after, _) = after.split_once(" @@")?;
        let (first, count) = after.split_once(',').unwrap_or((after, "1"));
        let first: usize = first.parse().ok()?;
        // Of a side without a line the heading names the one before.
        let past = if count == "0" {
            first
        } else {
            first.checked_sub(1)?
        };
        for line in self.lines.by_ref().take(past.checked_sub(self.read)?) {
            self.code.add(line);
        }
        self.read = past;
        Some(self.code.within)
    }

    /// Whether the lines that `hunk` removes hold the code of those it adds.
    fn is_laid_out_anew(&mut self, hunk: &[&str]) -> bool {
        let Some(within) = self.within(hunk).filter(|_| !self.apart) else {
            self.apart = true;
            return false;
        };
        let start = || Code {
            within,
            ..Code::default()
        };
        let (mut base, mut head) = (start(), start());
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
        self.apart = base.within != head.within;
        base.text == head.text
    }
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
    within: Within,
    /// Whether white space stood since the last character.
    gap: bool,
    /// Whose braces ended just now and were taken away.
    ended: Option<Body>,
}

impl Code {
    /// Adds `line` with its line break.
    fn add(&mut self, line: &str) {
        let line = line.trim_end_matches(['\n', '\r']);
        let mut left = line.chars().peekable();
        while let Some(next) = left.next() {
            if let Within::Quotes(hashes) = self.within {
                self.quoted(next, hashes, &mut left);
            } else if let Within::Comment(depth) = self.within {
                self.commented(next, depth, &mut left);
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
        match self.within {
            Within::Code => self.gap = true,
            Within::Quotes(_) | Within::Comment(_) => self.text.push('\n'),
        }
    }

    /// Adds `next`, which stands in `depth` comments.
    fn commented(&mut self, next: char, depth: usize, left: &mut Peekable<Chars<'_>>) {
        self.text.push(next);
        let depth = match (next, left.peek()) {
            ('*', Some('/')) => depth - 1,
            ('/', Some('*')) => depth + 1,
            _ => return,
        };
        self.text.extend(left.next());
        self.within = match depth {
            0 => Within::Code,
            depth => Within::Comment(depth),
        };
    }

    /// Adds `next`, which stands in quotes that end with `hashes`.
    fn quoted(
        &mut self,
        next: char,
        hashes: Option<usize>,
        left: &mut Peekable<Chars<'_>>,
    ) {
        self.text.push(next);
        match next {
            '\\' if hashes.is_none() => self.text.extend(left.next()),
            '"' => {
                let hashes = hashes.unwrap_or(0);
                let ends = left.clone().take(hashes).filter(|c| *c == '#').count();
                if ends == hashes {
                    self.text.extend(left.by_ref().take(hashes));
                    self.within = Within::Code;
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
            '"' => self.within = Within::Quotes(self.hashes()),
            '/' if left.peek() == Some(&'*') => {
                self.text.extend(left.next());
                self.within = Within::Comment(1);
            }
            // A character in single quotes is taken whole, white space and a quote too. A lifetime has no quote behind it.
            '\'' if left.peek() == Some(&'\\') => {
                self.text.extend(left.by_ref().take(2));
                let ends = left.clone().position(|c| c == '\'');
                self.text
                    .extend(left.by_ref().take(ends.map_or(0, |ends| ends + 1)));
            }
            '\'' if left.clone().nth(1) == Some('\'') => {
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

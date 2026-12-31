//! The lines of a file that belong to what a line above them began, however deep they stand: a text in quotes, a document in a
//! script, a long note, a statement of SQL, a fenced part of a page.

use std::collections::BTreeSet;

/// What a line goes on with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A text, or a statement.
    Text,
    /// A note.
    Note,
}

/// That a line goes on with what the line `from` began, both counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) from: usize,
    pub(crate) kind: Kind,
}

/// What stands between two signs.
#[derive(Clone, Copy, Debug)]
struct Span {
    open: &'static str,
    close: &'static str,
    /// Whether a `\` takes the meaning from the sign behind it.
    has_escapes: bool,
    /// None for one that ends on its own line.
    kind: Option<Kind>,
}

impl Span {
    /// A text that may run over several lines.
    const fn long(open: &'static str, close: &'static str, has_escapes: bool) -> Span {
        Span {
            open,
            close,
            has_escapes,
            kind: Some(Kind::Text),
        }
    }

    /// A text on one line.
    const fn short(sign: &'static str) -> Span {
        Span {
            open: sign,
            close: sign,
            has_escapes: true,
            kind: None,
        }
    }

    /// Signs that begin nothing where they stand together.
    const fn plain(signs: &'static str) -> Span {
        Span {
            open: signs,
            close: "",
            has_escapes: false,
            kind: None,
        }
    }

    /// The bytes that it takes at the beginning of `rest`, where it ends there.
    fn len(&self, rest: &str) -> Option<usize> {
        let inner = rest.strip_prefix(self.open)?;
        let inner = match self.kind {
            Some(_) => inner,
            None => inner.lines().next().unwrap_or_default(),
        };
        let mut from = 0;
        loop {
            let ahead = inner.get(from..)?;
            let close = from + ahead.find(self.close)?;
            let escape = self.has_escapes.then(|| ahead.find('\\')).flatten();
            match escape.map(|escape| from + escape) {
                Some(escape) if escape < close => {
                    let escaped = inner.get(escape + 1..)?.chars().next()?;
                    from = escape + 1 + escaped.len_utf8();
                }
                _ => return Some(self.open.len() + close + self.close.len()),
            }
        }
    }
}

/// What else holds lines together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whole {
    Nothing,
    /// A bracket, up to the one that closes it.
    Brackets,
    /// A part of a page between two rows of ticks.
    Fences,
    /// A statement, up to its `;`.
    Statements,
}

/// How a language writes what may run over several lines.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Syntax {
    /// What makes the rest of a line a note.
    notes: &'static [&'static str],
    /// The spans, one before those that its sign begins with.
    spans: &'static [Span],
    /// Whether `<<EOF` begins a document that a line `EOF` ends.
    has_documents: bool,
    /// Whether a `\` takes the meaning from the sign behind it outside a text, and a note begins only behind a space.
    is_shell: bool,
    whole: Whole,
    /// The words that begin a line which goes on with the block above it at the same depth. With `{` one that stands so on a
    /// line of its own counts too.
    joins: &'static [&'static str],
}

const NOTE: Span = Span {
    open: "/*",
    close: "*/",
    has_escapes: false,
    kind: Some(Kind::Note),
};
const LINED: Syntax = Syntax {
    notes: &["//"],
    spans: &[NOTE, Span::short("\""), Span::short("'")],
    has_documents: false,
    is_shell: false,
    whole: Whole::Nothing,
    joins: &["{", "else", "catch"],
};
const FENCED: Syntax = Syntax {
    notes: &[],
    spans: &[],
    whole: Whole::Fences,
    joins: &[],
    ..LINED
};
const GO: Syntax = Syntax {
    spans: &[
        NOTE,
        Span::long("`", "`", false),
        Span::short("\""),
        Span::short("'"),
    ],
    ..LINED
};
const PYTHON: Syntax = Syntax {
    notes: &["#"],
    spans: &[
        Span::long("\"\"\"", "\"\"\"", true),
        Span::long("'''", "'''", true),
        Span::short("\""),
        Span::short("'"),
    ],
    joins: &["elif", "else", "except", "finally"],
    ..LINED
};
const RUST: Syntax = Syntax {
    spans: &[
        NOTE,
        Span::long("r##\"", "\"##", false),
        Span::long("r#\"", "\"#", false),
        Span::long("r\"", "\"", false),
        Span::plain("'\"'"),
        Span::plain("'\\\"'"),
        Span::long("\"", "\"", true),
    ],
    joins: &["{", "else", "where"],
    ..LINED
};
const SCRIPT: Syntax = Syntax {
    spans: &[
        NOTE,
        Span::long("`", "`", true),
        Span::short("\""),
        Span::short("'"),
    ],
    joins: &["{", "catch", "else", "finally"],
    ..LINED
};
const SHELL: Syntax = Syntax {
    notes: &["#"],
    spans: &[
        Span::plain("<<<"),
        Span::long("'", "'", false),
        Span::long("\"", "\"", true),
    ],
    has_documents: true,
    is_shell: true,
    whole: Whole::Nothing,
    joins: &["{", "do", "done", "elif", "else", "esac", "fi", "then"],
};
const SQL: Syntax = Syntax {
    notes: &["--"],
    spans: &[
        NOTE,
        Span::long("E'", "'", true),
        Span::long("e'", "'", true),
        Span::long("'", "'", false),
        Span::long("\"", "\"", false),
    ],
    whole: Whole::Statements,
    joins: &[],
    ..LINED
};
const STYLE: Syntax = Syntax {
    notes: &[],
    joins: &["{"],
    ..LINED
};
const TERRAFORM: Syntax = Syntax {
    notes: &["#", "//"],
    spans: &[NOTE, Span::short("\"")],
    has_documents: true,
    joins: &[],
    ..LINED
};
const TOML: Syntax = Syntax {
    whole: Whole::Brackets,
    joins: &[],
    ..PYTHON
};

/// The languages by the ends of their files' names; the others write nothing that runs on past its depth.
const LANGUAGES: [(&str, Syntax); 20] = [
    ("css", STYLE),
    ("go", GO),
    ("hcl", TERRAFORM),
    ("js", SCRIPT),
    ("jsx", SCRIPT),
    ("md", FENCED),
    ("mjs", SCRIPT),
    ("move", RUST),
    ("nr", RUST),
    ("proto", LINED),
    ("py", PYTHON),
    ("rs", RUST),
    ("sh", SHELL),
    ("sol", LINED),
    ("sql", SQL),
    ("tf", TERRAFORM),
    ("tfvars", TERRAFORM),
    ("toml", TOML),
    ("ts", SCRIPT),
    ("tsx", SCRIPT),
];

impl Syntax {
    /// That of the files whose names end with `end`.
    pub(crate) fn of(end: &str) -> Option<&'static Syntax> {
        let language = LANGUAGES.iter().find(|(of, _)| *of == end);
        language.map(|(_, syntax)| syntax)
    }

    /// Of each line of `text` what it goes on with. A sign that nothing closes begins nothing.
    pub(crate) fn runs(&self, text: &str) -> Vec<Option<Run>> {
        let begins = text.split_inclusive('\n').scan(0, |at, line| {
            let begin = *at;
            *at += line.len();
            Some(begin)
        });
        let begins: Vec<usize> = begins.collect();
        let scan = Scan {
            syntax: self,
            text,
            at: 0,
            runs: vec![None; begins.len()],
            begins,
            missing: BTreeSet::new(),
            documents: Vec::new(),
            open: Open::default(),
        };
        match self.whole {
            Whole::Fences => scan.fences(),
            _ => scan.all(),
        }
    }

    /// Whether `line` goes on by its first word with the block above it at the same depth.
    pub(crate) fn joins(&self, line: &str) -> bool {
        let is_word = |sign: char| sign.is_alphanumeric() || sign == '_';
        let word = line.trim_start().split(|sign| !is_word(sign)).next();
        word.is_some_and(|word| !word.is_empty() && self.joins.contains(&word))
    }

    /// Whether `line` begins the body of what `above` says, the nearest line above it that stands no deeper.
    pub(crate) fn is_body(&self, line: &str, above: &str) -> bool {
        let ends = [',', ';', ':', '(', '[', '{', '}'];
        self.joins.contains(&"{")
            && line.trim_start().starts_with('{')
            && (!above.trim_end().ends_with(ends) || self.joins(above))
    }
}

/// The statement or the bracket that is open.
#[derive(Clone, Copy, Debug, Default)]
struct Open {
    /// The byte where it begins.
    from: Option<usize>,
    /// How many blocks or brackets are open in it.
    depth: usize,
    is_create: bool,
    /// Whether it makes a function, whose body may hold statements.
    is_routine: bool,
}

/// One reading of a text.
struct Scan<'t> {
    syntax: &'t Syntax,
    text: &'t str,
    /// The byte that is read next.
    at: usize,
    /// The bytes where the lines begin.
    begins: Vec<usize>,
    runs: Vec<Option<Run>>,
    /// The signs that nothing further down closes.
    missing: BTreeSet<&'t str>,
    /// The documents that begin on the next line, each by the byte that names it and the line that ends it.
    documents: Vec<(usize, &'t str)>,
    open: Open,
}

impl<'t> Scan<'t> {
    fn rest(&self) -> &'t str {
        self.text.get(self.at..).unwrap_or_default()
    }

    fn line_of(&self, byte: usize) -> usize {
        let begun = self.begins.partition_point(|begin| *begin <= byte);
        begun.saturating_sub(1)
    }

    /// Has the lines that the bytes from `from` to `until` reach go on with the first of them, but those that go on already.
    fn mark(&mut self, from: usize, until: usize, kind: Kind) {
        let first = self.line_of(from);
        let last = self.line_of(until.saturating_sub(1));
        for line in self.runs.iter_mut().take(last + 1).skip(first + 1) {
            line.get_or_insert(Run { from: first, kind });
        }
    }

    fn all(mut self) -> Vec<Option<Run>> {
        while let Some(sign) = self.rest().chars().next() {
            let read = if sign == '\n' {
                self.documents(1)
            } else {
                self.note()
                    .or_else(|| self.span())
                    .or_else(|| self.quoted())
                    .or_else(|| self.document())
                    .unwrap_or_else(|| self.sign(sign))
            };
            self.at += read;
        }
        if let (Whole::Statements, Some(from)) = (self.syntax.whole, self.open.from) {
            self.mark(from, self.text.trim_end().len(), Kind::Text);
        }
        self.runs
    }

    /// The bytes of a note up to the end of its line.
    fn note(&self) -> Option<usize> {
        let before = self.text.get(..self.at).unwrap_or_default();
        let is_apart = before.chars().next_back().is_none_or(char::is_whitespace);
        let rest = self.rest();
        let mut notes = self.syntax.notes.iter();
        let is_note = notes.any(|sign| rest.starts_with(sign));
        (is_note && (is_apart || !self.syntax.is_shell))
            .then(|| rest.find('\n').unwrap_or(rest.len()))
    }

    /// The bytes of a text or a long note.
    fn span(&mut self) -> Option<usize> {
        let rest = self.rest();
        for span in self.syntax.spans {
            if !rest.starts_with(span.open) || self.missing.contains(span.close) {
                continue;
            }
            match (span.len(rest), span.kind) {
                (Some(len), kind) => {
                    if kind != Some(Kind::Note) {
                        self.open.from.get_or_insert(self.at);
                    }
                    if let Some(kind) = kind {
                        self.mark(self.at, self.at + len, kind);
                    }
                    return Some(len);
                }
                (None, Some(_)) => {
                    self.missing.insert(span.close);
                }
                (None, None) => {}
            }
        }
        None
    }

    /// The bytes of a text of SQL between two signs such as `$$` or `$body$`.
    fn quoted(&mut self) -> Option<usize> {
        let rest = self.rest();
        let named = rest.strip_prefix('$')?;
        if self.syntax.whole != Whole::Statements {
            return None;
        }
        let name = named.find(|sign: char| !sign.is_alphanumeric() && sign != '_')?;
        let is_sign = named.get(name..)?.starts_with('$')
            && !named.starts_with(|sign: char| sign.is_ascii_digit());
        let (sign, inner) = rest.split_at_checked(name + 2).filter(|_| is_sign)?;
        if self.missing.contains(sign) {
            return None;
        }
        let Some(close) = inner.find(sign) else {
            self.missing.insert(sign);
            return None;
        };
        let len = sign.len() + close + sign.len();
        self.mark(self.at, self.at + len, Kind::Text);
        Some(len)
    }

    /// The bytes that name a document, which begins on the next line.
    fn document(&mut self) -> Option<usize> {
        let rest = self.rest();
        let named = rest
            .strip_prefix("<<")
            .filter(|_| self.syntax.has_documents)?;
        let named = named.trim_start_matches(['-', '~', ' ', '\\', '\'', '"']);
        let is_name = |sign: char| sign.is_ascii_alphanumeric() || sign == '_';
        let end = named.find(|sign| !is_name(sign)).unwrap_or(named.len());
        let name = named.get(..end).filter(|name| !name.is_empty())?;
        self.documents.push((self.at, name));
        let behind = named.get(end..)?.trim_start_matches(['\'', '"']);
        Some(rest.len() - behind.len())
    }

    /// The bytes of the documents that begin `skipped` bytes from here, with these.
    fn documents(&mut self, skipped: usize) -> usize {
        let mut read = skipped;
        for (from, name) in std::mem::take(&mut self.documents) {
            if self.missing.contains(name) {
                continue;
            }
            let rest = self.rest().get(read..).unwrap_or_default();
            let mut until = read;
            let last = rest.split_inclusive('\n').find(|line| {
                until += line.len();
                line.trim() == name
            });
            if last.is_some() {
                self.mark(from, self.at + until, Kind::Text);
                read = until;
            } else {
                self.missing.insert(name);
            }
        }
        read
    }

    /// The bytes of what begins with `sign` and is neither a text nor a note.
    fn sign(&mut self, sign: char) -> usize {
        let len = sign.len_utf8();
        if self.syntax.is_shell && sign == '\\' {
            let escaped = self.rest().chars().nth(1).filter(|sign| *sign != '\n');
            return len + escaped.map_or(0, char::len_utf8);
        }
        match self.syntax.whole {
            Whole::Brackets => {
                self.bracket(sign);
                len
            }
            Whole::Statements => self.statement(sign),
            Whole::Nothing | Whole::Fences => len,
        }
    }

    fn bracket(&mut self, sign: char) {
        match sign {
            '[' | '{' => {
                if self.open.depth == 0 {
                    self.open.from = Some(self.at);
                }
                self.open.depth += 1;
            }
            ']' | '}' if self.open.depth > 0 => {
                self.open.depth -= 1;
                if let Some(from) = self.open.from.filter(|_| self.open.depth == 0) {
                    self.mark(from, self.at + 1, Kind::Text);
                }
            }
            _ => {}
        }
    }

    /// Reads a word or a sign of a statement of SQL, and gives its bytes.
    fn statement(&mut self, sign: char) -> usize {
        if sign.is_whitespace() {
            return sign.len_utf8();
        }
        let rest = self.rest();
        if sign == '\\' {
            // A command of `psql` ends with its line, and some send the statement before them, as a `;` does.
            let command = rest.split(char::is_whitespace).next().unwrap_or_default();
            let sends = command.starts_with("\\g")
                || ["\\;", "\\crosstabview", "\\watch"].contains(&command);
            if let Some(from) = self.open.from.filter(|_| sends) {
                self.mark(from, self.at + 1, Kind::Text);
                self.open = Open::default();
            }
            return rest.find('\n').unwrap_or(rest.len());
        }
        let from = *self.open.from.get_or_insert(self.at);
        if sign == ';' && self.open.depth == 0 {
            self.mark(from, self.at + 1, Kind::Text);
            self.open = Open::default();
            return 1;
        }
        let end = rest.find(|sign: char| !sign.is_alphanumeric() && sign != '_');
        let word = rest.get(..end.unwrap_or(rest.len())).unwrap_or_default();
        if word.is_empty() {
            return sign.len_utf8();
        }
        let is = |words: &[&str]| words.iter().any(|one| word.eq_ignore_ascii_case(one));
        let is_routine = self.open.is_routine;
        if from == self.at {
            self.open.is_create = is(&["create"]);
        } else if self.open.is_create && is(&["function", "procedure", "trigger"]) {
            self.open.is_routine = true;
        } else if is_routine && is(&["begin", "case"]) {
            self.open.depth += 1;
        } else if is_routine && is(&["end"]) {
            self.open.depth = self.open.depth.saturating_sub(1);
        }
        word.len()
    }

    /// The same of a page, whose fenced parts begin and end with a row of ticks.
    fn fences(mut self) -> Vec<Option<Run>> {
        let mut open: Option<(usize, &str)> = None;
        for (line, from) in self.text.split_inclusive('\n').zip(self.begins.clone()) {
            let line = line.trim();
            let sign = line.chars().next().filter(|sign| ['`', '~'].contains(sign));
            let behind = sign.map_or(line, |sign| line.trim_start_matches(sign));
            let row = line.strip_suffix(behind).filter(|row| row.len() >= 3);
            match (open, row) {
                (None, Some(row)) if !behind.contains('`') => open = Some((from, row)),
                (Some((begun, first)), Some(row))
                    if behind.is_empty() && row.starts_with(first) =>
                {
                    self.mark(begun, from + 1, Kind::Text);
                    open = None;
                }
                _ => {}
            }
        }
        self.runs
    }
}

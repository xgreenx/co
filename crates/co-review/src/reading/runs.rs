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
    /// A text that stands deeper than its name, as one behind a `|` in YAML: what looks like a note in it is none.
    Body,
}

/// That a line goes on with what the line `from` began, both counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) from: usize,
    pub(crate) kind: Kind,
}

/// What the lines of a text go on with.
#[derive(Clone, Debug, Default)]
pub(crate) struct Runs {
    /// For each line.
    pub(crate) lines: Vec<Option<Run>>,
    /// The lines with a sign that opens something which nothing below closes.
    pub(crate) unclosed: BTreeSet<usize>,
}

/// Where in a template a sign stands.
enum Within {
    Text,
    /// In a `${…}`, with so many brackets open.
    Hole(usize),
}

/// What stands between two signs.
#[derive(Clone, Copy, Debug)]
struct Span {
    open: &'static str,
    close: &'static str,
    /// Whether a `\` takes the meaning from the sign behind it.
    has_escapes: bool,
    /// Whether a `${…}` in it holds code, with texts of its own.
    has_holes: bool,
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
            has_holes: false,
            kind: Some(Kind::Text),
        }
    }

    /// A text between two ticks that may hold code.
    const fn template() -> Span {
        Span {
            has_holes: true,
            ..Span::long("`", "`", true)
        }
    }

    /// A text on one line.
    const fn short(sign: &'static str) -> Span {
        Span {
            open: sign,
            close: sign,
            has_escapes: true,
            has_holes: false,
            kind: None,
        }
    }

    /// Signs that begin nothing where they stand together.
    const fn plain(signs: &'static str) -> Span {
        Span {
            open: signs,
            close: "",
            has_escapes: false,
            has_holes: false,
            kind: None,
        }
    }

    /// The bytes that it takes at the beginning of `rest`, where it ends there.
    fn len(&self, rest: &str) -> Option<usize> {
        let inner = rest.strip_prefix(self.open)?;
        if self.has_holes {
            return Span::template_len(inner).map(|len| self.open.len() + len);
        }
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

    /// The bytes of a template behind the tick that opens it.
    fn template_len(inner: &str) -> Option<usize> {
        let mut open = vec![Within::Text];
        let mut signs = inner.char_indices().peekable();
        while let Some((at, sign)) = signs.next() {
            match (open.last_mut()?, sign) {
                (_, '\\') => {
                    signs.next();
                }
                (Within::Text, '`') => {
                    open.pop();
                    if open.is_empty() {
                        return Some(at + 1);
                    }
                }
                (Within::Text, '$') => {
                    if signs.next_if(|(_, next)| *next == '{').is_some() {
                        open.push(Within::Hole(0));
                    }
                }
                (Within::Hole(_), '`') => open.push(Within::Text),
                (Within::Hole(depth), '{') => *depth += 1,
                (Within::Hole(0), '}') => {
                    open.pop();
                }
                (Within::Hole(depth), '}') => *depth -= 1,
                _ => {}
            }
        }
        None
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
    /// A text below a name with a `|` or a `>`, as far as it stands deeper.
    Bodies,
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
    /// Whether a pattern may stand between two `/`.
    has_patterns: bool,
    whole: Whole,
    /// The words that begin a line which goes on with the block above it at the same depth. With `{` one that stands so on a
    /// line of its own counts too.
    joins: &'static [&'static str],
}

const NOTE: Span = Span {
    open: "/*",
    close: "*/",
    has_escapes: false,
    has_holes: false,
    kind: Some(Kind::Note),
};
const LINED: Syntax = Syntax {
    notes: &["//"],
    spans: &[NOTE, Span::short("\""), Span::short("'")],
    has_documents: false,
    is_shell: false,
    has_patterns: false,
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
    spans: &[NOTE, Span::template(), Span::short("\""), Span::short("'")],
    has_patterns: true,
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
    joins: &["{", "do", "done", "elif", "else", "esac", "fi", "then"],
    ..LINED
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

const YAML: Syntax = Syntax {
    whole: Whole::Bodies,
    ..FENCED
};

/// The languages by the ends of their files' names; the others write nothing that runs on past its depth.
const LANGUAGES: [(&str, Syntax); 22] = [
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
    ("yaml", YAML),
    ("yml", YAML),
];

impl Syntax {
    /// That of the files whose names end with `end`.
    pub(crate) fn of(end: &str) -> Option<&'static Syntax> {
        let language = LANGUAGES.iter().find(|(of, _)| *of == end);
        language.map(|(_, syntax)| syntax)
    }

    /// Of each line of `text` what it goes on with. A sign that nothing closes begins nothing.
    pub(crate) fn runs(&self, text: &str) -> Runs {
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
            runs: Runs {
                lines: vec![None; begins.len()],
                unclosed: BTreeSet::new(),
            },
            begins,
            missing: BTreeSet::new(),
            documents: Vec::new(),
            open: Open::default(),
        };
        match self.whole {
            Whole::Fences => scan.fences(),
            Whole::Bodies => scan.bodies(),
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

/// A document in a script.
struct Document<'t> {
    /// The byte that names it.
    from: usize,
    /// The line that ends it.
    name: &'t str,
    /// Whether that line may stand deeper.
    is_deep: bool,
}

/// One reading of a text.
struct Scan<'t> {
    syntax: &'t Syntax,
    text: &'t str,
    /// The byte that is read next.
    at: usize,
    /// The bytes where the lines begin.
    begins: Vec<usize>,
    runs: Runs,
    /// The signs that nothing further down closes.
    missing: BTreeSet<&'t str>,
    /// The documents that begin on the next line.
    documents: Vec<Document<'t>>,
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
        for line in self.runs.lines.iter_mut().take(last + 1).skip(first + 1) {
            line.get_or_insert(Run { from: first, kind });
        }
    }

    /// Notes that what the byte `from` opens has no end.
    fn lacks_end(&mut self, from: usize) {
        let line = self.line_of(from);
        self.runs.unclosed.insert(line);
    }

    fn all(mut self) -> Runs {
        while let Some(sign) = self.rest().chars().next() {
            let read = if sign == '\n' {
                self.documents(1)
            } else {
                self.note()
                    .or_else(|| self.span())
                    .or_else(|| self.pattern())
                    .or_else(|| self.quoted())
                    .or_else(|| self.document())
                    .unwrap_or_else(|| self.sign(sign))
            };
            self.at += read;
        }
        match (self.syntax.whole, self.open.from) {
            // The last statement of a file needs no sign at its end.
            (Whole::Statements, Some(from)) => {
                self.mark(from, self.text.trim_end().len(), Kind::Text);
            }
            (Whole::Brackets, Some(from)) if self.open.depth > 0 => self.lacks_end(from),
            _ => {}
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
            if !rest.starts_with(span.open) {
                continue;
            }
            if self.missing.contains(span.close) {
                self.lacks_end(self.at);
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
                    self.lacks_end(self.at);
                }
                // It goes on below, as some languages let it.
                (None, None)
                    if rest.lines().next().is_some_and(|line| line.ends_with('\\')) =>
                {
                    self.lacks_end(self.at);
                }
                (None, None) => {}
            }
        }
        None
    }

    /// The bytes of a pattern such as `/["'`]/`, whose signs begin no text.
    fn pattern(&self) -> Option<usize> {
        let inner = self.rest().strip_prefix('/')?;
        let before = self.text.get(..self.at)?.trim_end();
        // Behind a value a `/` divides.
        let begins = |sign| "(,=:[!&|?{;>".contains(sign);
        let is_first =
            before.is_empty() || before.ends_with(begins) || before.ends_with("return");
        if !self.syntax.has_patterns || !is_first {
            return None;
        }
        let mut is_choice = false;
        let mut signs = inner.lines().next()?.char_indices();
        while let Some((at, sign)) = signs.next() {
            match sign {
                '\\' => {
                    signs.next();
                }
                '[' => is_choice = true,
                ']' => is_choice = false,
                '/' if !is_choice => return Some(at + 2),
                _ => {}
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
        let known = self.missing.contains(sign);
        let Some(close) = inner.find(sign).filter(|_| !known) else {
            self.missing.insert(sign);
            self.lacks_end(self.at);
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
        let before = self.begins.get(self.line_of(self.at));
        let before = before.and_then(|begin| self.text.get(*begin..self.at));
        let sum = before.and_then(|before| before.rsplit_once("(("));
        // In a sum the sign moves bits.
        if self.syntax.is_shell && sum.is_some_and(|(_, sum)| !sum.contains("))")) {
            return None;
        }
        // In Terraform it may in each form.
        let is_deep = !self.syntax.is_shell || named.starts_with('-');
        let named = named.trim_start_matches(['-', '~', ' ', '\\', '\'', '"']);
        let is_name = |sign: char| sign.is_ascii_alphanumeric() || sign == '_';
        let end = named.find(|sign| !is_name(sign)).unwrap_or(named.len());
        let name = named.get(..end).filter(|name| !name.is_empty())?;
        self.documents.push(Document {
            from: self.at,
            name,
            is_deep,
        });
        let behind = named.get(end..)?.trim_start_matches(['\'', '"']);
        Some(rest.len() - behind.len())
    }

    /// The bytes of the documents that begin `skipped` bytes from here, with these.
    fn documents(&mut self, skipped: usize) -> usize {
        let mut read = skipped;
        for Document {
            from,
            name,
            is_deep,
        } in std::mem::take(&mut self.documents)
        {
            if self.missing.contains(name) {
                self.lacks_end(from);
                continue;
            }
            let rest = self.rest().get(read..).unwrap_or_default();
            let mut until = read;
            let last = rest.split_inclusive('\n').find(|line| {
                until += line.len();
                line.trim() == name && (is_deep || line.starts_with(name))
            });
            if last.is_some() {
                self.mark(from, self.at + until, Kind::Text);
                read = until;
            } else {
                self.missing.insert(name);
                self.lacks_end(from);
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
            Whole::Nothing | Whole::Fences | Whole::Bodies => len,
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
    fn fences(mut self) -> Runs {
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
        if let Some((begun, _)) = open {
            self.lacks_end(begun);
        }
        self.runs
    }

    /// The same of YAML.
    fn bodies(mut self) -> Runs {
        let mut open: Option<(usize, usize)> = None;
        for (at, line) in self.text.lines().enumerate() {
            let full = line.trim();
            if full.is_empty() {
                continue;
            }
            let depth = line.len() - line.trim_start().len();
            if let Some((from, _)) = open.filter(|(_, name)| depth > *name) {
                if let Some(run) = self.runs.lines.get_mut(at) {
                    *run = Some(Run {
                        from,
                        kind: Kind::Body,
                    });
                }
                continue;
            }
            let sign = full.rsplit(' ').next().unwrap_or_default();
            let sizes = |sign: char| "+-123456789".contains(sign);
            let is_named = ["|", ">"].contains(&sign.trim_end_matches(sizes));
            open = (is_named && !full.starts_with('#')).then_some((at, depth));
        }
        self.runs
    }
}

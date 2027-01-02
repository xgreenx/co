//! The lines of a file that belong to what a line above them began, however deep they stand: a text in quotes, a document in a
//! script, a long note, a statement of SQL, a fenced part of a page.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use crate::fence::FENCE;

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
    /// The lines of a shell's `case` that stand as deep as it does, such as its patterns.
    pub(crate) of_case: BTreeSet<usize>,
    /// The byte where a text begins that goes on below, by its first line.
    texts: BTreeMap<usize, usize>,
}

/// Where in a text of a shell in double quotes a sign stands.
enum Quoted {
    Text,
    /// In a `$(…)`, with so many brackets open; and whether it is a sum, in which `<<` moves bits.
    Command {
        open: usize,
        is_sum: bool,
    },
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
    /// Whether a `$(…)` in it holds commands, with texts of their own.
    has_commands: bool,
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
            has_commands: false,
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

    /// A text of a shell that may hold commands.
    const fn quotes() -> Span {
        Span {
            has_commands: true,
            ..Span::long("\"", "\"", true)
        }
    }

    /// A text on one line.
    const fn short(sign: &'static str) -> Span {
        Span {
            open: sign,
            close: sign,
            has_escapes: true,
            has_holes: false,
            has_commands: false,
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
            has_commands: false,
            kind: None,
        }
    }

    /// The bytes that it takes at the beginning of `rest`, where it ends there.
    fn len(&self, rest: &str) -> Option<usize> {
        let inner = rest.strip_prefix(self.open)?;
        if self.has_holes {
            return Span::template_len(inner).map(|len| self.open.len() + len);
        }
        if self.has_commands {
            return Span::quotes_len(inner).map(|len| self.open.len() + len);
        }
        let Some(first) = self.close.chars().next() else {
            return Some(self.open.len());
        };
        let is_short = self.kind.is_none();
        let stops = |sign| {
            sign == first || self.has_escapes && sign == '\\' || is_short && sign == '\n'
        };
        let mut from = 0;
        loop {
            let at = from + inner.get(from..)?.find(stops)?;
            let ahead = inner.get(at..)?;
            if ahead.starts_with(self.close) {
                return Some(self.open.len() + at + self.close.len());
            }
            let mut signs = ahead.chars();
            let sign = signs.next()?;
            let escaped = (self.has_escapes && sign == '\\').then(|| signs.next());
            let escaped = match escaped {
                Some(escaped) => Some(escaped?),
                None => None,
            };
            if is_short && [Some(sign), escaped].contains(&Some('\n')) {
                return None;
            }
            from = at + sign.len_utf8() + escaped.map_or(0, char::len_utf8);
        }
    }

    /// The bytes of a text of a shell behind the `"` that opens it.
    fn quotes_len(inner: &str) -> Option<usize> {
        let mut open = vec![Quoted::Text];
        let mut documents: Vec<Named<'_>> = Vec::new();
        let mut at = 0;
        loop {
            let rest = inner.get(at..)?;
            let sign = rest.chars().next()?;
            at += match (open.last_mut()?, sign) {
                (_, '\\') => 1 + rest.chars().nth(1)?.len_utf8(),
                (Quoted::Text, '"') => {
                    open.pop();
                    if open.is_empty() {
                        return Some(at + 1);
                    }
                    1
                }
                (_, '$') if rest.starts_with("$(") => {
                    open.push(Quoted::Command {
                        open: 0,
                        is_sum: rest.starts_with("$(("),
                    });
                    2
                }
                (Quoted::Text, _) => sign.len_utf8(),
                (Quoted::Command { .. }, '"') => {
                    open.push(Quoted::Text);
                    1
                }
                (Quoted::Command { .. }, '\'') => {
                    Span::long("'", "'", false).len(rest)?
                }
                (Quoted::Command { .. }, '$') if rest.starts_with("$'") => {
                    Span::long("$'", "'", true).len(rest)?
                }
                (Quoted::Command { .. }, '#') if Span::begins_word(inner, at) => {
                    rest.find('\n')?
                }
                (Quoted::Command { is_sum: false, .. }, '<')
                    if rest.starts_with("<<") =>
                {
                    match Named::of(rest) {
                        Some(named) => {
                            let len = named.len;
                            documents.push(named);
                            len
                        }
                        None => 2,
                    }
                }
                (Quoted::Command { .. }, '\n') => {
                    let mut len = 1;
                    for named in documents.drain(..) {
                        len += named.text_len(rest.get(len..)?)?;
                    }
                    len
                }
                (Quoted::Command { is_sum: false, .. }, '(')
                    if rest.starts_with("((") =>
                {
                    open.push(Quoted::Command {
                        open: 0,
                        is_sum: true,
                    });
                    1
                }
                (Quoted::Command { open, .. }, '(') => {
                    *open += 1;
                    1
                }
                (Quoted::Command { open: 0, .. }, ')') => {
                    open.pop();
                    1
                }
                (Quoted::Command { open, .. }, ')') => {
                    *open -= 1;
                    1
                }
                (Quoted::Command { .. }, _) => sign.len_utf8(),
            };
        }
    }

    /// Whether a word of a shell may begin at the byte `at` of `text`.
    fn begins_word(text: &str, at: usize) -> bool {
        let before = text.get(..at).and_then(|text| text.chars().next_back());
        before.is_none_or(|sign| sign.is_whitespace() || ";|&()".contains(sign))
    }

    /// The bytes of a template behind the tick that opens it.
    fn template_len(inner: &str) -> Option<usize> {
        let mut open = vec![Within::Text];
        // Up to where nothing closes a pattern, by an earlier one of that line.
        let mut failed = 0;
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
                (Within::Hole(_), '\'' | '"') => {
                    let quote = if sign == '"' { "\"" } else { "'" };
                    let len = inner
                        .get(at..)
                        .and_then(|rest| Span::short(quote).len(rest));
                    let end = at + len.unwrap_or_default();
                    while signs.next_if(|(at, _)| *at < end).is_some() {}
                }
                (Within::Hole(_), '/')
                    if at >= failed
                        && inner.get(..at).is_some_and(Span::begins_pattern) =>
                {
                    let rest = inner.get(at..)?;
                    let len = Span::pattern_len(rest);
                    if len.is_none() {
                        failed = at + rest.find('\n').unwrap_or(rest.len());
                    }
                    let end = at + len.unwrap_or_default();
                    while signs.next_if(|(at, _)| *at < end).is_some() {}
                }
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

    /// Whether a `/` behind `before` begins a pattern of a script: behind a value it divides.
    fn begins_pattern(before: &str) -> bool {
        let before = before.trim_end();
        let begins = |sign| "(,=:[!&|?{;>".contains(sign);
        before.is_empty() || before.ends_with(begins) || before.ends_with("return")
    }

    /// The bytes of the pattern that the `/` at the beginning of `rest` begins, where one on its line closes it.
    fn pattern_len(rest: &str) -> Option<usize> {
        let mut is_choice = false;
        let mut signs = rest.char_indices().skip(1);
        while let Some((at, sign)) = signs.next() {
            match sign {
                '\n' => return None,
                '\\' => {
                    signs.next().filter(|(_, sign)| *sign != '\n')?;
                }
                '[' => is_choice = true,
                ']' => is_choice = false,
                '/' if !is_choice => return Some(at + 1),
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
    has_commands: false,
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
        Span::long("r###\"", "\"###", false),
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
        Span::long("$'", "'", true),
        Span::long("'", "'", false),
        Span::quotes(),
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
const LANGUAGES: [(&str, Syntax); 25] = [
    ("cjs", SCRIPT),
    ("css", STYLE),
    ("cts", SCRIPT),
    ("go", GO),
    ("hcl", TERRAFORM),
    ("js", SCRIPT),
    ("jsx", SCRIPT),
    ("md", FENCED),
    ("mjs", SCRIPT),
    ("move", RUST),
    ("mts", SCRIPT),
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
        let mut scan = Scan {
            syntax: self,
            text,
            at: 0,
            runs: Runs {
                lines: vec![None; begins.len()],
                unclosed: BTreeSet::new(),
                of_case: BTreeSet::new(),
                texts: BTreeMap::new(),
            },
            begins,
            missing: BTreeSet::new(),
            failed: BTreeMap::new(),
            tags: match self.whole {
                Whole::Statements => text.tags(),
                _ => BTreeMap::new(),
            },
            ends: BTreeMap::new(),
            is_sum: false,
            documents: Vec::new(),
            open: Open::default(),
        };
        if self.has_documents {
            for (at, line) in text.lines().enumerate() {
                scan.ends.entry(line.trim()).or_default().push(at);
            }
        }
        let mut runs = match self.whole {
            Whole::Fences => scan.fences(),
            Whole::Bodies => scan.bodies(),
            _ => scan.all(),
        };
        if self.is_shell {
            runs.finds_cases(text);
        }
        runs
    }

    /// Whether `line` goes on by its first word with the block above it at the same depth.
    pub(crate) fn joins(&self, line: &str) -> bool {
        let is_word = |sign: char| sign.is_alphanumeric() || sign == '_';
        let line = line.trim_start();
        let end = line.find(|sign| !is_word(sign)).unwrap_or(line.len());
        let (word, behind) = line.split_at(end);
        // Of a name such as `done=0` it is the beginning alone.
        let is_whole = |sign: char| {
            sign.is_whitespace()
                || "(){;:|&<>".contains(sign)
                // As in `except*` of Python. In a shell it makes a pattern of the word.
                || sign == '*' && !self.is_shell
        };
        !word.is_empty()
            && self.joins.contains(&word)
            && behind.chars().next().is_none_or(is_whole)
    }

    /// Whether `line` begins the body of what `above` says, the nearest line above it that stands no deeper.
    pub(crate) fn is_body(&self, line: &str, above: &str) -> bool {
        let ends = [',', ';', ':', '(', '[', '{', '}'];
        self.joins.contains(&"{")
            && line.trim_start().starts_with('{')
            && (!above.trim_end().ends_with(ends) || self.joins(above))
    }
}

impl Runs {
    /// Finds the lines between each `case` of a shell and its `esac` that stand as deep as it does.
    fn finds_cases(&mut self, text: &str) {
        // The depth of each `case` that is open, with the lines as deep as it since.
        let mut open: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut begin = 0;
        for (at, line) in text.split_inclusive('\n').enumerate() {
            let begun = begin;
            begin += line.len();
            let code = line.trim_start();
            if self.lines.get(at).copied().flatten().is_some()
                || code.is_empty()
                || code.starts_with('#')
            {
                continue;
            }
            let depth = line.len() - code.len();
            if let Some((_, level)) = open.last_mut().filter(|(case, _)| *case == depth) {
                level.push(at);
            }
            // The lines of a text that goes on below are passed over, so what it opens here would never end.
            let own = self
                .texts
                .get(&at)
                .and_then(|text| line.get(..text - begun));
            let mut before = "";
            let words = own.unwrap_or(line).split_whitespace();
            for word in words.take_while(|word| !word.starts_with('#')) {
                let is_first = before.is_empty()
                    || before.ends_with([';', '&', '|', '(', ')', '{'])
                    || ["do", "else", "then"].contains(&before);
                // It may stand between others in one word, as in `d;;esac)/bin`.
                let mut ahead = "";
                let signs = [';', '&', '|', '(', ')', '"', '`'];
                let ends = word.split_inclusive(signs).any(|part| {
                    let begins = match ahead {
                        "" => is_first,
                        ahead => ahead.ends_with([';', '&', '|', ')']),
                    };
                    ahead = part;
                    begins && part.trim_end_matches(signs) == "esac"
                });
                if ends {
                    self.of_case
                        .extend(open.pop().into_iter().flat_map(|(_, level)| level));
                }
                // A command may begin within a word, as in `a=$(case`.
                let (ahead, last) = word.rsplit_once('(').unwrap_or(("", word));
                let begins =
                    ahead.ends_with(['$', '<', '>']) || ahead.is_empty() && is_first;
                if begins && last == "case" {
                    open.push((depth, Vec::new()));
                }
                before = word;
            }
        }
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

/// What a `<<` says of the document that it begins.
struct Named<'t> {
    /// The line that ends it.
    name: &'t str,
    /// Whether a `-` stands before the name, so that tabs may stand before that line.
    is_dashed: bool,
    /// The bytes from the `<<` to behind the name.
    len: usize,
}

impl<'t> Named<'t> {
    /// That of the `<<` with which `rest` begins.
    fn of(rest: &'t str) -> Option<Named<'t>> {
        let named = rest.strip_prefix("<<")?;
        let is_dashed = named.starts_with('-');
        let named = named.trim_start_matches(['-', '~', ' ', '\\', '\'', '"']);
        let is_name = |sign: char| sign.is_ascii_alphanumeric() || sign == '_';
        let end = named.find(|sign| !is_name(sign)).unwrap_or(named.len());
        let name = named.get(..end).filter(|name| !name.is_empty())?;
        let behind = named.get(end..)?.trim_start_matches(['\'', '"']);
        Some(Named {
            name,
            is_dashed,
            len: rest.len() - behind.len(),
        })
    }

    /// The bytes of the document at the beginning of `text`, with the line that ends it.
    fn text_len(&self, text: &str) -> Option<usize> {
        let mut len = 0;
        for line in text.split_inclusive('\n') {
            len += line.len();
            let line = line.trim_end_matches('\n');
            let line = match self.is_dashed {
                true => line.trim_start_matches('\t'),
                false => line,
            };
            if line == self.name {
                return Some(len);
            }
        }
        None
    }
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
    /// The signs that nothing on their line closes, each with the byte where that line ends.
    failed: BTreeMap<&'static str, usize>,
    /// Where each sign such as `$body$` stands in a text of SQL.
    tags: BTreeMap<&'t str, Vec<usize>>,
    /// The lines that hold a word alone, by it: one ends a document.
    ends: BTreeMap<&'t str, Vec<usize>>,
    /// Whether a sum of a script is open, in which `<<` moves bits.
    is_sum: bool,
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

    /// Keeps where the text of `len` bytes from here begins, where it goes on below.
    fn keep_text(&mut self, len: usize) {
        let line = self.line_of(self.at);
        if self.line_of(self.at + len - 1) > line {
            self.runs.texts.insert(line, self.at);
        }
    }

    /// Notes that what the byte `from` opens has no end.
    fn lacks_end(&mut self, from: usize) {
        let line = self.line_of(from);
        self.runs.unclosed.insert(line);
    }

    /// Notes that nothing on this line closes `sign`.
    fn fails(&mut self, sign: &'static str) {
        let rest = self.rest();
        let end = self.at + rest.find('\n').unwrap_or(rest.len());
        self.failed.insert(sign, end);
        // It goes on below, as some languages let it.
        if self
            .text
            .get(..end)
            .is_some_and(|line| line.ends_with('\\'))
        {
            self.lacks_end(self.at);
        }
    }

    /// Whether nothing on this line closes `sign`, by an earlier one there.
    fn has_failed(&self, sign: &str) -> bool {
        self.failed.get(sign).is_some_and(|end| self.at < *end)
    }

    fn all(mut self) -> Runs {
        while let Some(sign) = self.rest().chars().next() {
            let read = if sign == '\n' {
                self.is_sum = false;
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
            if span.kind.is_none() && self.has_failed(span.close) {
                continue;
            }
            match (span.len(rest), span.kind) {
                (Some(len), kind) => {
                    if kind != Some(Kind::Note) {
                        self.open.from.get_or_insert(self.at);
                    }
                    if let Some(kind) = kind {
                        self.mark(self.at, self.at + len, kind);
                        self.keep_text(len);
                    }
                    return Some(len);
                }
                (None, Some(_)) => {
                    self.missing.insert(span.close);
                    self.lacks_end(self.at);
                }
                (None, None) => self.fails(span.close),
            }
        }
        None
    }

    /// The bytes of a pattern such as `/["'`]/`, whose signs begin no text.
    fn pattern(&mut self) -> Option<usize> {
        let rest = self.rest();
        if !rest.starts_with('/')
            || !self.syntax.has_patterns
            || self.has_failed("/")
            || !Span::begins_pattern(self.text.get(..self.at)?)
        {
            return None;
        }
        let len = Span::pattern_len(rest);
        if len.is_none() {
            self.fails("/");
        }
        len
    }

    /// The bytes of a text of SQL between two signs such as `$$` or `$body$`.
    fn quoted(&mut self) -> Option<usize> {
        let sign = self.rest().tag()?;
        let inner = self.at + sign.len();
        let ends = self.tags.get(sign)?;
        let end = ends.get(ends.partition_point(|end| *end < inner));
        let Some(end) = end.map(|end| end + sign.len()) else {
            self.lacks_end(self.at);
            return None;
        };
        self.mark(self.at, end, Kind::Text);
        Some(end - self.at)
    }

    /// The bytes that name a document, which begins on the next line.
    fn document(&mut self) -> Option<usize> {
        if !self.syntax.has_documents || self.is_sum {
            return None;
        }
        let Named {
            name,
            is_dashed,
            len,
        } = Named::of(self.rest())?;
        self.documents.push(Document {
            from: self.at,
            name,
            // In Terraform it may in each form.
            is_deep: is_dashed || !self.syntax.is_shell,
        });
        Some(len)
    }

    /// The bytes of the documents that begin `skipped` bytes from here, with these.
    fn documents(&mut self, skipped: usize) -> usize {
        let mut until = self.at + skipped;
        for Document {
            from,
            name,
            is_deep,
        } in std::mem::take(&mut self.documents)
        {
            let first = self.begins.partition_point(|begin| *begin < until);
            let ends = self.ends.get(name).filter(|_| !self.missing.contains(name));
            let ends = ends.map_or(&[][..], Vec::as_slice);
            let mut below = ends.iter().skip(ends.partition_point(|line| *line < first));
            let is_end = |line: &&usize| {
                let begin = self.begins.get(**line);
                let line = begin.and_then(|begin| self.text.get(*begin..));
                is_deep || line.is_some_and(|line| line.starts_with(name))
            };
            if let Some(last) = below.find(is_end) {
                let next = self.begins.get(last + 1);
                until = next.copied().unwrap_or(self.text.len());
                self.mark(from, until, Kind::Text);
            } else {
                self.missing.insert(name);
                self.lacks_end(from);
            }
        }
        until - self.at
    }

    /// The bytes of what begins with `sign` and is neither a text nor a note.
    fn sign(&mut self, sign: char) -> usize {
        let len = sign.len_utf8();
        if self.syntax.is_shell && sign == '\\' {
            let escaped = self.rest().chars().nth(1).filter(|sign| *sign != '\n');
            return len + escaped.map_or(0, char::len_utf8);
        }
        if self.syntax.is_shell && ['(', ')'].contains(&sign) {
            self.is_sum |= self.rest().starts_with("((");
            self.is_sum &= !self.rest().starts_with("))");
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
            let behind = rest.get(word.len()..).unwrap_or_default().trim_start();
            let end = behind.find(|sign: char| !sign.is_alphanumeric() && sign != '_');
            let next = behind
                .get(..end.unwrap_or(behind.len()))
                .unwrap_or_default();
            let ends =
                |words: &[&str]| words.iter().any(|one| next.eq_ignore_ascii_case(one));
            // What these end has opened nothing here.
            let is_inner = ends(&["if", "loop", "repeat", "while"]);
            if !is_inner {
                self.open.depth = self.open.depth.saturating_sub(1);
            }
            if is_inner || ends(&["case"]) {
                return rest.len() - behind.len() + next.len();
            }
        }
        word.len()
    }

    /// The same of a page, whose fenced parts begin and end with a row of ticks.
    fn fences(mut self) -> Runs {
        let mut open: Option<(usize, &str)> = None;
        for (line, from) in self.text.lines().zip(self.begins.clone()) {
            let Some(fence) = FENCE.captures(line) else {
                continue;
            };
            let row = fence.get(2).map_or("", |row| row.as_str());
            let behind = fence.get(3).map_or("", |behind| behind.as_str().trim());
            match open {
                None if !(row.starts_with('`') && behind.contains('`')) => {
                    open = Some((from, row));
                }
                Some((begun, first))
                    if behind.is_empty()
                        && fence.get(1).is_none()
                        && row.starts_with(first) =>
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

/// A text of SQL.
trait Tagged {
    /// The sign such as `$$` or `$body$` with which it begins.
    fn tag(&self) -> Option<&str>;

    /// Each such sign in it, with the bytes where it stands.
    fn tags(&self) -> BTreeMap<&str, Vec<usize>>;
}

impl Tagged for str {
    fn tag(&self) -> Option<&str> {
        let named = self.strip_prefix('$')?;
        let name = named.find(|sign: char| !sign.is_alphanumeric() && sign != '_')?;
        let is_sign = named.get(name..)?.starts_with('$')
            && !named.starts_with(|sign: char| sign.is_ascii_digit());
        self.get(..name + 2).filter(|_| is_sign)
    }

    fn tags(&self) -> BTreeMap<&str, Vec<usize>> {
        let mut tags: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (at, _) in self.match_indices('$') {
            if let Some(tag) = self.get(at..).and_then(Tagged::tag) {
                tags.entry(tag).or_default().push(at);
            }
        }
        tags
    }
}

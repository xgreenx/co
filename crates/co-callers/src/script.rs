//! JavaScript and TypeScript as text: which lines bring a name in, and where strings and comments stand.

use co_core::{
    pattern,
    regex::Regex,
};
use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    ops::Range,
    sync::LazyLock,
};

/// What brings names of another file in, or hands them on. Between braces stands no `{`: else each `export {` that nothing
/// closes is read to the end of the text.
static IMPORT: LazyLock<Regex> = pattern!(
    r#"(?m)^(?:import\b(?:[^'"();]*?\bfrom)?\s*|export\s*(?:\*|(?:type )?\{[^{}]*\})[^'"]*?\bfrom\s*)['"][^'"\n]*['"]|/\*\* @import [^\n]*"#
);

/// Whether `file` holds JavaScript or TypeScript.
pub(crate) fn is_script(file: &str) -> bool {
    let ending = file.rsplit_once('.').map_or("", |(_, ending)| ending);
    matches!(
        ending,
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts"
    )
}

/// Whether the script `file` holds code: one of declarations alone says what stands elsewhere.
pub(crate) fn holds_code(file: &str) -> bool {
    let declares = [".d.ts", ".d.mts", ".d.cts"];
    is_script(file) && !declares.iter().any(|ending| file.ends_with(ending))
}

/// The lines of `text`, from 1, that bring names in: nothing runs there.
pub(crate) fn imports(text: &str) -> BTreeSet<u32> {
    let mut lines = BTreeSet::new();
    let (mut line, mut counted) = (1_usize, 0);
    let mut line_at = |at: usize| {
        let since = text.get(counted..at).unwrap_or_default();
        line += since.matches('\n').count();
        counted = at;
        line
    };
    for found in IMPORT.find_iter(text) {
        let (first, last) = (line_at(found.start()), line_at(found.end()));
        lines.extend((first..=last).filter_map(|line| u32::try_from(line).ok()));
    }
    lines
}

/// What stands in a text beside its code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aside {
    /// A string or a template.
    Words,
    /// A comment, or a pattern.
    Other,
}

/// All that stands beside the code of a text, the first one first.
pub(crate) struct Asides(Vec<(Range<usize>, Aside)>);

impl Asides {
    pub(crate) fn iter(&self) -> impl Iterator<Item = &(Range<usize>, Aside)> {
        self.0.iter()
    }

    /// Those that `range` holds whole.
    pub(crate) fn within(&self, range: &Range<usize>) -> &[(Range<usize>, Aside)] {
        let from = self
            .0
            .partition_point(|(aside, _)| aside.start < range.start);
        let to = self.0.partition_point(|(aside, _)| aside.end <= range.end);
        self.0.get(from..to).unwrap_or_default()
    }

    /// What `at` stands in; none in code.
    pub(crate) fn at(&self, at: usize) -> Option<Aside> {
        let next = self.0.partition_point(|(aside, _)| aside.end <= at);
        let (aside, kind) = self.0.get(next)?;
        aside.contains(&at).then_some(*kind)
    }
}

/// What is open where a template or braces are read: braces by where they began.
#[derive(Clone, Copy)]
enum Open {
    Template,
    Braces(usize),
}

/// An element of a page, as JSX opens it.
pub(crate) struct Element {
    /// Each attribute by its name, with its value: a string or what stands in braces.
    pub(crate) attributes: Vec<(Range<usize>, Option<Range<usize>>)>,
    /// Where its tag is over.
    pub(crate) ends: usize,
}

/// The most bytes of a script that are read for its code: a larger one is no code that somebody wrote.
const MOST: usize = 4 << 20;

/// The bytes of a script.
pub(crate) struct Bytes<'t>(pub(crate) &'t [u8]);

impl Bytes<'_> {
    /// Each string, template, pattern and comment, the first one first.
    pub(crate) fn asides(&self) -> Asides {
        if self.0.len() > MOST {
            return Asides(vec![(0..self.0.len(), Aside::Other)]);
        }
        let mut asides = Vec::new();
        let mut at = 0;
        while at < self.0.len() {
            let (end, aside) = self.passed(at);
            if let Some(aside) = aside {
                asides.push((at..end, aside));
            }
            at = end;
        }
        Asides(asides)
    }

    fn from(&self, at: usize) -> &[u8] {
        self.0.get(at..).unwrap_or_default()
    }

    /// Where the string, the template, the pattern or the comment ends that stands at `at`; the next byte for code.
    fn passed(&self, at: usize) -> (usize, Option<Aside>) {
        match self.from(at) {
            [b'/', b'/', ..] => (self.after(at + 2, b"\n"), Some(Aside::Other)),
            [b'/', b'*', ..] => (self.after(at + 2, b"*/"), Some(Aside::Other)),
            [quote @ (b'"' | b'\''), ..] => (self.quoted(at, *quote), Some(Aside::Words)),
            [b'`', ..] => {
                let ends = self.closed(at + 1, Open::Template, &mut HashMap::new());
                (ends, Some(Aside::Words))
            }
            [b'/', ..] if self.begins_pattern(at) => {
                (self.quoted(at, b'/'), Some(Aside::Other))
            }
            _ => (at + 1, None),
        }
    }

    /// Where the next `end` from `at` on is over.
    fn after(&self, at: usize, end: &[u8]) -> usize {
        let found = self
            .from(at)
            .windows(end.len())
            .position(|part| part == end);
        found.map_or(self.0.len(), |found| at + found + end.len())
    }

    /// Where the string or the pattern at `at` ends: at `quote`, or with its line. A `/` in the square brackets of a pattern
    /// ends none.
    fn quoted(&self, at: usize, quote: u8) -> usize {
        let mut at = at + 1;
        let mut within = false;
        while let Some(byte) = self.0.get(at) {
            match byte {
                b'\\' => at += 1,
                b'\n' => return at,
                b'[' if quote == b'/' => within = true,
                b']' => within = false,
                byte if *byte == quote && !within => return at + 1,
                _ => {}
            }
            at += 1;
        }
        self.0.len()
    }

    /// Where `first` is closed, which opened right before `at`; `braces` gets where each pair met on the way is. A list holds
    /// what is open, since templates and braces stand in each other.
    fn closed(
        &self,
        mut at: usize,
        first: Open,
        braces: &mut HashMap<usize, usize>,
    ) -> usize {
        let mut open = vec![first];
        while let (Some(within), Some(byte)) = (open.last(), self.0.get(at)) {
            match (*within, byte) {
                (Open::Template, b'\\') => at += 2,
                (Open::Template, b'$') if self.0.get(at + 1) == Some(&b'{') => {
                    open.push(Open::Braces(at + 1));
                    at += 2;
                }
                (Open::Template, b'`') => {
                    open.pop();
                    at += 1;
                }
                (Open::Template, _) => at += 1,
                (Open::Braces(began), b'}') => {
                    open.pop();
                    at += 1;
                    braces.insert(began, at);
                }
                (Open::Braces(_), b'`') => {
                    open.push(Open::Template);
                    at += 1;
                }
                (Open::Braces(_), b'{') => {
                    open.push(Open::Braces(at));
                    at += 1;
                }
                (Open::Braces(_), _) => at = self.passed(at).0,
            }
        }
        if open.is_empty() {
            return at;
        }
        let never = open.into_iter().filter_map(|one| match one {
            Open::Braces(began) => Some((began, self.0.len())),
            Open::Template => None,
        });
        braces.extend(never);
        self.0.len()
    }

    /// Where the braces that open at `at` are closed, which `braces` keeps.
    fn braced(&self, at: usize, braces: &mut HashMap<usize, usize>) -> usize {
        match braces.get(&at) {
            Some(end) => *end,
            None => self.closed(at + 1, Open::Braces(at), braces),
        }
    }

    /// How long the name is that stands at `at`, with the signs that a tag or an attribute may hold.
    fn name(&self, at: usize) -> usize {
        let is_part =
            |byte: &&u8| byte.is_ascii_alphanumeric() || b"-_:.$".contains(byte);
        self.from(at).iter().take_while(is_part).count()
    }

    fn after_blanks(&self, at: usize) -> usize {
        at + self
            .from(at)
            .iter()
            .take_while(|byte| byte.is_ascii_whitespace())
            .count()
    }

    /// The element of the browser's own that opens at `at` in JSX; none for a component, a type or a comparison. `braces` keeps
    /// where braces are closed from one element to the next, since elements stand in each other's.
    pub(crate) fn element(
        &self,
        at: usize,
        braces: &mut HashMap<usize, usize>,
    ) -> Option<Element> {
        let [b'<', b'a'..=b'z', ..] = self.from(at) else {
            return None;
        };
        let mut at = at + 1 + self.name(at + 1);
        let mut attributes = Vec::new();
        loop {
            at = self.after_blanks(at);
            match self.from(at) {
                [b'>', ..] => {
                    return Some(Element {
                        attributes,
                        ends: at + 1,
                    })
                }
                [b'/', b'>', ..] => {
                    return Some(Element {
                        attributes,
                        ends: at + 2,
                    })
                }
                [b'/', b'/' | b'*', ..] => at = self.passed(at).0,
                [b'{', ..] => at = self.braced(at, braces),
                _ => {
                    let name = at..at + self.name(at);
                    at = self.after_blanks(name.end);
                    let mut value = None;
                    if self.from(at).starts_with(b"=") {
                        at = self.after_blanks(at + 1);
                        let begins = at;
                        at = match self.from(at) {
                            [b'{', ..] => self.braced(at, braces),
                            // A string of JSX holds the ends of lines and no sign that `\\` hides.
                            [quote @ (b'"' | b'\''), ..] => self.after(at + 1, &[*quote]),
                            _ => return None,
                        };
                        value = Some(begins..at);
                    }
                    (!name.is_empty()).then_some(())?;
                    attributes.push((name, value));
                }
            }
        }
    }

    /// Whether the `/` at `at` begins a pattern: it divides after a value.
    fn begins_pattern(&self, at: usize) -> bool {
        let before = self.0.get(..at).unwrap_or_default().trim_ascii_end();
        before
            .last()
            .is_none_or(|byte| b"(,=:[!&|?{};+>".contains(byte))
            || before.ends_with(b"return")
    }
}

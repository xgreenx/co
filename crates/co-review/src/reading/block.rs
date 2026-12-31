//! The block around a line in a file of which no index tells what it holds, by its indents, its blank lines, the heads of its
//! tables and what runs over several lines whatever these say.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    ops::Range,
    path::Path,
};

use super::{
    Outside,
    outside::Sizes,
    runs::{
        Kind,
        Run,
        Runs,
        Syntax,
    },
};

/// What tells where a block begins and where it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// All that stands deeper than its first line, with the sign that closes it.
    Indent,
    /// All from the head of a table to the next one.
    Header,
    /// Lines with no blank one between them.
    Paragraph,
    /// The same, where an item of a list, a row of a table and a title begin one of their own.
    Prose,
}

/// How a line begins that says something of the one below it alone, such as a comment or an attribute.
type Signs = &'static [&'static str];

const NONE: Signs = &[];
const HASH: Signs = &["#"];
const PYTHON: Signs = &["#", "@"];
const RUST: Signs = &["//", "/*", "* ", "*/", "#[", "#!["];
const SCRIPT: Signs = &["//", "/*", "* ", "*/", "@"];
const SETTINGS: Signs = &["#", "//", "/*", "* ", "*/"];
const SLASHES: Signs = &["//", "/*", "* ", "*/"];
const SQL: Signs = &["--", "/*", "*/"];
const STYLE: Signs = &["/*", "*/"];

/// The shape of the blocks in a file and the signs of its notes, by the end of its name.
const SHAPES: [(&str, Shape, Signs); 26] = [
    ("cjs", Shape::Indent, SCRIPT),
    ("css", Shape::Indent, STYLE),
    ("cts", Shape::Indent, SCRIPT),
    ("go", Shape::Indent, SLASHES),
    ("hcl", Shape::Indent, SETTINGS),
    ("js", Shape::Indent, SCRIPT),
    ("json", Shape::Indent, NONE),
    ("jsx", Shape::Indent, SCRIPT),
    ("md", Shape::Prose, NONE),
    ("mjs", Shape::Indent, SCRIPT),
    ("move", Shape::Indent, RUST),
    ("mts", Shape::Indent, SCRIPT),
    ("nr", Shape::Indent, RUST),
    ("proto", Shape::Indent, SLASHES),
    ("py", Shape::Indent, PYTHON),
    ("rs", Shape::Indent, RUST),
    ("sh", Shape::Indent, HASH),
    ("sol", Shape::Indent, SLASHES),
    ("sql", Shape::Paragraph, SQL),
    ("tf", Shape::Indent, SETTINGS),
    ("tfvars", Shape::Indent, SETTINGS),
    ("toml", Shape::Header, HASH),
    ("ts", Shape::Indent, SCRIPT),
    ("tsx", Shape::Indent, SCRIPT),
    ("yaml", Shape::Indent, HASH),
    ("yml", Shape::Indent, HASH),
];

/// The most bytes that stand around a line of a file whose blocks have no shape.
const NEAR: usize = 1_500;

/// What stands around a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The lines.
    pub lines: Range<u32>,
    /// The outermost block that holds them, where it is longer than they are.
    pub of: Option<Range<u32>>,
    /// The first line in it that opens something which nothing closes: it may end too early then.
    pub unclosed: Option<u32>,
}

/// What a line opens, by lines counted from 0.
#[derive(Clone)]
struct Opened {
    lines: Range<usize>,
    /// These with the notes that stand on them.
    whole: Range<usize>,
    /// Whether the bracket at the end of its first line is closed, where one stands there.
    is_closed: bool,
}

/// The lines of a file, for the blocks in it. Here they are counted from 0.
pub struct Blocks<'t> {
    shape: Option<Shape>,
    notes: Signs,
    lines: Vec<&'t str>,
    sizes: Sizes,
    syntax: Option<&'static Syntax>,
    /// Of each line what it goes on with; none in a language that has nothing of the kind.
    runs: Runs,
    /// How deep each line stands: one within a text deeper than the line that begins it, for blocks by indents alone.
    indents: Vec<usize>,
    /// Of each line the nearest one above it that stands less deep, or of one that closes a block no deeper; for blocks by
    /// indents alone.
    above: Vec<Option<usize>>,
    /// Of each line the nearest one above it that is neither blank nor a note, for the same.
    full: Vec<Option<usize>>,
    /// Of each line the first one from it on that is no note, for the same.
    below: Vec<Option<usize>>,
    /// The blocks that were looked at, by the lines that open them.
    opened: RefCell<BTreeMap<usize, Opened>>,
}

impl<'t> Blocks<'t> {
    /// Those of the file at `path`, which holds `text`.
    pub fn of(path: &str, text: &'t str) -> Blocks<'t> {
        let end = Path::new(path).extension().and_then(|end| end.to_str());
        let shape = SHAPES.iter().find(|(of, ..)| Some(*of) == end);
        let syntax = end.and_then(Syntax::of);
        let mut blocks = Blocks {
            shape: shape.map(|(_, shape, _)| *shape),
            notes: shape.map_or(NONE, |(.., notes)| notes),
            lines: text.lines().collect(),
            sizes: Sizes::of(text),
            syntax,
            runs: syntax.map(|syntax| syntax.runs(text)).unwrap_or_default(),
            indents: Vec::new(),
            above: Vec::new(),
            full: Vec::new(),
            below: Vec::new(),
            opened: RefCell::default(),
        };
        if blocks.shape == Some(Shape::Indent) {
            let mut below = None;
            blocks.below = vec![None; blocks.lines.len()];
            for at in (0..blocks.lines.len()).rev() {
                if !blocks.is_note(at) {
                    below = Some(at);
                }
                blocks.below[at] = below;
            }
            for at in 0..blocks.lines.len() {
                let indent = match blocks.run(at) {
                    Some(Run {
                        from,
                        kind: kind @ (Kind::Text | Kind::Note),
                    }) => blocks.indent(from) + usize::from(kind == Kind::Text),
                    _ => {
                        let line = blocks.line(at);
                        line.len() - line.trim_start().len()
                    }
                };
                blocks.indents.push(indent);
            }
            let mut full = None;
            for at in 0..blocks.lines.len() {
                blocks.full.push(full);
                if !blocks.is_blank(at) && !blocks.is_note(at) {
                    full = Some(at);
                }
                let above = blocks.less_deep(at, blocks.depth(at));
                blocks.above.push(above);
            }
        }
        blocks
    }

    /// The nearest line above `at` that stands less deep than `depth`, by what is known of the lines there.
    fn less_deep(&self, at: usize, depth: usize) -> Option<usize> {
        let mut above = self.full.get(at).copied().flatten();
        while let Some(line) = above {
            if self.indent(line) < depth {
                return Some(line);
            }
            // All that stand between the two are as deep as this one at least.
            above = self.above.get(line).copied().flatten();
        }
        None
    }

    /// How deep a line may not stand to hold this one: of one that closes a block, the line that opened it does.
    fn depth(&self, at: usize) -> usize {
        self.indent(at) + usize::from(self.closes(at) || self.is_blank(at))
    }

    /// The block around the line with the number `line`, the outermost one that is no longer than [`Outside::MOST`]; of one that
    /// is longer the lines near it. None where no such line is, or where it stands in none.
    pub fn around(&self, line: u32) -> Option<Block> {
        let at = usize::try_from(line).ok()?.checked_sub(1)?;
        if at >= self.lines.len() {
            return None;
        }
        let all = match self.shape {
            Some(Shape::Indent) => self.enclosing(at),
            Some(Shape::Header) => vec![self.table(at)],
            Some(Shape::Paragraph) => vec![self.paragraph(at, false)],
            Some(Shape::Prose) => vec![self.paragraph(at, true)],
            None => {
                let near = self.sizes.near(line, 1..self.end(), NEAR);
                let all = 1..self.end();
                return Some(Block {
                    of: (near != all).then_some(all),
                    lines: near,
                    unclosed: None,
                });
            }
        };
        let mut all: Vec<Range<u32>> = all.into_iter().map(numbered).collect();
        if all.is_empty() && self.runs.unclosed.contains(&at) {
            all.push(numbered(at..at + 1));
        }
        let fits = |block: &&Range<u32>| self.sizes.size(block) <= Outside::MOST;
        let lines = match all.iter().rev().find(fits) {
            Some(block) => block.clone(),
            None => self.sizes.near(line, all.first()?.clone(), Outside::MOST),
        };
        let whole = all.last()?;
        Some(Block {
            of: (*whole != lines).then(|| whole.clone()),
            unclosed: self.unclosed(whole),
            lines,
        })
    }

    /// The block that the line with the number `line` opens with a brace; none where it opens none.
    pub fn opens(&self, line: u32) -> Option<Block> {
        let at = usize::try_from(line).ok()?.checked_sub(1)?;
        let is_head = self.shape == Some(Shape::Indent)
            && !self.is_note(at)
            && !self.is_within(at)
            && self.line(at).trim_end().ends_with('{');
        let lines = numbered(is_head.then(|| self.opened(at))?.lines);
        let unclosed = self.unclosed(&lines);
        // Where nothing closes its own brace it is not known how far it goes.
        (unclosed != Some(line)).then_some(Block {
            unclosed,
            of: None,
            lines,
        })
    }

    /// The first line in the block `lines` that opens something which nothing closes.
    fn unclosed(&self, lines: &Range<u32>) -> Option<u32> {
        let at = |line: u32| usize::try_from(line).ok()?.checked_sub(1);
        let mut signs = self.runs.unclosed.range(at(lines.start)?..at(lines.end)?);
        let sign = signs.next().map(|at| numbered(*at..*at).start);
        sign.or_else(|| {
            let head = self.head_at(lines)?;
            let opened = self.opened.borrow();
            let is_open = opened.get(&head).is_some_and(|opened| !opened.is_closed);
            is_open.then(|| numbered(head..head).start)
        })
    }

    /// The first of `lines` that is no note on the block below it; none in a file whose blocks have no shape.
    pub fn head(&self, lines: &Range<u32>) -> Option<&'t str> {
        self.shape?;
        self.head_at(lines).map(|at| self.line(at))
    }

    fn head_at(&self, lines: &Range<u32>) -> Option<usize> {
        let all = lines
            .clone()
            .filter_map(|line| usize::try_from(line).ok()?.checked_sub(1));
        all.clone()
            .find(|at| !self.is_note(*at))
            .or_else(|| all.min())
    }

    /// The number behind that of the last line.
    fn end(&self) -> u32 {
        numbered(0..self.lines.len()).end
    }

    fn line(&self, at: usize) -> &'t str {
        self.lines.get(at).copied().unwrap_or_default()
    }

    /// How deep the line stands.
    fn indent(&self, at: usize) -> usize {
        self.indents.get(at).copied().unwrap_or_default()
    }

    /// What the line goes on with.
    fn run(&self, at: usize) -> Option<Run> {
        self.runs.lines.get(at).copied().flatten()
    }

    /// Whether it goes on with something that says by itself where it ends, and not by how deep its lines stand.
    fn is_within(&self, at: usize) -> bool {
        self.run(at).is_some_and(|run| run.kind != Kind::Body)
    }

    /// Whether it is blank, and stands within nothing.
    fn is_blank(&self, at: usize) -> bool {
        !self.is_within(at) && self.line(at).trim().is_empty()
    }

    /// Whether it says something of the line below it alone, as a comment or an attribute.
    fn is_note(&self, at: usize) -> bool {
        if let Some(run) = self.run(at) {
            return run.kind == Kind::Note;
        }
        let line = self.line(at).trim_start();
        self.notes.iter().any(|sign| line.starts_with(sign))
    }

    /// Whether it closes what a line above it opened, or goes on with that at the same depth.
    fn closes(&self, at: usize) -> bool {
        if self.is_within(at) {
            return false;
        }
        let line = self.line(at);
        self.runs.of_case.contains(&at)
            || line.trim_start().starts_with(['}', ']', ')'])
            || self.syntax.is_some_and(|syntax| {
                let above = || self.less_deep(at, self.indent(at) + 1);
                syntax.joins(line)
                    || line.trim_start().starts_with('{')
                        && above()
                            .is_some_and(|above| syntax.is_body(line, self.line(above)))
            })
    }

    /// The blocks that hold the line, the innermost first; none where it stands at the top and opens nothing.
    fn enclosing(&self, at: usize) -> Vec<Range<usize>> {
        // A note belongs to what it stands above.
        let below = self.below.get(at).copied().flatten();
        let from = below.filter(|below| !self.is_blank(*below)).unwrap_or(at);
        let mut found = Vec::new();
        if !self.closes(from) && !self.is_note(from) && !self.is_blank(from) {
            let own = self.opened(from);
            found.extend((own.lines.len() > 1).then_some(own.whole));
        }
        let mut above = self.less_deep(from, self.depth(from));
        while let Some(head) = above {
            // One such as `) -> Kept {` opens nothing by itself: its block began further up at the same depth.
            if !self.closes(head) {
                let block = self.opened(head);
                found.extend(block.lines.contains(&at).then_some(block.whole));
            }
            above = self.above.get(head).copied().flatten();
        }
        found
    }

    /// What the line `head` opens: all below it that stands deeper, and the signs that close it.
    fn opened(&self, head: usize) -> Opened {
        let mut opened = self.opened.borrow_mut();
        let known = opened.entry(head).or_insert_with(|| {
            let lines = head..self.end_of(head);
            Opened {
                whole: self.with_notes(lines.clone()),
                is_closed: self.is_closed(&lines),
                lines,
            }
        });
        known.clone()
    }

    /// Whether the bracket at the end of the first of `lines` is closed in them, where one stands there.
    fn is_closed(&self, lines: &Range<usize>) -> bool {
        let (open, close) = match self.line(lines.start).trim_end().chars().next_back() {
            Some('{') => ('{', '}'),
            Some('[') => ('[', ']'),
            Some('(') => ('(', ')'),
            _ => return true,
        };
        let depth = self.indent(lines.start);
        let mut left: usize = 1;
        // The last line of a text may close it too.
        (lines.start + 1..lines.end).any(|at| {
            let line = self.line(at);
            for sign in line.chars() {
                if sign == open {
                    left += 1;
                } else if sign == close {
                    left = left.saturating_sub(1);
                }
                if left == 0 {
                    return true;
                }
            }
            self.indent(at) <= depth && line.trim_start().starts_with(close)
        })
    }

    /// The line behind the last one of what the line `head` opens.
    fn end_of(&self, head: usize) -> usize {
        let depth = self.indent(head);
        // In YAML a list may stand as deep as its name.
        let is_item = |at: usize| self.line(at).trim_start().starts_with("- ");
        let is_named = self.line(head).trim_end().ends_with(':') && !is_item(head);
        let mut end = head + 1;
        for at in head + 1..self.lines.len() {
            if self.is_blank(at) {
                continue;
            }
            let is_deeper = self.indent(at) > depth;
            let is_level = self.indent(at) == depth;
            if is_deeper || is_level && (self.closes(at) || is_named && is_item(at)) {
                end = at + 1;
            } else if !self.is_note(at) {
                break;
            }
        }
        end
    }

    /// `block` with the notes that stand on it.
    fn with_notes(&self, block: Range<usize>) -> Range<usize> {
        let depth = self.indent(block.start);
        let above = (0..block.start).rev();
        let notes = above.take_while(|at| self.is_note(*at) && self.indent(*at) == depth);
        notes.last().unwrap_or(block.start)..block.end
    }

    /// The table that holds the line, from its head to the next one's notes.
    fn table(&self, at: usize) -> Range<usize> {
        let is_head =
            |at: &usize| self.run(*at).is_none() && self.line(*at).starts_with('[');
        let below = (at..self.lines.len()).find(|at| !self.is_note(*at));
        let from = below.filter(is_head).unwrap_or(at);
        let head = (0..=from).rev().find(is_head);
        let start = head.map_or(0, |head| self.with_notes(head..head + 1).start);
        let next = (from + 1..self.lines.len()).find(is_head);
        let end = next.map_or(self.lines.len(), |next| {
            self.with_notes(next..next + 1).start
        });
        let full = (start..end).rev().find(|at| !self.is_blank(*at));
        start..full.map_or(end, |last| last + 1)
    }

    /// The lines around the line up to a blank one; in prose also up to where an item, a row or a title begins.
    fn paragraph(&self, at: usize, is_prose: bool) -> Range<usize> {
        let begins =
            |at: usize| is_prose && self.run(at).is_none() && self.begins_one(at);
        let mut start = at;
        while start > 0 && !begins(start) && !self.is_blank(start - 1) {
            start -= 1;
        }
        let below = at + 1..self.lines.len();
        let end = below
            .into_iter()
            .find(|at| self.is_blank(*at) || begins(*at));
        start..end.unwrap_or(self.lines.len())
    }

    /// Whether an item of a list, a row of a table or a title begins there.
    fn begins_one(&self, at: usize) -> bool {
        let line = self.line(at).trim_start();
        let digits = line.trim_start_matches(|sign: char| sign.is_ascii_digit());
        let is_numbered = digits.len() < line.len() && digits.starts_with(". ");
        is_numbered
            || ["- ", "* ", "+ ", "|", "#"]
                .iter()
                .any(|sign| line.starts_with(sign))
    }
}

/// `lines` counted from 1.
fn numbered(lines: Range<usize>) -> Range<u32> {
    let number = |line: usize| u32::try_from(line + 1).unwrap_or(u32::MAX);
    number(lines.start)..number(lines.end)
}

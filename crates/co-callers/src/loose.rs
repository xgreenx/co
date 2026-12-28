//! The text of a file by the pieces of code in it, and what stands outside of all of them.

use crate::links::Piece;
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    iter,
};

/// A file's text.
#[derive(Debug, Default)]
pub(crate) struct Page<'t> {
    /// The lines of each piece by its number, as they stand: those of a piece inside it are that one's. A comment counts, as
    /// a line of a text may look like one, and a macro reads those before an item; not the one before a function.
    pub(crate) own: BTreeMap<u32, Vec<&'t str>>,
    /// What belongs to none.
    pub(crate) loose: BTreeSet<Loose>,
}

/// A part of a file that no piece of code holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Loose {
    /// A name that a `use` brings in.
    Import(Import),
    /// The head of an `impl` that holds no piece.
    Head(String),
    /// Anything else.
    Other(String),
}

/// A name that a file uses for something that stands elsewhere.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Import {
    /// The name; `_` where it is given none, `*` for all that stands there.
    pub(crate) name: String,
    /// The path, behind the attributes of its `use`.
    pub(crate) path: String,
    /// Whether other files may take it from this one.
    pub(crate) public: bool,
}

/// The lines that close a block or the call of a macro.
const CLOSES: [&str; 6] = ["}", "};", ")", ");", "]", "];"];

/// The first line of the innermost pieces that a line belongs to and their last one, with their numbers.
type Innermost = (Option<(u32, Reverse<u32>)>, Vec<u32>);

/// The lines of a file, those outside of all pieces taken as statements.
struct Lines<'t> {
    lines: Vec<&'t str>,
    /// The pieces that each line belongs to, the innermost ones.
    owners: Vec<Vec<u32>>,
    /// The functions among them.
    functions: BTreeSet<u32>,
}

impl<'t> Page<'t> {
    /// `text`, the file that holds `pieces`.
    pub(crate) fn of(text: &'t str, pieces: &[(u32, &Piece)]) -> Page<'t> {
        let lines: Vec<&str> = text.lines().collect();
        let mut innermost: Vec<Innermost> = vec![(None, Vec::new()); lines.len()];
        for (number, piece) in pieces {
            let place = Some((piece.first, Reverse(piece.last)));
            let first = piece.first.saturating_sub(1) as usize;
            let own = innermost.iter_mut().take(piece.last as usize).skip(first);
            for (known, owners) in own {
                if place > *known {
                    *known = place;
                    owners.clear();
                }
                if place == *known {
                    owners.push(*number);
                }
            }
        }
        let owners = innermost.into_iter().map(|(_, owners)| owners).collect();
        let functions = pieces.iter().filter(|(_, piece)| piece.is_function());
        let functions = functions.map(|(number, _)| *number).collect();
        Lines {
            lines,
            owners,
            functions,
        }
        .read()
    }
}

impl<'t> Lines<'t> {
    fn owners(&self, at: usize) -> &[u32] {
        self.owners.get(at).map_or(&[], Vec::as_slice)
    }

    fn line(&self, at: usize) -> &'t str {
        self.lines.get(at).copied().unwrap_or_default().trim()
    }

    /// The line behind the statement that begins at `at` and ends with one of `ends`, or before the next piece.
    fn end(&self, at: usize, ends: &[char]) -> usize {
        let mut end = at;
        while end < self.lines.len() && self.owners(end).is_empty() {
            end += 1;
            if self.line(end - 1).contains(ends) {
                break;
            }
        }
        end.max(at + 1)
    }

    /// The line behind the block whose head begins at `at`: rustfmt closes it as deep as it opens it.
    fn block_end(&self, at: usize) -> usize {
        let depth = |line: &str| line.len() - line.trim_start().len();
        let opened = self.lines.get(at).copied().map_or(0, depth);
        let below = self.lines.iter().enumerate().skip(at + 1);
        let mut closes = below
            .filter(|(_, line)| CLOSES.contains(&line.trim()) && depth(line) == opened);
        closes.next().map_or(self.lines.len(), |(line, _)| line + 1)
    }

    fn statement(&self, from: usize, to: usize) -> Vec<&'t str> {
        let lines = (from..to).map(|at| self.line(at));
        lines
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
            .collect()
    }

    /// Gives the line `at` of `page` to each piece that owns it, behind the `attributes` that wait before it. A comment
    /// before the first line of a function is none of its own.
    fn give(&self, at: usize, page: &mut Page<'t>, attributes: &[&'t str]) {
        let is_comment = self.line(at).starts_with("//");
        for owner in self.owners(at) {
            let begun = page.own.contains_key(owner);
            if !begun && self.functions.contains(owner) && is_comment {
                continue;
            }
            let own = page.own.entry(*owner).or_default();
            own.extend(attributes);
            own.extend(self.lines.get(at));
        }
    }

    fn read(&self) -> Page<'t> {
        let mut page = Page::default();
        // The attributes that wait for what they stand before.
        let mut attributes: Vec<&str> = Vec::new();
        let mut at = 0;
        // Behind the last call of a macro, whose lines are taken together.
        let mut called = 0;
        while at < self.lines.len() {
            let line = self.line(at);
            if !self.owners(at).is_empty() {
                self.give(at, &mut page, &attributes);
                attributes.clear();
                at += 1;
                continue;
            }
            // A macro may read what is written before its call's parts, and so may one before an item that it makes.
            if line.starts_with("///") {
                attributes.push(line);
                at += 1;
                continue;
            }
            if line.is_empty() || line.starts_with("//") {
                at += 1;
                continue;
            }
            if line.starts_with("#[") {
                let end = self.end(at, &[']']);
                attributes.extend(self.statement(at, end));
                at = end;
                continue;
            }
            let word = line
                .strip_prefix("pub(")
                .and_then(|word| word.split_once(") "));
            let word = word.map_or(line, |(_, word)| word);
            let bare = word.trim_start_matches("pub ");
            if ["use ", "mod ", "impl ", "impl<", "unsafe impl "]
                .iter()
                .any(|head| bare.starts_with(head))
            {
                attributes.retain(|line| !line.starts_with("///"));
            }
            let with = |statement: Vec<&str>, attributes: &mut Vec<&str>| {
                let all: Vec<&str> = attributes.drain(..).chain(statement).collect();
                all.join(" ")
            };
            if line.chars().all(|letter| "{}()[];,".contains(letter)) {
                at += 1;
            } else if bare.starts_with("use ") {
                let end = self.end(at, &[';']);
                let statement = self.statement(at, end).join(" ");
                // What stands before the word is its visibility.
                let from = statement.find("use ").unwrap_or(0);
                let imports = Import::read(
                    statement.get(from..).unwrap_or_default(),
                    &with(Vec::new(), &mut attributes),
                    line.starts_with("pub"),
                );
                page.loose.extend(match imports {
                    Some(imports) => imports.into_iter().map(Loose::Import).collect(),
                    None => vec![Loose::Other(statement)],
                });
                at = end;
            } else if ["impl ", "impl<", "unsafe impl "]
                .iter()
                .any(|head| line.starts_with(head))
            {
                let end = self.end(at, &['{', ';']);
                let head = self.statement(at, end);
                let closes = match head.last().is_some_and(|line| line.ends_with('{')) {
                    true => self.block_end(at),
                    false => end,
                };
                let within: BTreeSet<u32> = (end..closes)
                    .flat_map(|at| self.owners(at).iter().copied())
                    .collect();
                let head: Vec<&str> = attributes.drain(..).chain(head).collect();
                if within.is_empty() {
                    page.loose.insert(Loose::Head(head.join(" ")));
                }
                for own in within {
                    page.own.entry(own).or_default().extend(&head);
                }
                at = end;
            } else if attributes.is_empty() && bare.starts_with("mod ") {
                at += 1;
            } else if line.is_call() {
                let end = self.block_end(at);
                let own = (at..end).filter(|at| self.owners(*at).is_empty());
                let own: Vec<&str> =
                    own.filter_map(|at| self.lines.get(at).copied()).collect();
                let own = with(vec![&own.join("\n")], &mut attributes);
                page.loose.insert(Loose::Other(own));
                // The pieces that it makes have lines of their own.
                at += 1;
                called = end;
            } else {
                if at >= called {
                    page.loose
                        .insert(Loose::Other(with(vec![line], &mut attributes)));
                }
                at += 1;
            }
        }
        if !attributes.is_empty() {
            page.loose.insert(Loose::Other(attributes.join(" ")));
        }
        page
    }
}

/// The first line of a statement.
trait Calls {
    /// Whether it calls a macro over several lines.
    fn is_call(&self) -> bool;
}

impl Calls for str {
    fn is_call(&self) -> bool {
        let opens = self.ends_with(['{', '(', '[']);
        opens
            && self.split_once('!').is_some_and(|(name, _)| {
                let mut letters = name.chars();
                letters.all(|letter| letter.is_alphanumeric() || "_:".contains(letter))
            })
    }
}

impl Import {
    /// The names that `statement` brings in, from its `use` on; none where it does not read. `attributes` stand before it.
    fn read(statement: &str, attributes: &str, public: bool) -> Option<Vec<Import>> {
        let tree = statement.strip_prefix("use ")?.trim().strip_suffix(';')?;
        let mut names = Vec::new();
        let mut open = vec![(attributes.to_owned(), tree)];
        while let Some((before, tree)) = open.pop() {
            let tree = tree.trim();
            if let Some((path, inside)) = tree.split_once('{') {
                let before = format!("{before}{}", path.trim());
                let inside = inside.trim().strip_suffix('}')?;
                open.extend(inside.parts().map(|part| (before.clone(), part)));
                continue;
            }
            if tree.is_empty() {
                continue;
            }
            let (path, name) = tree.split_once(" as ").unwrap_or((tree, ""));
            let whole = format!("{before}{}", path.trim());
            // `fmt::{self}` brings in `fmt`.
            let whole = whole.strip_suffix("::self").unwrap_or(&whole).to_owned();
            let own = whole.rsplit("::").next().unwrap_or(&whole).to_owned();
            names.push(Import {
                name: match name.trim() {
                    "" => own,
                    name => name.to_owned(),
                },
                path: whole,
                public,
            });
        }
        Some(names)
    }
}

/// The inside of brackets.
trait Inside {
    /// Its parts, between the commas that stand in no further bracket.
    fn parts(&self) -> impl Iterator<Item = &str>;
}

impl Inside for str {
    fn parts(&self) -> impl Iterator<Item = &str> {
        let mut rest = Some(self);
        iter::from_fn(move || {
            let text = rest?;
            let mut depth = 0_u32;
            let comma = text.char_indices().find(|(_, letter)| {
                match letter {
                    '{' => depth += 1,
                    '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                *letter == ',' && depth == 0
            });
            let Some((at, _)) = comma else {
                rest = None;
                return Some(text);
            };
            rest = text.get(at + 1..);
            text.get(..at)
        })
    }
}

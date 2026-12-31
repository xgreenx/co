//! TypeScript and JavaScript as a tree of nodes. The tree is read without a level of the call stack for each level of
//! the text, so a text that nests deep ends no process; a text with a mistake in it still gives the rest.

use std::{
    collections::HashMap,
    iter,
    ops::Range,
};

use co_core::LONGEST_SOURCE;
use thiserror::Error;
use tree_sitter::{
    LanguageError,
    Node,
    Parser,
    Tree,
};
use tree_sitter_typescript::{
    LANGUAGE_TSX,
    LANGUAGE_TYPESCRIPT,
};

use crate::words::Tongue;

/// Why a text is not read.
#[derive(Debug, Error)]
pub enum Unparsed {
    /// It is longer than any that a person writes.
    #[error("{bytes} bytes, and at most {LONGEST_SOURCE} are read")]
    Long {
        /// Its length.
        bytes: usize,
    },
    /// The grammar is of another version than the parser.
    #[error(transparent)]
    Grammar(#[from] LanguageError),
    /// The parser gave no tree.
    #[error("the parser gave no tree")]
    NoTree,
}

/// One file of TypeScript or JavaScript.
#[derive(Debug)]
pub struct Script<'t> {
    text: &'t str,
    tree: Tree,
}

impl<'t> Script<'t> {
    /// How the names of the files end that may be one.
    pub(crate) const READS: &'static [&'static str] =
        Tongue::ENDINGS.split_at(Tongue::COMPILED).1;

    /// Whether the file at `path` is one, by its name. One that holds declarations alone says what stands elsewhere.
    pub fn is_at(path: &str) -> bool {
        let declares = [".d.ts", ".d.mts", ".d.cts"];
        Script::READS.iter().any(|ending| path.ends_with(ending))
            && !declares.iter().any(|ending| path.ends_with(ending))
    }

    /// The file at `path` that holds `text`.
    pub fn of(path: &str, text: &'t str) -> Result<Script<'t>, Unparsed> {
        if text.len() > LONGEST_SOURCE {
            return Err(Unparsed::Long { bytes: text.len() });
        }
        // `<T>value` is a cast in these and an element in all others.
        let casts = [".ts", ".mts", ".cts"];
        let language = match casts.iter().any(|ending| path.ends_with(ending)) {
            true => LANGUAGE_TYPESCRIPT,
            false => LANGUAGE_TSX,
        };
        let mut parser = Parser::new();
        parser.set_language(&language.into())?;
        let tree = parser.parse(text, None).ok_or(Unparsed::NoTree)?;
        Ok(Script { text, tree })
    }

    /// Each node, whoever holds another one before it, in the text's order.
    pub fn nodes(&self) -> impl Iterator<Item = Node<'_>> {
        let mut cursor = self.tree.walk();
        iter::successors(Some(cursor.node()), move |_| {
            if !cursor.goto_first_child() {
                // Up to the first that has one beside it.
                while !cursor.goto_next_sibling() {
                    if !cursor.goto_parent() {
                        return None;
                    }
                }
            }
            Some(cursor.node())
        })
    }

    /// The statements that stand in no other.
    pub fn statements(&self) -> Vec<Node<'_>> {
        self.tree.root_node().parts()
    }

    /// What holds each of `lines`, counted from one: the statement at the top, then each node within the one before it. A comment
    /// right above a statement stands with it. None where nothing stands there.
    pub fn around(&self, lines: &[usize]) -> Vec<Vec<Holder>> {
        let tops = self.tops();
        let mut read: HashMap<usize, Read<'_>> = HashMap::new();
        let around = lines.iter().map(|line| {
            let mut holders = Vec::new();
            let mut next = tops.on(*line);
            while let Some((lines, node)) = next {
                let Some(node) = node else {
                    holders.push(Holder {
                        lines,
                        is_function: false,
                    });
                    break;
                };
                let read = read.entry(node.id()).or_insert_with(|| Read::of(node));
                holders.push(Holder {
                    lines,
                    is_function: read.is_function,
                });
                next = read.parts.on(*line);
            }
            holders
        });
        around.collect()
    }

    /// The statements at the top, and the comments: one that a statement follows on the next line gives its lines to that.
    fn tops(&self) -> Vec<(Range<usize>, Option<Node<'_>>)> {
        let mut tops: Vec<(Range<usize>, Option<Node<'_>>)> = Vec::new();
        for node in self.statements() {
            let own = node.lines();
            let last = tops.last_mut();
            match last.filter(|(above, _)| above.end == own.start) {
                Some((above, kept @ None)) => {
                    above.end = own.end;
                    if node.kind() != "comment" {
                        *kept = Some(node);
                    }
                }
                _ => {
                    // One behind a statement, on its last line, belongs to that.
                    let is_behind =
                        tops.last().is_some_and(|(above, _)| above.end > own.start);
                    let is_comment = node.kind() == "comment";
                    if !(is_comment && is_behind) {
                        tops.push((own, (!is_comment).then_some(node)));
                    }
                }
            }
        }
        tops
    }

    /// The text of `node`.
    pub fn text(&self, node: Node<'_>) -> &'t str {
        self.text.get(node.byte_range()).unwrap_or_default()
    }
}

/// A piece of a script that holds a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    /// Its lines, counted from one.
    pub lines: Range<usize>,
    /// Whether it is a function with a body of its own. One that mostly hands other functions on, as that of a `describe` does, is
    /// none.
    pub is_function: bool,
}

/// What is known of a node once a line of it was asked for.
struct Read<'t> {
    is_function: bool,
    parts: Vec<(Range<usize>, Option<Node<'t>>)>,
}

impl<'t> Read<'t> {
    fn of(node: Node<'t>) -> Read<'t> {
        let parts = node.parts().into_iter();
        Read {
            is_function: node.is_function() && !node.is_group(),
            parts: parts.map(|part| (part.lines(), Some(part))).collect(),
        }
    }
}

/// Pieces of a text one behind the other.
trait InOrder<'t> {
    /// The one that holds `line`, with its own lines where a comment stands above it; of several the first of the longest.
    fn on(&self, line: usize) -> Option<(Range<usize>, Option<Node<'t>>)>;
}

impl<'t> InOrder<'t> for Vec<(Range<usize>, Option<Node<'t>>)> {
    fn on(&self, line: usize) -> Option<(Range<usize>, Option<Node<'t>>)> {
        let from = self.partition_point(|(lines, _)| lines.end <= line);
        let to = self.partition_point(|(lines, _)| lines.start <= line);
        let there = self.get(from..to)?.iter().rev();
        let (lines, node) = there.max_by_key(|(lines, _)| lines.len())?;
        let own = node.map(|node| node.lines());
        let own = own.filter(|own| own.contains(&line));
        Some((own.unwrap_or_else(|| lines.clone()), *node))
    }
}

/// Where a node stands, and what stands in it.
pub(crate) trait Stands<'t> {
    /// Its first line, counted from one.
    fn line(&self) -> usize;

    /// Its lines, counted from one.
    fn lines(&self) -> Range<usize>;

    /// The nodes right below it that have a name in the grammar.
    fn parts(&self) -> Vec<Node<'t>>;

    /// Whether it is a function whose body holds statements.
    fn is_function(&self) -> bool;

    /// Whether most lines of the function that it is stand in functions that its own statements give to a call.
    fn is_group(&self) -> bool;
}

impl<'t> Stands<'t> for Node<'t> {
    fn line(&self) -> usize {
        self.start_position().row + 1
    }

    fn lines(&self) -> Range<usize> {
        self.line()..self.end_position().row + 2
    }

    fn parts(&self) -> Vec<Node<'t>> {
        self.named_children(&mut self.walk()).collect()
    }

    fn is_function(&self) -> bool {
        // `x => { … }` has one parameter without a list, and so has a `catch`.
        let is_made = self.kind() == "arrow_function"
            || self.child_by_field_name("parameters").is_some();
        let body = self.child_by_field_name("body");
        is_made && body.is_some_and(|body| body.kind() == "statement_block")
    }

    fn is_group(&self) -> bool {
        let Some(body) = self.child_by_field_name("body") else {
            return false;
        };
        let gives = |statement: &Node<'t>| {
            let call = statement.named_child(0);
            let call = call.filter(|call| call.kind() == "call_expression");
            let given = call.and_then(|call| call.child_by_field_name("arguments"));
            given.is_some_and(|given| given.parts().iter().any(Node::is_function))
        };
        let statements = body.parts().into_iter();
        let given = statements.filter(|one| one.kind() == "expression_statement");
        let given = given.filter(gives).map(|one| one.lines().len());
        2 * given.sum::<usize>() > body.lines().len()
    }
}

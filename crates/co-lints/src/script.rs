//! TypeScript and JavaScript as a tree of nodes. The tree is read without a level of the call stack for each level of
//! the text, so a text that nests deep ends no process; a text with a mistake in it still gives the rest.

use std::iter;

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

/// The longest text that is read: what is longer is a program's output, and no person mends it.
const LONGEST: usize = 2 * 1024 * 1024;

/// Why a text is not read.
#[derive(Debug, Error)]
pub enum Unparsed {
    /// It is longer than any that a person writes.
    #[error("{bytes} bytes, and at most {LONGEST} are read")]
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
    /// The endings of the files that are read.
    pub(crate) const ENDINGS: [&'static str; 8] =
        ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];

    /// Whether the file at `path` is one, by its name. One that holds declarations alone says what stands elsewhere.
    pub fn is_at(path: &str) -> bool {
        let declares = [".d.ts", ".d.mts", ".d.cts"];
        path.rsplit_once('.')
            .is_some_and(|(_, ending)| Script::ENDINGS.contains(&ending))
            && !declares.iter().any(|ending| path.ends_with(ending))
    }

    /// The file at `path` that holds `text`.
    pub fn of(path: &str, text: &'t str) -> Result<Script<'t>, Unparsed> {
        if text.len() > LONGEST {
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

    /// Whether a part of it did not read; nothing is known of what stands there.
    pub fn is_broken(&self) -> bool {
        self.tree.root_node().has_error()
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

    /// The text of `node`.
    pub fn text(&self, node: Node<'_>) -> &'t str {
        self.text.get(node.byte_range()).unwrap_or_default()
    }

    /// What the string `node` holds between its quotes.
    pub fn quoted(&self, node: Node<'_>) -> &'t str {
        self.text(node).trim_matches(['"', '\'', '`'])
    }
}

/// Where a node stands, and what stands in it.
pub(crate) trait Stands<'t> {
    /// Its first line, counted from one.
    fn line(&self) -> usize;

    /// The nodes right below it that have a name in the grammar.
    fn parts(&self) -> Vec<Node<'t>>;
}

impl<'t> Stands<'t> for Node<'t> {
    fn line(&self) -> usize {
        self.start_position().row + 1
    }

    fn parts(&self) -> Vec<Node<'t>> {
        self.named_children(&mut self.walk()).collect()
    }
}

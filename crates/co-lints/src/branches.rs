//! Three branches or more on one value: a table or a `switch` shows all its cases at one look.

use std::{
    cmp::Reverse,
    collections::HashMap,
};

use tree_sitter::Node;

use crate::{
    change::Edited,
    find::Find,
    script::{
        Script,
        Stands as _,
    },
};

/// How many branches make a chain.
const CHAIN: usize = 3;

/// Branches that follow each other and compare one value with a text or a number.
#[derive(Debug)]
struct Chain<'t> {
    /// The value.
    on: &'t str,
    /// How many there are.
    branches: usize,
    /// The line of the first.
    line: usize,
}

impl<'t> Script<'t> {
    /// The value that `condition` compares with a text or a number; the same one where it compares several times.
    fn compared(&self, condition: Node<'_>) -> Option<&'t str> {
        let mut left = vec![condition];
        let mut on = None;
        while let Some(node) = left.pop() {
            if node.kind() == "parenthesized_expression" {
                left.push(node.named_child(0)?);
                continue;
            }
            if node.kind() != "binary_expression" {
                return None;
            }
            let [one, how, other] = ["left", "operator", "right"]
                .map(|field| node.child_by_field_name(field));
            let (one, other) = (one?, other?);
            match how?.kind() {
                "||" => left.extend([one, other]),
                "==" | "===" if ["string", "number"].contains(&other.kind()) => {
                    let value = self.text(one);
                    if on.is_some_and(|on| on != value) {
                        return None;
                    }
                    on = Some(value);
                }
                _ => return None,
            }
        }
        on
    }

    /// The value that the branch `node` asks about, an `if` or a `? :`.
    fn asks(&self, node: Node<'_>) -> Option<&'t str> {
        self.compared(node.child_by_field_name("condition")?)
    }

    /// The branch that `node` goes on with where its own question fails.
    fn otherwise(node: Node<'_>) -> Option<Node<'_>> {
        let next = node.child_by_field_name("alternative")?;
        match next.kind() {
            "else_clause" => next.named_child(0),
            "parenthesized_expression" => next.named_child(0),
            _ => Some(next),
        }
        .filter(|next| next.kind() == node.kind())
    }

    /// The chain from `node` on, each branch where the one before it fails.
    fn nested(&self, node: Node<'_>) -> Option<Chain<'t>> {
        let on = self.asks(node)?;
        let mut branches = 1;
        let mut last = node;
        while let Some(next) = Script::otherwise(last) {
            if self.asks(next) != Some(on) {
                break;
            }
            (last, branches) = (next, branches + 1);
        }
        Some(Chain {
            on,
            branches,
            line: node.line(),
        })
    }

    /// The chains of `if`s that stand side by side in `block`, none with an `else`.
    fn beside(&self, block: Node<'_>) -> Vec<Chain<'t>> {
        let mut chains: Vec<Chain<'t>> = Vec::new();
        let mut open = false;
        for node in block.parts() {
            if node.kind() == "comment" {
                continue;
            }
            let alone = node.kind() == "if_statement"
                && node.child_by_field_name("alternative").is_none();
            let on = match alone {
                true => self.asks(node),
                false => None,
            };
            match (on, chains.last_mut()) {
                (Some(on), Some(last)) if open && last.on == on => last.branches += 1,
                (Some(on), _) => chains.push(Chain {
                    on,
                    branches: 1,
                    line: node.line(),
                }),
                (None, _) => {}
            }
            open = on.is_some();
        }
        chains
    }

    /// Each chain of three branches or more.
    fn chains(&self) -> Vec<Chain<'t>> {
        let mut chains = Vec::new();
        for node in self.nodes() {
            match node.kind() {
                "if_statement" | "ternary_expression" => {
                    // The first of a chain tells of all of it.
                    let inner = node.parent().is_some_and(|parent| {
                        let holder = match parent.kind() {
                            "else_clause" | "parenthesized_expression" => parent.parent(),
                            _ => Some(parent),
                        };
                        holder.is_some_and(|holder| {
                            Script::otherwise(holder) == Some(node)
                                && self.asks(holder) == self.asks(node)
                        })
                    });
                    if !inner {
                        chains.extend(self.nested(node));
                    }
                }
                "program" | "statement_block" | "switch_case" | "switch_default" => {
                    chains.extend(self.beside(node));
                }
                _ => {}
            }
        }
        chains.retain(|chain| chain.branches >= CHAIN);
        chains
    }

    /// The chains that this file holds and `before` did not. One that has grown is new, and one that lost a branch is not.
    fn new_chains(&self, before: Option<&Script<'_>>) -> Vec<Find> {
        let mut stood: HashMap<&str, Vec<usize>> = HashMap::new();
        for chain in before.iter().flat_map(|before| before.chains()) {
            stood.entry(chain.on).or_default().push(chain.branches);
        }
        let mut chains = self.chains();
        // The longest first: a shorter one must not take the place of one that stood as it is.
        chains.sort_by_key(|chain| Reverse(chain.branches));
        chains.retain(|chain| {
            let stood = stood.entry(chain.on).or_default();
            let same = stood
                .iter()
                .position(|branches| *branches >= chain.branches);
            same.map(|at| stood.swap_remove(at)).is_none()
        });
        chains.sort_by_key(|chain| chain.line);
        let find = |Chain { on, branches, line }| Find {
            line,
            key: format!("{on}:{branches}"),
            says: format!("{branches} branches on `{}`", Find::short(on)),
        };
        chains.into_iter().map(find).collect()
    }

    /// The chains that the change of `file` adds, or why the file does not read.
    pub(crate) fn chains_added(file: &Edited<'_>) -> Result<Vec<Find>, String> {
        let Some(after) = file.after.filter(|_| Script::is_at(file.path)) else {
            return Ok(Vec::new());
        };
        let read = |text| Script::of(file.path, text).map_err(|why| why.to_string());
        let before = file.before.map(read).transpose()?;
        Ok(read(after)?.new_chains(before.as_ref()))
    }
}

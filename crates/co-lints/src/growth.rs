//! The large functions of TypeScript and JavaScript that a change makes larger still.

use tree_sitter::Node;

use crate::{
    change::Edited,
    find::Find,
    script::{
        Script,
        Stands as _,
        Unparsed,
    },
};

/// A function is asked about that has more lines than these.
const LARGE: usize = 200;
/// By how many lines at least the change has to make it longer.
const GROWS: usize = 10;
/// What the grammar calls a function.
const FUNCTIONS: [&str; 6] = [
    "arrow_function",
    "function_declaration",
    "function_expression",
    "generator_function",
    "generator_function_declaration",
    "method_definition",
];

/// The functions of a text that no function of a later one was found to be yet.
struct Stood(Vec<Function>);

impl Stood {
    /// How many lines the first of them that is called `name` has. It is found once.
    fn take(&mut self, name: &str) -> Option<usize> {
        let at = self.0.iter().position(|was| was.name == name)?;
        Some(self.0.remove(at).lines)
    }
}

/// A function with a name.
struct Function {
    /// Its name behind those of the functions and the class it stands in: `Page.draw.row`.
    name: String,
    /// Its first line, from 1.
    line: usize,
    lines: usize,
}

impl Script<'_> {
    /// Its functions that have a name, whoever holds another one before it.
    fn functions(&self) -> Vec<Function> {
        let functions = self.nodes().filter(|node| FUNCTIONS.contains(&node.kind()));
        functions
            .filter_map(|node| {
                let mut names = vec![self.name_of(node)?];
                let mut above = node.parent();
                while let Some(holder) = above {
                    names.extend(self.name_of(holder));
                    above = holder.parent();
                }
                names.reverse();
                Some(Function {
                    name: names.join("."),
                    line: node.line(),
                    lines: node.end_position().row + 1 - node.start_position().row,
                })
            })
            .collect()
    }

    /// The name of `node`, a function or a class: its own, or that of the variable, field or property which holds it.
    fn name_of(&self, node: Node<'_>) -> Option<&str> {
        let class = matches!(node.kind(), "class_declaration" | "class");
        if !class && !FUNCTIONS.contains(&node.kind()) {
            return None;
        }
        let name = node.child_by_field_name("name").or_else(|| {
            let holder = node.parent()?;
            let field = match holder.kind() {
                "variable_declarator" | "public_field_definition" => "name",
                "field_definition" => "property",
                "pair" => "key",
                "assignment_expression" => "left",
                _ => return None,
            };
            holder.child_by_field_name(field)
        });
        name.map(|name| self.text(name))
    }
}

impl Edited<'_> {
    /// The functions over [`LARGE`] lines that the change makes [`GROWS`] or more lines longer. What a function inside
    /// another one grew by counts for the inner one alone, where that is asked about. One that is longer still in a change
    /// below grew from there.
    pub(crate) fn growth(&self) -> Result<Vec<Find>, Unparsed> {
        let (Some(before), Some(after)) = (self.before, self.after) else {
            return Ok(Vec::new());
        };
        // No function in it can be asked about.
        if !Script::is_at(self.path) || after.lines().count() <= LARGE {
            return Ok(Vec::new());
        }
        let mut before = Stood(Script::of(self.path, before)?.functions());
        // One that does not read is told of at its own change.
        let below = self.below.iter();
        let below = below.filter_map(|text| Script::of(self.path, text).ok());
        let mut below: Vec<Stood> = below.map(|text| Stood(text.functions())).collect();
        let mut finds = Vec::new();
        // The functions asked about, each with its lines and by how many it grew.
        let mut asked: Vec<(usize, usize, usize)> = Vec::new();
        let grown = Script::of(self.path, after)?.functions();
        let grown = grown.into_iter().filter_map(|now| {
            let was = before.take(&now.name);
            let below = below.iter_mut().filter_map(|stood| stood.take(&now.name));
            let below = below.max().unwrap_or_default();
            Some((now, was?.max(below)))
        });
        // Those inside another one first.
        for (now, was) in grown.collect::<Vec<_>>().into_iter().rev() {
            let last = now.line + now.lines;
            let inner = asked
                .iter()
                .filter(|(line, end, _)| *line >= now.line && *end <= last);
            let inner: usize = inner.map(|(_, _, by)| by).sum();
            let by = now.lines.saturating_sub(was);
            if now.lines <= LARGE || by.saturating_sub(inner) < GROWS {
                continue;
            }
            asked.push((now.line, last, by.saturating_sub(inner)));
            finds.push(Find {
                line: now.line,
                says: format!(
                    "`{}` has {} lines, {by} more than before",
                    now.name, now.lines
                ),
                key: now.name,
            });
        }
        finds.reverse();
        Ok(finds)
    }
}

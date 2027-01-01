//! Which value stands twice in the files of a TypeScript project.

use std::{
    collections::{
        BTreeMap,
        HashMap,
        HashSet,
    },
    sync::Arc,
};

use co_core::TestPath as _;
use tree_sitter::Node;

use crate::{
    change::Edited,
    find::Find,
    script::{
        Script,
        Stands as _,
    },
};

/// A value that the text itself holds, under a name of the file.
#[derive(Debug)]
struct Constant {
    name: String,
    value: String,
    line: usize,
    /// Whether it is a number alone: two of the same may well mean two things.
    number: bool,
    /// Whether its file gives it to others.
    exported: bool,
}

/// What one file says.
#[derive(Debug, Default)]
struct Module {
    constants: Vec<Constant>,
}

impl Script<'_> {
    /// What it says.
    fn module(&self) -> Module {
        let mut module = Module::default();
        for node in self.statements() {
            let exported = node.kind() == "export_statement";
            let node = match exported {
                true => node.child_by_field_name("declaration"),
                false => Some(node),
            };
            let constants = node.filter(|node| {
                let kind = node.child_by_field_name("kind");
                kind.is_some_and(|kind| self.text(kind) == "const")
            });
            for one in constants.iter().flat_map(|node| node.parts()) {
                module.constants.extend(self.constant(one, exported));
            }
        }
        module
    }

    /// The value that `node`, which is `exported` or not, gives a name, where the text holds all of it.
    fn constant(&self, node: Node<'_>, exported: bool) -> Option<Constant> {
        let name = node.child_by_field_name("name")?;
        let mut value = node.child_by_field_name("value")?;
        while [
            "as_expression",
            "satisfies_expression",
            "parenthesized_expression",
        ]
        .contains(&value.kind())
        {
            value = value.named_child(0)?;
        }
        let number = self.is_number(value);
        if name.kind() != "identifier" || !(number || self.is_written_out(value)) {
            return None;
        }
        // A number reads the same with and without its `_`.
        let text = self.text(value).split_whitespace().collect::<String>();
        let value = if number { text.replace('_', "") } else { text };
        (value.len() >= Constant::SHORTEST).then(|| Constant {
            name: self.text(name).to_owned(),
            value,
            line: node.line(),
            number,
            exported,
        })
    }

    /// Whether `node` is a number, or a sum or a product of some.
    fn is_number(&self, node: Node<'_>) -> bool {
        let mut left = vec![node];
        while let Some(node) = left.pop() {
            match node.kind() {
                "number" => {}
                "binary_expression" | "unary_expression" | "parenthesized_expression" => {
                    left.extend(node.parts());
                }
                _ => return false,
            }
        }
        true
    }

    /// Whether `node` is a text, a pattern, or a list or an object of such, without a name of anything else in it.
    fn is_written_out(&self, node: Node<'_>) -> bool {
        let mut left = vec![node];
        let mut holds = false;
        while let Some(node) = left.pop() {
            match node.kind() {
                "string" | "regex" => holds = true,
                "number" | "true" | "false" | "null" => {}
                "array" | "object" => {
                    left.extend(node.parts());
                }
                "pair" => left.extend(node.child_by_field_name("value")),
                "comment" => {}
                _ => return false,
            }
        }
        holds
    }
}

impl Constant {
    /// The shortest value that is looked at: what is shorter stands anywhere.
    const SHORTEST: usize = 4;

    /// Its name as another file might spell it.
    fn plain(&self) -> String {
        self.name.replace('_', "").to_lowercase()
    }
}

/// The files of a project, before a change or after it.
#[derive(Debug)]
pub struct Project {
    /// What each file says, shared by the two sides of a change where it doesn't touch the file.
    modules: BTreeMap<String, Arc<Module>>,
}

impl Project {
    /// The project that `files` make, each a path and its text. What is no script is passed over, and so are a test, whose
    /// values are its own samples, and a file that does not read.
    pub fn of<'t>(files: impl IntoIterator<Item = (&'t str, &'t str)>) -> Project {
        let read = files
            .into_iter()
            .filter(|(path, _)| Script::is_at(path) && !path.is_test());
        let modules = read.filter_map(|(path, text)| {
            let script = Script::of(path, text).ok()?;
            Some((path.to_owned(), Arc::new(script.module())))
        });
        Project {
            modules: modules.collect(),
        }
    }

    /// The project as it was before the change that touches the files `changed`.
    pub fn before(&self, changed: &[Edited<'_>]) -> Project {
        let stood = changed
            .iter()
            .filter_map(|file| Some((file.path, file.before?)));
        let mut modules = self.modules.clone();
        for file in changed {
            modules.remove(file.path);
        }
        modules.extend(Project::of(stood).modules);
        Project { modules }
    }

    /// Each value that the change of `before` into this project writes down though it stands here already: in another
    /// file, or under another name. A number counts where its name is the same too. Where files export one name with
    /// different numbers, each file says its own by it, and two that are the same count for nothing.
    pub fn new_doubles(&self, before: &Project) -> Vec<(String, Find)> {
        let mut places: HashMap<&str, Vec<(&str, &Constant)>> = HashMap::new();
        for (path, module) in &self.modules {
            for constant in &module.constants {
                let places = places.entry(constant.value.as_str()).or_default();
                places.push((path, constant));
            }
        }
        let mut numbers: HashMap<String, HashSet<&str>> = HashMap::new();
        let constants = self.modules.values().flat_map(|module| &module.constants);
        for number in constants.filter(|one| one.number && one.exported) {
            let values = numbers.entry(number.plain()).or_default();
            values.insert(&number.value);
        }
        let says_its_own = |one: &Constant| {
            let values = numbers.get(&one.plain());
            one.number && one.exported && values.is_some_and(|values| values.len() > 1)
        };
        let is_new = |path: &str, constant: &Constant| {
            let stood = before.modules.get(path);
            !stood.is_some_and(|module| {
                let mut stood = module.constants.iter();
                stood.any(|one| one.name == constant.name && one.value == constant.value)
            })
        };
        let mut finds = Vec::new();
        for (path, module) in &self.modules {
            for constant in module.constants.iter().filter(|one| is_new(path, one)) {
                let others = places.get(constant.value.as_str()).into_iter().flatten();
                let other = others
                    .filter(|(place, one)| (*place, one.line) != (path, constant.line))
                    .filter(|(place, one)| {
                        let same = one.plain() == constant.plain();
                        // Of two that the change brings together the later one asks.
                        let first = !is_new(place, one)
                            || (*place, one.line) < (path, constant.line);
                        let apart = says_its_own(constant) && says_its_own(one);
                        first && !apart && (same || !constant.number)
                    })
                    .min_by_key(|(place, one)| (one.plain() != constant.plain(), *place));
                if let Some((place, one)) = other {
                    let find = Find {
                        line: constant.line,
                        key: constant.name.clone(),
                        says: format!(
                            "`{}` is {}, and so is `{}` at {place}:{}",
                            constant.name,
                            Find::short(&constant.value),
                            one.name,
                            one.line
                        ),
                    };
                    finds.push((path.clone(), find));
                }
            }
        }
        finds
    }
}

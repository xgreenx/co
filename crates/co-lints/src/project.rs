//! What the files of a TypeScript project say of each other: who takes what from whom, and which value stands twice.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    iter,
    sync::Arc,
};

use co_core::Globs;
use tree_sitter::Node;

use crate::{
    change::Edited,
    find::Find,
    script::{
        Script,
        Stands as _,
    },
};

/// A name that a file gives to others.
#[derive(Debug)]
struct Export {
    name: String,
    line: usize,
    /// How often the name stands in what gives it.
    stands: usize,
}

/// What a file takes from the one that a text of it names.
#[derive(Debug)]
struct Taken {
    from: String,
    /// The names; none for all there are.
    names: Option<Vec<String>>,
}

/// A value that the text itself holds, under a name of the file.
#[derive(Debug)]
struct Constant {
    name: String,
    value: String,
    line: usize,
    /// Whether it is a number alone: two of the same may well mean two things.
    number: bool,
}

/// What one file says.
#[derive(Debug, Default)]
struct Module {
    exports: Vec<Export>,
    taken: Vec<Taken>,
    constants: Vec<Constant>,
    /// How often each name stands in its code and its texts, comments aside.
    names: HashMap<String, usize>,
}

/// The names in `text`.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .filter(|word| !word.is_empty())
}

impl Script<'_> {
    /// What it says.
    fn module(&self) -> Module {
        let mut module = Module::default();
        for node in self.nodes() {
            match node.kind() {
                "import_statement" => module.taken.extend(self.imported(node)),
                "export_statement" => self.exported(node, &mut module),
                "string" | "template_string" => {
                    // A file that a text names is taken whole: a worker's, a test's double, one that is asked for late.
                    let named = self.quoted(node);
                    if !Script::is_source(node)
                        && (named.starts_with('.')
                            || Script::is_at(named)
                            || Project::aliased(named).is_some())
                    {
                        module.taken.push(Taken {
                            from: named.to_owned(),
                            names: None,
                        });
                    }
                }
                _ => {}
            }
            // The name of a file is no use of what the file holds, though the two are often one word.
            let of_source = node.parent().is_some_and(Script::is_source);
            if node.child_count() == 0 && node.kind() != "comment" && !of_source {
                for word in words(self.text(node)) {
                    *module.names.entry(word.to_owned()).or_default() += 1;
                }
            }
        }
        for node in self.statements() {
            let node = match node.kind() {
                "export_statement" => node.child_by_field_name("declaration"),
                _ => Some(node),
            };
            let constants = node.filter(|node| {
                let kind = node.child_by_field_name("kind");
                kind.is_some_and(|kind| self.text(kind) == "const")
            });
            for one in constants.iter().flat_map(|node| node.parts()) {
                module.constants.extend(self.constant(one));
            }
        }
        module
    }

    /// Whether `node` is the text that names the file of an import, or of an export that gives on.
    fn is_source(node: Node<'_>) -> bool {
        let holders = ["import_statement", "export_statement"];
        node.kind() == "string"
            && node
                .parent()
                .is_some_and(|parent| holders.contains(&parent.kind()))
    }

    /// What the import `node` takes.
    fn imported(&self, node: Node<'_>) -> Option<Taken> {
        let from = self.quoted(node.child_by_field_name("source")?).to_owned();
        let clause = node
            .parts()
            .into_iter()
            .find(|part| part.kind() == "import_clause");
        // Without names it runs the file.
        let mut names = Vec::new();
        for part in clause.iter().flat_map(|clause| clause.parts()) {
            match part.kind() {
                "identifier" => names.push("default".to_owned()),
                "named_imports" => names.extend(self.listed(part)),
                _ => return Some(Taken { from, names: None }),
            }
        }
        Some(Taken {
            from,
            names: Some(names),
        })
    }

    /// The names that stand in the list `node`, each as the file it comes from calls it.
    fn listed(&self, node: Node<'_>) -> Vec<String> {
        node.parts()
            .into_iter()
            .filter_map(|one| one.child_by_field_name("name"))
            .map(|name| self.quoted(name).to_owned())
            .collect()
    }

    /// Writes into `module` what the export `node` gives, and what it takes to give it on.
    fn exported(&self, node: Node<'_>, module: &mut Module) {
        let list = node
            .parts()
            .into_iter()
            .find(|part| part.kind() == "export_clause");
        if let Some(source) = node.child_by_field_name("source") {
            // Whoever gives on what another file holds is held to use it.
            module.taken.push(Taken {
                from: self.quoted(source).to_owned(),
                names: list.map(|list| self.listed(list)),
            });
            return;
        }
        let mut give = |name: &str, line: usize, stands: usize| {
            let same = module.exports.iter_mut().find(|one| one.name == name);
            match same {
                // The signatures of one function.
                Some(same) => same.stands += stands,
                None => module.exports.push(Export {
                    name: name.to_owned(),
                    line,
                    stands,
                }),
            }
        };
        for one in list.iter().flat_map(|list| list.parts()) {
            // One under another name is left alone: which of the two others ask for is not looked at.
            if let Some(name) = one.child_by_field_name("name")
                && one.child_by_field_name("alias").is_none()
            {
                give(self.quoted(name), one.line(), 2);
            }
        }
        let Some(declared) = node.child_by_field_name("declaration") else {
            return;
        };
        let default = node
            .children(&mut node.walk())
            .any(|part| part.kind() == "default");
        if default {
            return;
        }
        if let Some(name) = declared.child_by_field_name("name") {
            give(self.text(name), declared.line(), 1);
        }
        for one in declared.parts() {
            let name = one.child_by_field_name("name");
            if one.kind() == "variable_declarator"
                && let Some(name) = name.filter(|name| name.kind() == "identifier")
            {
                give(self.text(name), one.line(), 1);
            }
        }
    }

    /// The value that `node` gives a name, where the text holds all of it.
    fn constant(&self, node: Node<'_>) -> Option<Constant> {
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
    /// The files by each way to name them from a folder above them, without the ending: `ui/button` and `button` for
    /// `src/ui/button.tsx`; `ui` too for `src/ui/index.ts`.
    tails: HashMap<String, Vec<String>>,
}

impl Project {
    /// The project that `files` make, each a path and its text. What is no script is passed over, and so is a file that
    /// does not read.
    pub fn of<'t>(files: impl IntoIterator<Item = (&'t str, &'t str)>) -> Project {
        let read = files.into_iter().filter(|(path, _)| Script::is_at(path));
        let modules = read.filter_map(|(path, text)| {
            let script = Script::of(path, text).ok()?;
            Some((path.to_owned(), Arc::new(script.module())))
        });
        Project::new(modules.collect())
    }

    /// The project of `modules`, with the ways to name each.
    fn new(modules: BTreeMap<String, Arc<Module>>) -> Project {
        let mut tails: HashMap<String, Vec<String>> = HashMap::new();
        for path in modules.keys() {
            let stem = path
                .rsplit_once('.')
                .map_or(path.as_str(), |(stem, _)| stem);
            let folder = stem.strip_suffix("/index");
            for stem in iter::once(stem).chain(folder) {
                let starts =
                    iter::once(0).chain(stem.match_indices('/').map(|(at, _)| at + 1));
                for start in starts {
                    let tail = stem.get(start..).unwrap_or_default().to_owned();
                    tails.entry(tail).or_default().push(path.clone());
                }
            }
        }
        Project { modules, tails }
    }

    /// What `from` names below the folder that an alias stands for, as `@/` or `~/` do; none where it names no alias.
    fn aliased(from: &str) -> Option<&str> {
        ["@/", "~/"]
            .iter()
            .find_map(|alias| from.strip_prefix(alias))
            .filter(|rest| !rest.is_empty())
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
        Project::new(modules)
    }

    /// The files that `from`, a text in the file `path`, names: by a way from there, by the name of one beside it, or by an
    /// alias of a folder. Which folder an alias stands for is set where no lint reads, so it names each file that the rest
    /// of the way fits.
    fn named(&self, path: &str, from: &str) -> Vec<&str> {
        let from = from.split(['?', '#']).next().unwrap_or_default();
        match Project::aliased(from) {
            Some(rest) => self.tailed(rest),
            None => self.beside(path, from).into_iter().collect(),
        }
    }

    /// The files that end in `rest`, with the ending it has once built, its own or none.
    fn tailed(&self, rest: &str) -> Vec<&str> {
        let endings = [".js", ".mjs", ".cjs", ".jsx"].iter().chain(Script::READS);
        let stem = endings
            .filter_map(|ending| rest.strip_suffix(ending))
            .min_by_key(|stem| stem.len())
            .unwrap_or(rest);
        let paths = self.tails.get(stem).into_iter().flatten();
        paths.map(String::as_str).collect()
    }

    /// The file that `from`, a text in the file `path`, names by a way from there, or by the name of one beside it.
    fn beside(&self, path: &str, from: &str) -> Option<&str> {
        let from =
            Some(from).filter(|from| from.starts_with('.') || Script::is_at(from))?;
        let mut place: Vec<&str> = path.split('/').collect();
        place.pop();
        for step in from.split('/') {
            match step {
                "" | "." => {}
                ".." => drop(place.pop()?),
                step => place.push(step),
            }
        }
        let place = place.join("/");
        // A file is named with the ending it has once it is built, or with none.
        let bare = [".js", ".mjs", ".cjs", ".jsx"]
            .iter()
            .find_map(|ending| place.strip_suffix(ending));
        let ends = |stem: &str| {
            Script::READS
                .iter()
                .map(|ending| format!("{stem}{ending}"))
                .collect::<Vec<_>>()
        };
        iter::once(place.clone())
            .chain(ends(&place))
            .chain(bare.into_iter().flat_map(ends))
            .chain(ends(&format!("{place}/index")))
            .find_map(|place| self.modules.get_key_value(&place))
            .map(|(path, _)| path.as_str())
    }

    /// The files that some of `entries` lead to, themselves among them.
    fn reached(&self, entries: &Globs) -> BTreeSet<&str> {
        let begin = self.modules.keys().map(String::as_str);
        let mut left: Vec<&str> = begin.filter(|path| entries.holds(path)).collect();
        let mut reached: BTreeSet<&str> = left.iter().copied().collect();
        while let Some(path) = left.pop() {
            let module = self.modules.get(path);
            let taken = module.iter().flat_map(|module| &module.taken);
            let next = taken.flat_map(|taken| self.named(path, &taken.from));
            for next in next.collect::<Vec<_>>() {
                if reached.insert(next) {
                    left.push(next);
                }
            }
        }
        reached
    }

    /// The code that nobody uses, where a program starts in `entries`: a file that none of them leads to, and what a file
    /// gives to others and nobody takes.
    fn unused(&self, entries: &Globs) -> Vec<Unused> {
        let reached = self.reached(entries);
        let mut whole: HashSet<&str> = HashSet::new();
        let mut one: HashSet<(&str, &str)> = HashSet::new();
        // What a package gives is known by its name alone: the package may be one of the project's own.
        let mut anywhere: HashSet<&str> = HashSet::new();
        for (path, module) in &self.modules {
            for taken in &module.taken {
                let named = self.named(path, &taken.from);
                if named.is_empty() {
                    anywhere.extend(taken.names.iter().flatten().map(String::as_str));
                }
                for from in named {
                    match &taken.names {
                        None => drop(whole.insert(from)),
                        Some(names) => {
                            one.extend(names.iter().map(|name| (from, name.as_str())));
                        }
                    }
                }
            }
        }
        let mut unused = Vec::new();
        for (path, module) in &self.modules {
            if entries.holds(path) {
                continue;
            }
            if !reached.contains(path.as_str()) {
                unused.push(Unused {
                    path: path.clone(),
                    line: 1,
                    what: What::File,
                });
                continue;
            }
            for export in &module.exports {
                let name = export.name.as_str();
                if whole.contains(path.as_str())
                    || one.contains(&(path, name))
                    || anywhere.contains(name)
                {
                    continue;
                }
                let here = module.names.get(name).copied().unwrap_or_default();
                let elsewhere = || {
                    let mut others =
                        self.modules.iter().filter(|(other, _)| *other != path);
                    others.any(|(_, module)| module.names.contains_key(name))
                };
                let what = match here > export.stands {
                    true => What::Export(name.to_owned()),
                    // Another file may ask for it in a way that no import shows.
                    false if elsewhere() => continue,
                    false => What::Code(name.to_owned()),
                };
                unused.push(Unused {
                    path: path.clone(),
                    line: export.line,
                    what,
                });
            }
        }
        unused
    }

    /// The code that nobody uses since the change of `before` into this project.
    pub fn newly_unused(&self, before: &Project, entries: &Globs) -> Vec<(String, Find)> {
        let stood = before.unused(entries);
        let stood: HashSet<(&str, &What)> = stood
            .iter()
            .map(|one| (one.path.as_str(), &one.what))
            .collect();
        self.unused(entries)
            .iter()
            .filter(|one| !stood.contains(&(one.path.as_str(), &one.what)))
            .map(Unused::find)
            .collect()
    }

    /// Each value that the change of `before` into this project writes down though it stands here already: in another
    /// file, or under another name. A number counts where its name is the same too.
    pub fn new_doubles(&self, before: &Project) -> Vec<(String, Find)> {
        let mut places: HashMap<&str, Vec<(&str, &Constant)>> = HashMap::new();
        for (path, module) in &self.modules {
            for constant in &module.constants {
                let places = places.entry(constant.value.as_str()).or_default();
                places.push((path, constant));
            }
        }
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
                        first && (same || !constant.number)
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

/// What nobody uses.
#[derive(Debug, PartialEq, Eq, Hash)]
enum What {
    /// A file.
    File,
    /// What a file gives to others, and does not use itself.
    Code(String),
    /// The word `export` alone: the file itself uses it.
    Export(String),
}

/// One thing that nobody uses.
#[derive(Debug)]
struct Unused {
    path: String,
    line: usize,
    what: What,
}

impl Unused {
    fn find(&self) -> (String, Find) {
        let (key, says) = match &self.what {
            What::File => ("the file", "no entry file leads to this file".to_owned()),
            What::Code(name) => (name.as_str(), format!("nobody uses `{name}`")),
            What::Export(name) => (
                name.as_str(),
                format!("nobody imports `{name}`, which this file alone uses"),
            ),
        };
        let find = Find {
            line: self.line,
            key: key.to_owned(),
            says,
        };
        (self.path.clone(), find)
    }
}

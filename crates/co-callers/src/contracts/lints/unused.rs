//! What a project declares and nobody names.

use super::{
    Asks,
    Look,
};
use crate::{
    NoPart,
    contracts::{
        code::Declared,
        tree::{
            Id,
            Node,
            Role,
        },
    },
    lints::Place,
};
use std::collections::HashSet;

/// How many digits of a mark stand in assembly: the first four bytes of an error, by which a revert is known.
const DIGITS: usize = 8;

/// Whether `text` holds `word`, and not as a part of a longer one.
fn holds(text: &str, word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    text.match_indices(word).any(|(at, _)| {
        let (before, rest) = text.split_at(at);
        let after = rest.strip_prefix(word).unwrap_or_default();
        !before.ends_with(part) && !after.starts_with(part)
    })
}

impl Node {
    /// Whether one of the texts of `assembly` may name it, an error or an event, by its bytes.
    fn is_marked(&self, assembly: &[String]) -> bool {
        let is_known = matches!(&*self.kind, "ErrorDefinition" | "EventDefinition");
        let mark = self.mark.as_ref().and_then(|mark| mark.get(..DIGITS));
        let holds = |text: &String| mark.is_none_or(|mark| text.contains(mark));
        is_known && assembly.iter().any(holds)
    }
}

impl Look<'_, '_> {
    /// What nothing names, neither a contract nor a test: a declaration that nobody outside can name, and an import.
    pub(crate) fn unused(&self) -> Result<Vec<Place>, NoPart> {
        let used = self.used();
        let code = self.laid.code;
        let names = used.iter().filter_map(|id| code.declared.get(id));
        let names: HashSet<&str> = names.map(|one| one.node.name.as_str()).collect();
        let assembly = self.assembly();
        let unused = code.declared.iter().filter(|(id, one)| {
            let node = one.node;
            self.is_written(**id)
                && !used.contains(id)
                && self.is_ours_alone(one)
                // An event that a library emits is declared once more for whoever reads the contract.
                && !(node.is_type() && names.contains(node.name.as_str()))
        });
        let mut places = Vec::new();
        for (id, one) in unused {
            self.has_time()?;
            let node = one.node;
            if node.is_marked(&assembly)
                || self.laid.tests.know(&node.name)
                || self.is_unread(&node.name)
            {
                continue;
            }
            let Some(name) = self.laid.name(*id) else {
                continue;
            };
            let asks = Asks {
                lint: "unused-code",
                says: format!("nobody uses `{name}`"),
                of: vec![name],
                size: None,
            };
            places.extend(self.place(node.src, asks));
        }
        places.extend(self.unused_imports()?);
        Ok(places)
    }

    /// The declarations that anything but themselves names.
    fn used(&self) -> HashSet<Id> {
        let mut used = HashSet::new();
        for tree in self.nodes.values() {
            for top in tree.all(Role::Other) {
                if top.is("ImportDirective") {
                    continue;
                }
                let parts: Vec<&Node> = match top.is("ContractDefinition") {
                    true => top.below.iter().map(|(_, node)| node).collect(),
                    false => vec![top],
                };
                for part in parts {
                    let names = part.within().filter_map(|node| node.names);
                    used.extend(names.filter(|id| *id != part.id));
                }
            }
        }
        used
    }

    /// Whether no other project can name `one`: a library, an interface and an abstract contract are there for others, and
    /// what may be replaced is so for whoever inherits it.
    fn is_ours_alone(&self, one: &Declared<'_>) -> bool {
        let node = one.node;
        if node.is_virtual || !node.replaces.is_empty() {
            return false;
        }
        let may_go = match node.kind.as_str() {
            "FunctionDefinition" => {
                matches!(node.sort.as_str(), "function" | "freeFunction")
                    && !node.is_open()
            }
            // One that can change has its place in storage, which a deployed contract keeps.
            "VariableDeclaration" => node.is_fixed && !node.is_open(),
            _ => true,
        };
        let around = one.of.and_then(|of| self.laid.code.contracts.get(&of));
        may_go
            && (node.visibility == "private"
                || around.is_some_and(|one| one.is("contract") && !one.node.is_abstract))
    }

    /// The texts with assembly, in small letters.
    fn assembly(&self) -> Vec<String> {
        let texts = self.laid.project.texts.values();
        let texts = texts.filter(|text| text.contains("assembly"));
        texts.map(|text| text.to_lowercase()).collect()
    }

    /// What a file imports by name and neither uses nor hands on.
    fn unused_imports(&self) -> Result<Vec<Place>, NoPart> {
        let mut places = Vec::new();
        for (path, tree) in self.own() {
            // One that holds nothing else is there for whoever imports it.
            let hands_all_on = tree
                .all(Role::Other)
                .filter(|one| !one.kind.is_empty())
                .all(|one| matches!(&*one.kind, "ImportDirective" | "PragmaDirective"));
            if let Some(text) = self.laid.project.texts.get(path)
                && !hands_all_on
            {
                places.extend(self.unused_imports_of(path, tree, text)?);
            }
        }
        Ok(places)
    }

    /// The same of the file at `path`, whose text is `text`.
    fn unused_imports_of(
        &self,
        path: &str,
        tree: &Node,
        text: &str,
    ) -> Result<Vec<Place>, NoPart> {
        let imports = || {
            tree.all(Role::Other)
                .filter(|one| one.is("ImportDirective"))
        };
        let mut rest = text.as_bytes().to_vec();
        for import in imports() {
            let to = import.src.start + import.src.length;
            if let Some(bytes) = rest.get_mut(import.src.start..to) {
                bytes.fill(b' ');
            }
        }
        let rest = String::from_utf8_lossy(&rest);
        let mut places = Vec::new();
        for import in imports() {
            for alias in import.all(Role::Other) {
                // One import can name each word of a long text.
                self.has_time()?;
                let foreign = alias.all(Role::Other).map(|one| one.name.as_str());
                let own = [alias.name.as_str()]
                    .into_iter()
                    .filter(|name| !name.is_empty());
                let Some(name) = own.chain(foreign).next() else {
                    continue;
                };
                if holds(&rest, name) || self.hands_on(path, name) {
                    continue;
                }
                let asks = Asks {
                    lint: "unused-code",
                    of: vec![format!("import {name}")],
                    size: None,
                    says: format!("nobody uses `{name}`, which this file imports"),
                };
                places.extend(self.place(import.src, asks));
            }
        }
        Ok(places)
    }

    /// Whether a file that was left out names `name`.
    fn is_unread(&self, name: &str) -> bool {
        let lacking = self.laid.project.lacking.iter();
        lacking
            .flat_map(|lacking| &lacking.texts)
            .any(|text| holds(text, name))
    }

    /// Whether another file may take `name` from the one at `path`.
    fn hands_on(&self, path: &str, name: &str) -> bool {
        let file = path.rsplit('/').next().unwrap_or(path);
        let mut imports = self
            .nodes
            .values()
            .flat_map(|tree| tree.all(Role::Other))
            .filter(|one| one.is("ImportDirective"));
        imports.any(|import| {
            let text = self.text(import);
            let whole = import.all(Role::Other).next().is_none();
            text.contains(file) && (whole || holds(&text, name))
        })
    }
}

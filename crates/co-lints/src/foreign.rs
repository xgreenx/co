//! Plain data of a common crate under a name that a type of ours may have too.

use std::collections::BTreeSet;
use syn::{
    ItemUse,
    Path,
    UseTree,
    visit::Visit,
};

/// The crate and the type. It counts by the path it is written with, or by the `use` that brings it in.
const TYPES: [(&str, &str); 3] = [
    ("serde_json", "Value"),
    ("toml", "Table"),
    ("toml", "Value"),
];

/// The names that stand for one of [`TYPES`] in a file.
#[derive(Default)]
pub(crate) struct Foreign(BTreeSet<String>);

impl Foreign {
    /// Whether `path` is one of them.
    pub(crate) fn holds(&self, path: &Path) -> bool {
        let (Some(first), Some(last)) = (path.segments.first(), path.segments.last())
        else {
            return false;
        };
        match path.segments.len() {
            1 => self.0.contains(&first.ident.to_string()),
            _ => TYPES
                .iter()
                .any(|(from, name)| first.ident == from && last.ident == name),
        }
    }

    /// Takes in what `tree`, below the crate `from`, brings in.
    fn bring(&mut self, from: &str, tree: &UseTree) {
        let (name, called) = match tree {
            UseTree::Path(path) => return self.bring(from, &path.tree),
            UseTree::Group(group) => {
                return group.items.iter().for_each(|tree| self.bring(from, tree))
            }
            UseTree::Name(name) => (&name.ident, &name.ident),
            UseTree::Rename(rename) => (&rename.ident, &rename.rename),
            UseTree::Glob(_) => return,
        };
        if TYPES.iter().any(|(of, plain)| from == *of && name == plain) {
            self.0.insert(called.to_string());
        }
    }
}

impl<'ast> Visit<'ast> for Foreign {
    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        let trees = match &item.tree {
            UseTree::Group(group) => group.items.iter().collect(),
            tree => vec![tree],
        };
        for tree in trees {
            if let UseTree::Path(path) = tree {
                self.bring(&path.ident.to_string(), &path.tree);
            }
        }
    }
}

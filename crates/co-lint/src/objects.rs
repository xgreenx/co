//! Free functions that take an object of the repository first, and so are methods of it.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use crate::place::{Finding, Place};
use crate::rust_file::{Function, RustFile};

/// The types a repository declares, each with the crates that do.
#[derive(Debug)]
pub struct Objects<'s>(BTreeMap<&'s str, BTreeSet<PathBuf>>);

/// The crate a file is of.
trait InCrate {
    /// The folder that holds the crate's `src`.
    fn in_crate(&self) -> PathBuf;
}

impl InCrate for Path {
    fn in_crate(&self) -> PathBuf {
        let source = Component::Normal(OsStr::new("src"));
        self.components().take_while(|part| *part != source).collect()
    }
}

/// The name of a crate, as a path begins with it.
trait IsCrate {
    /// Whether `folder` is the crate of this name: `store` holds `app_store`, and so does `app-store`.
    fn is_crate(&self, folder: &Path) -> bool;
}

impl IsCrate for str {
    fn is_crate(&self, folder: &Path) -> bool {
        let folder = folder
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .replace('-', "_");
        let before = self.strip_suffix(&*folder).filter(|_| !folder.is_empty());
        before.is_some_and(|before| before.is_empty() || before.ends_with('_'))
    }
}

impl<'s> Objects<'s> {
    /// The types of a repository's `sources`; those that stand for one plain value are no objects.
    pub fn of(sources: &'s [RustFile]) -> Objects<'s> {
        let values: BTreeSet<&String> = sources.iter().flat_map(|source| &source.values).collect();
        let mut objects: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        for source in sources {
            for (declared, several) in &source.declares {
                if *several || !values.contains(declared) {
                    objects
                        .entry(declared.as_str())
                        .or_default()
                        .insert(source.path.in_crate());
                }
            }
        }
        Objects(objects)
    }

    /// The free functions of `source` that take an object first: each where the object is of the same crate, and two or
    /// more together where it is of another, since a trait for one function is more code than it saves.
    pub fn methods(&self, source: &RustFile) -> Vec<Place> {
        let own = source.path.in_crate();
        let taken = |function: &Function| Some(source.resolved(function.parameters.first()?.refers.as_ref()?));
        let free = || source.functions.iter().filter(|function| function.free);
        let mut places = Vec::new();
        for function in free() {
            let Some(object) = taken(function) else { continue };
            let Some(crates) = self.0.get(object.name.as_str()) else {
                continue;
            };
            let finding = match &object.root {
                None if crates.contains(&own) => Finding::Method { of: object.name },
                Some(root)
                    if crates.iter().any(|folder| root.is_crate(folder))
                        && free().filter(|other| taken(other).as_ref() == Some(&object)).count() > 1 =>
                {
                    Finding::Methods { of: object.name }
                }
                _ => continue,
            };
            places.push(Place {
                line: function.line,
                function: function.name.clone(),
                finding,
            });
        }
        places
    }
}

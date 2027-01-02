//! What the facts do not tell of.

use super::CrateFacts;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::Path,
};

/// The folders of a package that cargo builds for tests, measurements and examples alone.
const APART: [&str; 3] = ["benches", "examples", "tests"];

/// Why code was not seen.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// It is there for tests, measurements or examples alone, which were not built.
    Test,
    /// It needs this, which the build had not, such as another system.
    Needs(String),
    /// It stands in a macro's call with a condition among its words, which is not looked into.
    Macro,
    /// No crate that was built names the file.
    Unnamed,
}

/// Code that no facts tell of.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unseen {
    /// Its file, as the compiler was given those around it.
    pub file: String,
    /// Its first and last line, from 1; none for the whole file.
    pub lines: Option<(u32, u32)>,
    /// Its name, where it has one.
    pub name: Option<String>,
    /// Why.
    pub why: Why,
    /// The last words of the paths, the fields and the method calls in it, where its text was looked at.
    pub words: BTreeSet<String>,
}

impl Unseen {
    /// Whether it may run where this program does, or where it is built otherwise.
    pub(crate) fn serves(&self) -> bool {
        self.why != Why::Test
    }

    /// Whether this word stands in it as a name.
    pub(crate) fn holds(&self, word: &str) -> bool {
        self.words.contains(word) || self.name.as_deref() == Some(word)
    }

    /// What the files of the packages hold and no crate among `facts` does, by its place.
    pub fn of(facts: &[CrateFacts]) -> BTreeSet<Self> {
        let read: BTreeSet<&str> = facts.iter().flat_map(CrateFacts::files).collect();
        let mut all = BTreeSet::new();
        // A crate that was built with its tests holds what the one without them leaves out.
        let mut left: BTreeMap<_, (usize, Why, BTreeSet<String>)> = BTreeMap::new();
        let mut modules = BTreeMap::new();
        let mut readers: BTreeMap<&str, usize> = BTreeMap::new();
        for one in facts {
            for file in one.files() {
                *readers.entry(file).or_default() += 1;
            }
            for out in one.left_out() {
                let why = match out.needs {
                    _ if out.test => Why::Test,
                    Some(needs) => Why::Needs(needs.to_owned()),
                    None => Why::Macro,
                };
                if let Some(module) = out.module {
                    modules.insert(module, why.clone());
                }
                let at = (out.file, out.line, out.last, out.name);
                let words = || out.words.iter().map(|&word| word.to_owned()).collect();
                left.entry(at).or_insert_with(|| (0, why, words())).0 += 1;
            }
        }
        for ((file, first, last, name), (times, why, words)) in left {
            if readers.get(file) == Some(&times) {
                all.insert(Self {
                    file: file.to_owned(),
                    lines: Some((first, last)),
                    name: name.map(str::to_owned),
                    why,
                    words,
                });
            }
        }
        for one in facts {
            for (file, words) in one.around().filter(|(file, _)| !read.contains(file)) {
                all.insert(Self {
                    file: file.to_owned(),
                    lines: None,
                    name: None,
                    why: one.why(file, &modules),
                    words: words
                        .iter()
                        .map(|word| one.text(*word).to_owned())
                        .collect(),
                });
            }
        }
        all
    }
}

/// Whether a file, as its package names it, is there for tests, measurements or examples alone.
pub fn stands_apart(below: &Path) -> bool {
    let first = below.components().next();
    first.is_some_and(|first| APART.iter().any(|name| first.as_os_str() == *name))
}

impl CrateFacts {
    /// Why no crate read this file of the package.
    fn why(&self, file: &str, modules: &BTreeMap<&str, Why>) -> Why {
        let below = Path::new(file).strip_prefix(self.package()).ok();
        if below.is_some_and(stands_apart) {
            return Why::Test;
        }
        let module = Path::new(file).with_extension("");
        module
            .ancestors()
            .find_map(|folder| modules.get(folder.to_str()?))
            .cloned()
            .unwrap_or(Why::Unnamed)
    }
}

impl fmt::Display for Unseen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.file)?;
        if let Some((first, last)) = self.lines {
            write!(f, ":{first}-{last}")?;
        }
        if let Some(name) = &self.name {
            write!(f, " {name}")?;
        }
        Ok(())
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Test => f.write_str("for tests, measurements or examples"),
            Self::Needs(needs) => write!(f, "needs {needs}"),
            Self::Macro => f.write_str("a macro's call with a `cfg`, not looked into"),
            Self::Unnamed => f.write_str("in no crate that was built"),
        }
    }
}

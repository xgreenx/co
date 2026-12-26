//! The errors and contracts of Solidity that a change adds and that no test names.

use std::collections::BTreeSet;

use crate::{
    find::Find,
    tree::Tree,
    words::{
        Tongue,
        Word,
    },
};

/// How a Solidity file's name ends.
const SOLIDITY: &str = ".sol";
/// How the name of a test and of a script ends in Foundry.
const BESIDE: [&str; 2] = [".t.sol", ".s.sol"];
/// The folders of tests and scripts.
const FOLDERS: [&str; 4] = ["test", "tests", "script", "scripts"];

/// An error or a contract that a file declares.
struct Declared<'t> {
    /// `error` or `contract`.
    kind: &'t str,
    name: &'t str,
    line: usize,
}

impl<'t> Declared<'t> {
    /// Those among `words`. An abstract contract, a library and an interface are tested by what uses them.
    fn among(words: &[Word<'t>]) -> Vec<Declared<'t>> {
        let before = std::iter::once(None).chain(words.iter().map(Some));
        let named = before.zip(words.windows(3));
        named
            .filter_map(|(before, three)| {
                let [kind, name, after] = three else {
                    return None;
                };
                let declares = match kind.text {
                    "error" => after.text == "(",
                    "contract" => {
                        ["{", "is", "layout"].contains(&after.text)
                            && before.is_none_or(|before| before.text != "abstract")
                    }
                    _ => false,
                };
                declares.then_some(Declared {
                    kind: kind.text,
                    name: name.text,
                    line: kind.line,
                })
            })
            .collect()
    }
}

impl Tree<'_> {
    /// Whether the file at `path` is a test, a script or what they use.
    fn is_beside(path: &str) -> bool {
        BESIDE.iter().any(|ending| path.ends_with(ending))
            || path.rsplit_once('/').is_some_and(|(folders, _)| {
                folders.split('/').any(|one| FOLDERS.contains(&one))
            })
    }

    /// The errors and contracts that the change adds to the project's Solidity and that no test names, each with its
    /// file. One that stood in a changed file before was moved.
    pub(crate) fn untested(&self) -> Vec<(String, Find)> {
        let ours = |path: &str| path.ends_with(SOLIDITY) && !Tree::is_beside(path);
        let mut stood = BTreeSet::new();
        let mut added = Vec::new();
        for file in self.changed {
            let before = Tongue::Solidity.words(file.before.unwrap_or_default());
            stood.extend(Declared::among(&before).into_iter().map(|one| one.name));
            if ours(file.path) {
                let after = Tongue::Solidity.words(file.after.unwrap_or_default());
                let declared = Declared::among(&after).into_iter();
                added.extend(declared.map(|one| (file.path, one)));
            }
        }
        added.retain(|(_, one)| !stood.contains(one.name));
        if added.is_empty() {
            return Vec::new();
        }
        let tests = self.files.iter().filter(|(path, _)| Tree::is_beside(path));
        let mut named = BTreeSet::new();
        for (path, text) in tests {
            let Some(tongue) = Tongue::of(path) else {
                continue;
            };
            // A test may name an error inside a text: `"Closed()"`.
            let words = tongue.words(text).into_iter();
            named.extend(words.flat_map(|word| {
                word.text
                    .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            }));
        }
        let untested = added
            .into_iter()
            .filter(|(_, one)| !named.contains(one.name));
        untested
            .map(|(path, Declared { kind, name, line })| {
                let find = Find {
                    line,
                    key: format!("{kind} {name}"),
                    says: format!("no test names the {kind} `{name}`"),
                };
                (path.to_owned(), find)
            })
            .collect()
    }
}

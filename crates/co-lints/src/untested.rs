//! The errors and contracts of Solidity that a change adds and that no test names.

use std::collections::BTreeSet;

use co_core::{
    Made as _,
    SolidityPath as _,
};

use crate::{
    find::Find,
    tree::Tree,
    words::{
        Tongue,
        Word,
    },
};

/// The folders of tests.
const TESTS: [&str; 3] = ["test", "tests", "e2e"];
/// What stands before the ending in the name of a test, as in `Gate.t.sol` and `calls.test.ts`.
const TEST: [&str; 3] = ["t", "test", "spec"];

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
    /// Whether the file at `path` is a test or stands beside tests.
    pub(crate) fn is_test(path: &str) -> bool {
        let (above, name) = path.rsplit_once('/').unwrap_or(("", path));
        above.split('/').any(|one| TESTS.contains(&one))
            || name.split('.').skip(1).any(|part| TEST.contains(&part))
    }

    /// The errors and contracts that the change adds to the project's Solidity and that no test names, each with its
    /// file. One that stood in a changed file before was moved.
    pub(crate) fn untested(&self) -> Vec<(String, Find)> {
        let mut stood = BTreeSet::new();
        let mut added = Vec::new();
        for file in self.changed {
            let before = Tongue::Solidity.words(file.before.unwrap_or_default());
            stood.extend(Declared::among(&before).into_iter().map(|one| one.name));
            let after = file.after.unwrap_or_default();
            if file.path.is_deployed() && !after.is_made() {
                let after = Tongue::Solidity.words(after);
                let declared = Declared::among(&after).into_iter();
                added.extend(declared.map(|one| (file.path, one)));
            }
        }
        added.retain(|(_, one)| !stood.contains(one.name));
        if added.is_empty() {
            return Vec::new();
        }
        let tests = self.files.iter().filter(|(path, _)| Tree::is_test(path));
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

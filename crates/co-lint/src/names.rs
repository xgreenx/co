//! Neighbouring parameters that a caller can swap without an error, though the repository has a type for each.

use std::collections::{BTreeMap, BTreeSet};

use crate::place::{Finding, Place};
use crate::rust_file::RustFile;

/// How often a name stands beside its type before it is known, and before it is sure.
const KNOWN: usize = 3;
const SURE: usize = 8;

/// The types that a repository gives to the values of each name.
#[derive(Debug)]
pub struct Names<'s>(BTreeMap<&'s str, BTreeMap<&'s str, usize>>);

/// The type that most values of a name have.
struct Known<'s> {
    named: &'s str,
    /// The name nearly always means it.
    sure: bool,
}

impl<'s> Names<'s> {
    /// The names of a repository's `sources`.
    pub fn of(sources: &'s [RustFile]) -> Names<'s> {
        let values: BTreeSet<&str> = sources
            .iter()
            .flat_map(|source| &source.values)
            .map(String::as_str)
            .collect();
        let mut names: BTreeMap<_, BTreeMap<_, usize>> = BTreeMap::new();
        for source in sources {
            let parameters = source.functions.iter().flat_map(|function| &function.parameters);
            let held = parameters.filter_map(|one| Some((one.name.as_str(), one.holds.as_deref()?)));
            let fields = source
                .fields
                .iter()
                .map(|(name, holds)| (name.as_str(), holds.as_str()));
            for (name, holds) in held.chain(fields) {
                if values.contains(holds) {
                    *names.entry(name).or_default().entry(holds).or_default() += 1;
                }
            }
        }
        Names(names)
    }

    /// The type of `name`, or else of its last word: `old_sha` is a `sha`. None for a parameter that goes unused.
    fn known(&self, name: &str) -> Option<Known<'s>> {
        if name.starts_with('_') {
            return None;
        }
        let last = name.rsplit('_').next()?;
        let types = self.0.get(name).or_else(|| self.0.get(last))?;
        let all: usize = types.values().sum();
        let (named, count) = types.iter().max_by_key(|(_, count)| **count)?;
        (*count >= KNOWN && count * 2 > all).then(|| Known {
            named,
            sure: *count >= SURE && count * 5 >= all * 4,
        })
    }

    /// The neighbours in `source` that a caller can swap: both names are known, at least one of them is sure, and they
    /// stand for two types. Two values of one type, as `base` and `head`, are none: a type would not tell them apart.
    pub fn swaps(&self, source: &RustFile) -> Vec<Place> {
        let mut swaps = Vec::new();
        for function in &source.functions {
            for pair in function.parameters.windows(2) {
                let [first, second] = pair else { continue };
                if !first.is_plain() || first.written != second.written {
                    continue;
                }
                if let Some(written) = &first.written
                    && let (Some(one), Some(two)) = (self.known(&first.name), self.known(&second.name))
                    && one.named != two.named
                    && (one.sure || two.sure)
                {
                    swaps.push(Place {
                        line: function.line,
                        function: function.name.clone(),
                        finding: Finding::Swap {
                            names: [first.name.clone(), second.name.clone()],
                            written: written.clone(),
                            types: [one.named.to_owned(), two.named.to_owned()],
                        },
                    });
                }
            }
        }
        swaps
    }
}

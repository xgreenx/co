//! Contracts as text: which line declares a name, and what a change does where no function stands.

use crate::{
    change::{
        Change,
        Hunk,
        runs_nothing,
    },
    contracts::{
        is_contract,
        is_setting,
        is_test,
    },
};
use co_core::{
    pattern,
    regex::Regex,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::LazyLock,
};

/// A function, a modifier, or what is called without a name.
static FUNCTION: LazyLock<Regex> = pattern!(
    r"^\s*(?:(?:function|modifier)\s+([\w$]+)|(constructor|receive|fallback)\s*\()"
);
/// A variable with its type and what follows that.
static VARIABLE: LazyLock<Regex> = pattern!(
    r"^\s*(?:[\w$.]+|mapping\s*\(.*\))(?:\[\w*\])*(?:\s+(?:public|private|internal|constant|immutable|transient|override(?:\([^)]*\))?))*\s+([\w$]+)\s*(?:=|;)"
);
/// What stands beside the functions, with its name.
static BESIDE: LazyLock<Regex> = pattern!(
    r"^\s*(?:abstract\s+)?(contract|interface|library|struct|enum|event|error|using|type)\s+([\w$.]+)"
);
/// What a line of a submodule's change begins with.
const SUBMODULE: &str = "Subproject commit ";

/// The name that `line` declares.
pub(crate) fn defines(line: &str) -> Option<&str> {
    let function = FUNCTION.captures(line);
    let name = function.and_then(|found| found.get(1).or(found.get(2)));
    let name = name.or_else(|| VARIABLE.captures(line)?.get(1));
    Some(name?.as_str())
}

/// What a change does to contracts where no function and no variable stands, so that nothing is traced from it.
#[derive(Debug, Default)]
pub(crate) struct Outside {
    /// What stands there, by its word and its name, with the file and the line.
    beside: BTreeSet<(String, String)>,
    /// The settings and the libraries.
    around: BTreeSet<String>,
}

impl Outside {
    /// That of `change`, whose files have the `lines` at its head; `holds` says whether an item stands on a line there.
    pub(crate) fn of(
        change: &Change<'_>,
        lines: &BTreeMap<&str, Vec<&str>>,
        holds: impl Fn(&str, u32) -> bool,
    ) -> Outside {
        let mut outside = Outside::default();
        for (file, hunks) in &change.files {
            let moves = |hunk: &Hunk<'_>| {
                hunk.added.iter().any(|line| line.starts_with(SUBMODULE))
            };
            if is_setting(file) || hunks.parts.iter().any(moves) {
                outside.around.insert(file.escape_debug().to_string());
            }
            if !is_contract(file) || is_test(file) {
                continue;
            }
            let lines = lines.get(file).map_or(&[][..], Vec::as_slice);
            let text = |line: u32| lines.get(line.checked_sub(1)? as usize).copied();
            for hunk in &hunks.parts {
                let new = hunk.new.clone();
                let new = new
                    .filter(|line| text(*line).is_some_and(tells) && !holds(file, *line));
                // Lines that only go leave no line of theirs: what goes on around them holds them, or nothing does.
                let gone = hunk.new.is_empty()
                    && hunk.removed.iter().any(|line| tells(line))
                    && !holds(file, hunk.new.start.saturating_sub(1))
                    && !holds(file, hunk.new.start);
                let gone = gone.then_some(hunk.new.start);
                for line in new.chain(gone) {
                    let up = (1..=line).rev().filter_map(text);
                    let around = up.filter_map(|text| BESIDE.captures(text)).next();
                    let named = around.map_or("the file".to_owned(), |found| {
                        format!("`{} {}`", &found[1], &found[2])
                    });
                    outside
                        .beside
                        .insert((named, file.escape_debug().to_string()));
                }
            }
        }
        outside
    }

    /// It in a sentence each.
    pub(crate) fn sentences(&self) -> impl Iterator<Item = String> {
        let beside = self.beside.iter();
        let beside: Vec<String> = beside
            .map(|(named, file)| format!("{named} in {file}"))
            .collect();
        let around: Vec<String> =
            self.around.iter().map(|file| format!("`{file}`")).collect();
        let sentence = |of: Vec<String>, says: &str| {
            (!of.is_empty()).then(|| format!("{says}: {}.", of.join(", ")))
        };
        let beside = sentence(
            beside,
            "What uses these is not traced, since they stand in no function",
        );
        let around = sentence(
            around,
            "What the contracts are compiled with changes, which is not traced",
        );
        beside.into_iter().chain(around)
    }
}

/// Whether `line` says something that may change what the contracts do.
fn tells(line: &str) -> bool {
    let line = line.trim();
    !runs_nothing(line, true)
        && !line.starts_with("pragma ")
        && line.contains(|sign: char| !"{}()[];,".contains(sign))
}

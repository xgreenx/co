//! The code of a commit that macOS alone compiles, as rustfmt lays it out: another system answers nothing of it.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::LazyLock;

use co_core::{Sha, pattern};
use regex::Regex;

use super::Stays;
use super::git::Git;

/// What such code stands under, as git's search and this one's read it.
const MAC: &str = r#"target_os *= *"macos"|target_vendor *= *"apple""#;

/// The module or function that such a line stands over.
static MAC_ITEM: LazyLock<Regex> = pattern!(&format!(
    r"#\[cfg\([^\]]*(?:{MAC})[^\]]*\](?:\s*#\[[^\]]*\])*\s*(?:pub(?:\([a-z]+\))?\s+)?(?:async\s+)?(mod|fn)\s+(\w+)"
));
/// A line that starts an attribute, with what it asks.
static ASKS: LazyLock<Regex> = pattern!(r"^\s*#!?\[cfg\((.*)");
static NAMED: LazyLock<Regex> = pattern!(MAC);
/// A line of an attribute over several.
static ALONE: LazyLock<Regex> = pattern!(&format!(r"^\s*(?:{MAC}),?$"));
/// What stands before an item's name.
static ITEM: LazyLock<Regex> = pattern!(r"\b(?:fn|struct|enum|union|trait|type|const|static|mod|macro_rules!)\s+");
/// An item whose lines below belong to what it is, as a field or an argument does.
static OPEN_ITEM: LazyLock<Regex> = pattern!(r"^[^/]*\b(?:(?:struct|enum|union|use)\b.*\{|fn\b.*[(<])$");
static USE: LazyLock<Regex> = pattern!(r"^\s*(?:pub(?:\([^)]*\))?\s+)?use\b");
static FIELD: LazyLock<Regex> = pattern!(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(\w+):(?:[^:]|$)");
static WORDS: LazyLock<Regex> = pattern!(r"\w+");
/// The lines that a change takes out, and those it puts in.
static HUNK: LazyLock<Regex> = pattern!(r"(?m)^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@");

/// Words of the language, which each file has.
const OF_RUST: [&str; 15] = [
    "_", "as", "async", "const", "core", "crate", "extern", "fn", "mut", "pub", "self", "std", "super", "unsafe", "use",
];

/// What a file holds that macOS alone compiles.
#[derive(Debug, Default)]
struct Held {
    /// The names of its modules and functions.
    names: BTreeSet<String>,
    /// The numbers of its lines, from 1 on.
    lines: BTreeSet<usize>,
    /// The words on those lines.
    words: BTreeSet<String>,
    /// Whether it is a module for macOS as a whole.
    whole: bool,
}

/// The files of a commit with code that macOS alone compiles.
#[derive(Debug, Default)]
pub(crate) struct MacCode(BTreeMap<String, Held>);

/// The text of a file, by its lines.
struct Text<'t>(Vec<&'t str>);

impl MacCode {
    /// Those of `commit`.
    pub(crate) fn of(git: &Git<'_>, commit: &Sha) -> Result<MacCode, Stays> {
        let mut code = MacCode::default();
        let listed = git.or_none(&["grep", "-z", "-lE", MAC, commit.as_str(), "--", "*.rs"])?;
        for file in listed
            .split_terminator('\0')
            .filter_map(|line| line.split_once(':'))
            .map(|(_, file)| file)
        {
            let text = git.read(&["show", &format!("{commit}:{file}")])?;
            let rows = Text::of(&text);
            let lines = rows.for_mac();
            // Every system compiles what `cfg!` and `cfg_attr` stand before.
            if lines.is_empty() {
                continue;
            }
            let held = code.0.entry(file.to_owned()).or_default();
            held.words.extend(lines.iter().flat_map(|line| rows.words(*line)));
            held.lines.extend(lines);
            let mut modules = Vec::new();
            for item in MAC_ITEM.captures_iter(&text) {
                held.names.insert(item[2].to_owned());
                if &item[1] == "mod" {
                    modules.push(MacCode::below(file, &item[2]));
                }
            }
            for module in modules {
                let own = ["ls-tree", "-r", "-z", "--name-only", commit.as_str(), "--"];
                let places = [format!("{module}.rs"), format!("{module}/")];
                let words: Vec<&str> = own.into_iter().chain(places.iter().map(String::as_str)).collect();
                for own in git.names(&words)? {
                    code.0.entry(own).or_default().whole = true;
                }
            }
        }
        Ok(code)
    }

    /// Where the module `name` of `file` lies, without the end of a file's name.
    fn below(file: &str, name: &str) -> String {
        let path = Path::new(file);
        let of_folder = path
            .file_stem()
            .is_some_and(|stem| ["lib", "main", "mod"].iter().any(|own| stem == *own));
        let folder = match of_folder {
            true => path.parent().unwrap_or(Path::new("")).to_owned(),
            false => path.with_extension(""),
        };
        folder.join(name).to_string_lossy().into_owned()
    }

    /// Whether `name` picks a test that macOS alone runs: a test runs where the word stands anywhere in its path.
    pub(crate) fn runs(&self, name: &str) -> bool {
        let of_tests = |file: &str| file.split('/').any(|part| part == "tests");
        let tests = self
            .0
            .iter()
            .filter(|(file, _)| of_tests(file))
            .flat_map(|(_, held)| &held.names);
        let parts: Vec<&str> = name.split("::").filter(|part| !part.is_empty()).collect();
        tests
            .into_iter()
            .any(|test| parts.iter().any(|part| test.contains(part)))
    }

    /// The files in which `commit` changes such code since `main`, or what such code beside it names: what it takes out
    /// counts too.
    pub(crate) fn unbuilt(git: &Git<'_>, commit: &Sha) -> Result<BTreeSet<String>, Stays> {
        let base = git.sha(
            git.read(&["merge-base", "refs/remotes/origin/main", commit.as_str()])?
                .trim(),
        )?;
        let changed = git.names(&[
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            base.as_str(),
            commit.as_str(),
        ])?;
        let mut found = BTreeSet::new();
        for (at, new) in [(&base, false), (commit, true)] {
            for (file, held) in MacCode::of(git, at)?.0 {
                if found.contains(&file) || !changed.contains(&file) {
                    continue;
                }
                let lines = MacCode::changed_lines(git, [&base, commit], &file, new)?;
                let touches = held.whole || !held.lines.is_disjoint(&lines) || {
                    let text = git.read(&["show", &format!("{at}:{file}")])?;
                    !held.words.is_disjoint(&Text::of(&text).defined(&lines))
                };
                if touches {
                    found.insert(file);
                }
            }
        }
        Ok(found)
    }

    /// The numbers of the lines of `file` that the second of `commits` takes out of the first, or those it puts in.
    fn changed_lines(git: &Git<'_>, commits: [&Sha; 2], file: &str, new: bool) -> Result<BTreeSet<usize>, Stays> {
        let [base, commit] = commits.map(Sha::as_str);
        let hunks = git.read(&[
            "diff",
            "-U0",
            "--no-renames",
            "--no-color",
            "--no-ext-diff",
            base,
            commit,
            "--",
            file,
        ])?;
        let side = if new { [3, 4] } else { [1, 2] };
        let lines = HUNK.captures_iter(&hunks).flat_map(|hunk| {
            let [first, many] = side.map(|at| hunk.get(at).map_or(Some(1), |number| number.as_str().parse().ok()));
            let first: usize = first.unwrap_or_default();
            first..first + many.unwrap_or_default()
        });
        Ok(lines.collect())
    }
}

impl<'t> Text<'t> {
    fn of(text: &'t str) -> Text<'t> {
        Text(text.lines().collect())
    }

    /// The words of the line of this number.
    fn words(&self, line: usize) -> impl Iterator<Item = String> + use<'t> {
        let row = line
            .checked_sub(1)
            .and_then(|at| self.0.get(at))
            .copied()
            .unwrap_or_default();
        WORDS.find_iter(row).map(|word| word.as_str().to_owned())
    }

    /// How deep a line stands.
    fn depth(row: &str) -> usize {
        row.len() - row.trim_start().len()
    }

    fn starts(row: &str, with: &[&str]) -> bool {
        with.iter().any(|start| row.trim_start().starts_with(start))
    }

    /// Whether the line starts such code, but for what every other system compiles.
    fn starts_mac(row: &str) -> bool {
        let asks = ASKS
            .captures(row)
            .is_some_and(|asks| !asks[1].starts_with("not(") && NAMED.is_match(&asks[1]));
        asks || ALONE.is_match(row)
    }

    /// The numbers of the lines that macOS alone compiles: an item ends with the first line of its own depth that closes
    /// it.
    fn for_mac(&self) -> BTreeSet<usize> {
        let rows = &self.0;
        let mut found = BTreeSet::new();
        for at in (0..rows.len()).filter(|at| Text::starts_mac(rows[*at])) {
            // The line may stand inside an attribute of several.
            let attribute = (at.saturating_sub(5)..=at)
                .rev()
                .find(|back| Text::starts(rows[*back], &["#[", "#!["]));
            let start = attribute.unwrap_or(at);
            if Text::starts(rows[start], &["#!["]) {
                return (1..=rows.len()).collect();
            }
            let depth = Text::depth(rows[start]);
            let closes = |row: &str| {
                let ends = [";", ",", "}", "})", "}),"]
                    .iter()
                    .any(|end| row.trim_end().ends_with(end));
                ends && Text::depth(row) == depth && !Text::starts(row, &["#", "//", ")]"])
            };
            let end = (at..rows.len())
                .find(|end| closes(rows[*end]))
                .unwrap_or(rows.len() - 1);
            let item: RangeInclusive<usize> = start + 1..=end + 1;
            found.extend(item);
        }
        found
    }

    /// The names that the lines of these numbers define, import or change the shape of.
    fn defined(&self, lines: &BTreeSet<usize>) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        let numbered = lines.iter().filter_map(|line| line.checked_sub(1));
        for at in numbered.filter(|at| self.0.get(*at).is_some_and(|row| !row.trim().is_empty())) {
            names.extend(self.defined_at(at));
        }
        names.retain(|name| !OF_RUST.contains(&name.as_str()));
        names
    }

    fn defined_at(&self, at: usize) -> Vec<String> {
        let row = self.0[at];
        // The end of the arguments stands as deep as their item.
        let within = Text::depth(row) + usize::from(Text::starts(row, &[")", ">", "}"]));
        let outer = |row: &&&str| !row.trim().is_empty() && Text::depth(row) < within;
        let above = self.0[..at]
            .iter()
            .rev()
            .find(|row| outer(row) && !Text::starts(row, &["#", "//"]));
        let above = above.copied().filter(|above| OPEN_ITEM.is_match(above));
        let mut held: Vec<&str> = [row].into_iter().chain(above).collect();
        // An attribute, over one line or many, stands over its item.
        let own = Some(row).filter(|row| Text::starts(row, &["#["]));
        let opens = own.or_else(|| self.0[..=at].iter().rev().find(outer).copied());
        if let Some(opens) = opens.filter(|opens| Text::starts(opens, &["#["])) {
            let item = |row: &&&str| {
                let word = row
                    .trim_start()
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_');
                word && Text::depth(row) <= Text::depth(opens)
            };
            held.extend(self.0[at + 1..].iter().find(item));
        }
        let word_at = |row: &str, at: usize| {
            let named = WORDS.find_at(row, at).filter(|word| word.start() == at);
            named.map(|word| word.as_str().to_owned())
        };
        let items = held
            .iter()
            .flat_map(|row| ITEM.find_iter(row).filter_map(|item| word_at(row, item.end())));
        let mut names: Vec<String> = items.collect();
        if above.is_some_and(|above| !above.contains('(')) {
            names.extend(FIELD.captures(row).map(|field| field[1].to_owned()));
        }
        if held.iter().any(|row| USE.is_match(row)) {
            names.extend(self.words(at + 1));
        }
        names
    }
}

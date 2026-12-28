//! The code of a commit that macOS alone compiles, as rustfmt lays it out: another system answers nothing of it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    ops::RangeInclusive,
    path::Path,
    sync::{
        Arc,
        LazyLock,
        Mutex,
    },
};

use co_core::{
    Ancestry as _,
    Fork,
    GitDir,
    SANDBOX_TESTS,
    Sha,
    Whole as _,
    pattern,
};
use regex::Regex;

use super::{
    Stays,
    git::Git,
};
use crate::lanes::NamedTests;

/// What such code stands under, as git's search and this one's read it.
const MAC: &str = r#"target_os *= *"macos"|target_vendor *= *"apple""#;

/// The module or function that such a line stands over.
static MAC_ITEM: LazyLock<Regex> = pattern!(&format!(
    r"#\[cfg\([^\]]*(?:{MAC})[^\]]*\](?:\s*#\[[^\]]*\])*\s*(?:pub(?:\([a-z]+\))?\s+)?(?:async\s+)?(mod|fn)\s+(\w+)"
));
/// A test, with its name.
static TEST: LazyLock<Regex> =
    pattern!(r"#\[test\](?:\s*#\[[^\]]*\])*\s*(?:pub(?:\([a-z]+\))?\s+)?fn\s+(\w+)");
/// A line that starts an attribute, with what it asks.
static ASKS: LazyLock<Regex> = pattern!(r"^\s*#!?\[cfg\((.*)");
static NAMED: LazyLock<Regex> = pattern!(MAC);
/// A line of an attribute over several.
static ALONE: LazyLock<Regex> = pattern!(&format!(r"^\s*(?:{MAC}),?$"));
/// What stands before an item's name.
static ITEM: LazyLock<Regex> =
    pattern!(r"\b(?:fn|struct|enum|union|trait|type|const|static|mod|macro_rules!)\s+");
/// An item whose lines below belong to what it is, as a field or an argument does.
static OPEN_ITEM: LazyLock<Regex> =
    pattern!(r"^[^/]*\b(?:(?:struct|enum|union|use)\b.*\{|fn\b.*[(<])$");
static USE: LazyLock<Regex> = pattern!(r"^\s*(?:pub(?:\([^)]*\))?\s+)?use\b");
static FIELD: LazyLock<Regex> =
    pattern!(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(\w+):(?:[^:]|$)");
/// The name of a function.
static FUNCTION: LazyLock<Regex> = pattern!(r"\bfn\s+(\w+)");
static WORDS: LazyLock<Regex> = pattern!(r"\w+");
/// The lines that a change takes out, and those it puts in.
static HUNK: LazyLock<Regex> =
    pattern!(r"(?m)^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@");

/// The trees that were searched, by their id: a tree never changes.
static SEARCHED: Mutex<BTreeMap<Sha, Arc<MacCode>>> = Mutex::new(BTreeMap::new());

/// Words of the language, which each file has.
const OF_RUST: [&str; 15] = [
    "_", "as", "async", "const", "core", "crate", "extern", "fn", "mut", "pub", "self",
    "std", "super", "unsafe", "use",
];

/// What a file holds that macOS alone compiles.
#[derive(Debug, Default)]
struct Held {
    /// The names of its modules and functions; of a module for macOS as a whole, those of its tests.
    names: BTreeSet<String>,
    /// The numbers of its lines, from 1 on.
    lines: BTreeSet<usize>,
    /// The words on those lines.
    words: BTreeSet<String>,
    /// Whether it is a module for macOS as a whole.
    whole: bool,
    /// Its text; none of such a module that names nothing for macOS itself.
    text: String,
}

/// The files of a commit with code that macOS alone compiles.
#[derive(Debug, Default)]
pub(crate) struct MacCode(BTreeMap<String, Held>);

/// The text of a file, by its lines.
struct Text<'t>(Vec<&'t str>);

impl MacCode {
    /// Those of `commit`.
    pub(crate) fn of(git: &Git<'_>, commit: &Sha) -> Result<Arc<MacCode>, Stays> {
        let tree = git.tree_of(commit)?;
        if let Some(code) = SEARCHED.lock().whole().get(&tree) {
            return Ok(Arc::clone(code));
        }
        let code = Arc::new(MacCode::searched(git, &tree)?);
        SEARCHED.lock().whole().insert(tree, Arc::clone(&code));
        Ok(code)
    }

    /// The same, from the files of `tree`.
    fn searched(git: &Git<'_>, tree: &Sha) -> Result<MacCode, Stays> {
        let mut code = MacCode::default();
        let listed =
            git.or_none(&["grep", "-z", "-lE", MAC, tree.as_str(), "--", "*.rs"])?;
        let named: Vec<&str> = listed
            .split_terminator('\0')
            .filter_map(|line| line.split_once(':'))
            .map(|(_, file)| file)
            .collect();
        if named.is_empty() {
            return Ok(code);
        }
        let files = git.files(tree)?;
        let ids = named.iter().filter_map(|file| files.get(*file));
        let texts = git.held(ids.map(String::as_str))?;
        let mut whole = BTreeMap::new();
        for (file, text) in named.into_iter().zip(texts) {
            let text = String::from_utf8_lossy(&text).into_owned();
            let rows = Text::of(&text);
            let lines = rows.for_mac();
            let held = code.0.entry(file.to_owned()).or_default();
            held.words
                .extend(lines.iter().flat_map(|line| rows.words(*line)));
            held.lines.extend(lines);
            let mut modules = Vec::new();
            for item in MAC_ITEM.captures_iter(&text) {
                held.names.insert(item[2].to_owned());
                if &item[1] == "mod" {
                    modules.push(MacCode::below(file, &item[2]));
                }
            }
            held.text = text;
            for module in modules {
                let places = [format!("{module}.rs"), format!("{module}/")];
                let own = files
                    .iter()
                    .filter(|(own, _)| **own == places[0] || own.starts_with(&places[1]));
                whole.extend(own.map(|(own, id)| (own, id.as_str())));
            }
        }
        let texts = git.held(whole.values().copied())?;
        for (file, text) in whole.into_keys().zip(texts) {
            let text = String::from_utf8_lossy(&text);
            let held = code.0.entry(file.clone()).or_default();
            held.whole = true;
            let tests = TEST.captures_iter(&text);
            held.names.extend(tests.map(|test| test[1].to_owned()));
        }
        Ok(code)
    }

    /// The files that hold it.
    pub(crate) fn files(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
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

    /// Whether `name` picks a test that macOS alone runs, among those of the programs `suites`, or of all where it names
    /// none.
    pub(crate) fn runs(&self, suites: &[String], name: &str) -> bool {
        self.names(suites).any(|item| MacCode::picks(name, item))
    }

    /// The tests and modules for macOS alone that `tests` picks: every one of its programs where it names no test.
    pub(crate) fn picked(&self, tests: &NamedTests) -> BTreeSet<String> {
        let picks = |item: &&String| {
            let mut names = tests.names.iter();
            tests.names.is_empty() || names.any(|name| MacCode::picks(name, item))
        };
        self.names(&tests.suites).filter(picks).cloned().collect()
    }

    /// The tests and modules for macOS alone of the programs `suites`, or of all where it names none.
    fn names(&self, suites: &[String]) -> impl Iterator<Item = &String> {
        let files = self.0.iter();
        files
            .filter(|(file, _)| MacCode::of_suite(file, suites))
            .flat_map(|(_, held)| &held.names)
    }

    /// The tests among which `tests` picks and that other systems run too, each by its path as the test program names it,
    /// but for the modules inside a file. A crate counts where its folder has its name.
    pub(crate) fn elsewhere(
        &self,
        git: &Git<'_>,
        commit: &Sha,
        tests: &NamedTests,
    ) -> Result<Vec<String>, Stays> {
        let of_crate = |file: &str| {
            let folder = file.split("/tests/").next().unwrap_or_default();
            let folder = folder.rsplit('/').next().unwrap_or_default();
            tests.packages.is_empty() || tests.packages.iter().any(|name| name == folder)
        };
        let files = git.files(commit)?;
        let own: Vec<(&String, &String)> = files
            .iter()
            .filter(|(file, _)| {
                file.ends_with(".rs") && MacCode::of_suite(file, &tests.suites)
            })
            .filter(|(file, _)| of_crate(file))
            .filter(|(file, _)| !self.0.get(*file).is_some_and(|held| held.whole))
            .collect();
        let texts = git.held(own.iter().map(|(_, id)| id.as_str()))?;
        let mut found = Vec::new();
        for ((file, _), text) in own.into_iter().zip(texts) {
            let text = String::from_utf8_lossy(&text);
            let module = MacCode::module(file);
            let on_mac = self.0.get(file).map(|held| &held.lines);
            for test in TEST.captures_iter(&text) {
                let Some(name) = test.get(1) else { continue };
                let line = text[..name.start()].lines().count();
                if !on_mac.is_some_and(|lines| lines.contains(&line)) {
                    found.push(format!("{module}{}", name.as_str()));
                }
            }
        }
        Ok(found)
    }

    /// The module that `file` of a test program is, with `::` at its end; none for the program's first file.
    fn module(file: &str) -> String {
        let below = file.split('/').skip_while(|part| *part != "tests").skip(2);
        let parts = below.map(|part| part.strip_suffix(".rs").unwrap_or(part));
        parts
            .filter(|part| !["main", "mod"].contains(part))
            .map(|part| format!("{part}::"))
            .collect()
    }

    /// Whether `tests` picks a test that macOS alone runs, in `file`, which holds `text`.
    pub(crate) fn runs_in(&self, file: &str, text: &str, tests: &NamedTests) -> bool {
        let Some(held) = self.0.get(file) else {
            return false;
        };
        let lines = text.lines().enumerate();
        let functions = lines
            .filter(|(at, _)| held.whole || held.lines.contains(&(at + 1)))
            .filter_map(|(_, line)| Some(FUNCTION.captures(line)?.get(1)?.as_str()));
        let module = Path::new(file).file_stem().filter(|_| held.whole);
        let mut items = held
            .names
            .iter()
            .map(String::as_str)
            .chain(functions)
            .chain(module.and_then(OsStr::to_str));
        MacCode::of_suite(file, &tests.suites)
            && items.any(|item| tests.names.iter().any(|name| MacCode::picks(name, item)))
    }

    /// Whether `file` of a test program lies in its module [`SANDBOX_TESTS`], or is that.
    pub(crate) fn is_of_sandbox(file: &str) -> bool {
        MacCode::module(file)
            .split("::")
            .any(|module| module == SANDBOX_TESTS)
    }

    /// Whether `file` belongs to one of the test programs `suites`, or to any where there are none.
    fn of_suite(file: &str, suites: &[String]) -> bool {
        let program = file.split('/').skip_while(|part| *part != "tests").nth(1);
        let program =
            program.map(|program| program.strip_suffix(".rs").unwrap_or(program));
        program.is_some_and(|program| {
            suites.is_empty() || suites.iter().any(|suite| suite == program)
        })
    }

    /// Whether the test or module `item` may lie on a path that holds `name`: between two `::` stands a whole name of it, and
    /// at its ends a part of one.
    fn picks(name: &str, item: &str) -> bool {
        let parts: Vec<&str> = name.split("::").collect();
        let last = parts.len() - 1;
        let mut parts = parts
            .into_iter()
            .enumerate()
            .filter(|(_, part)| !part.is_empty());
        parts.any(|(at, part)| match (at == 0, at == last) {
            (true, true) => item.contains(part),
            (true, false) => item.ends_with(part),
            (false, true) => item.starts_with(part),
            (false, false) => item == part,
        })
    }

    /// The files in which `commit` changes such code since origin's default branch, or what such code beside it names: what
    /// it takes out counts too.
    pub(crate) fn unbuilt(
        git: &Git<'_>,
        commit: &Sha,
    ) -> Result<BTreeSet<String>, Stays> {
        let main = GitDir::of(git.clone).and_then(|clone| clone.origin_main());
        let main = main.ok_or_else(|| {
            Stays::here(
                "its clone does not know origin's default branch, which `git remote set-head origin -a` asks for",
            )
        })?;
        let main = main.in_clone();
        let base = match git.fork(&main, commit.as_str()).map_err(Stays::unread)? {
            Fork::At(base) => Git::id(&base)?,
            Fork::Apart => {
                return Err(Stays::here(format!("{commit} and {main} share no commit")));
            }
            Fork::NotHere => {
                return Err(Stays::here(format!("{commit} or {main} is not here")));
            }
        };
        let changed = git.names(&[
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            base.as_str(),
            commit.as_str(),
        ])?;
        let before = MacCode::of(git, &base)?;
        let now = MacCode::of(git, commit)?;
        let held = before.0.keys().chain(now.0.keys());
        let asked: BTreeSet<&str> = held
            .filter(|file| changed.contains(*file))
            .map(String::as_str)
            .collect();
        if asked.is_empty() {
            return Ok(BTreeSet::new());
        }
        let words = [
            "diff",
            "-U0",
            "--no-renames",
            "--no-color",
            "--no-ext-diff",
            "--no-prefix",
            base.as_str(),
            commit.as_str(),
            "--",
        ];
        let words: Vec<&str> = words.into_iter().chain(asked.iter().copied()).collect();
        let diff = git.read(&words)?;
        let hunks = MacCode::hunks(&diff);
        // What the change takes out stands on the lines before it, what it puts in on those now.
        let touches = |code: &MacCode, file: &str, side: [usize; 2]| {
            let Some(held) = code.0.get(file) else {
                return false;
            };
            // A file whose lines the change does not tell, as one of an odd name, counts as changed.
            let Some(hunks) = hunks.get(file) else {
                return true;
            };
            let lines = MacCode::changed_lines(hunks, side);
            held.whole
                || !held.lines.is_disjoint(&lines)
                || !held
                    .words
                    .is_disjoint(&Text::of(&held.text).defined(&lines))
        };
        let found = asked
            .into_iter()
            .filter(|file| touches(&before, file, [1, 2]) || touches(&now, file, [3, 4]));
        Ok(found.map(str::to_owned).collect())
    }

    /// The part of `diff` on each file, by its path.
    fn hunks(diff: &str) -> BTreeMap<&str, &str> {
        let parts = diff.split("\ndiff --git ").filter_map(|part| {
            let head = part.lines().take_while(|line| !line.starts_with("@@"));
            let mut names = head.filter_map(|line| {
                line.strip_prefix("--- ")
                    .or_else(|| line.strip_prefix("+++ "))
            });
            let name = names.find(|name| *name != "/dev/null")?;
            // A tab stands behind a name with a space.
            Some((name.trim_end_matches('\t'), part))
        });
        parts.collect()
    }

    /// The numbers of the lines on one `side` of `hunks`.
    fn changed_lines(hunks: &str, side: [usize; 2]) -> BTreeSet<usize> {
        let lines = HUNK.captures_iter(hunks).flat_map(|hunk| {
            let [first, many] = side.map(|at| {
                hunk.get(at)
                    .map_or(Some(1), |number| number.as_str().parse().ok())
            });
            let first: usize = first.unwrap_or_default();
            first..first + many.unwrap_or_default()
        });
        lines.collect()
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
                ends && Text::depth(row) == depth
                    && !Text::starts(row, &["#", "//", ")]"])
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
        for at in numbered
            .filter(|at| self.0.get(*at).is_some_and(|row| !row.trim().is_empty()))
        {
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
        let items = held.iter().flat_map(|row| {
            ITEM.find_iter(row)
                .filter_map(|item| word_at(row, item.end()))
        });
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

//! Which code serves tests alone: files beside the program's own, and what an attribute marks inside one.

use crate::{
    lines::indent,
    rules::Rules,
    texts::Texts,
};
use co_core::{
    Globs,
    SolidityPath as _,
    TestPath as _,
    pattern,
    regex::Regex,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    ops::RangeInclusive,
    sync::LazyLock,
};

/// The attributes of a test and of what is compiled for tests alone.
static ATTRIBUTE: LazyLock<Regex> =
    pattern!(r"^\s*#\[(?:cfg\((?:all\()?test\b|(?:\w+::)*test\b|rstest\b|test_case\b)");
/// A module that stands in a file of its own.
static MODULE: LazyLock<Regex> = pattern!(r"^\s*(?:pub(?:\([^)]*\))? )?mod (\w+);");

/// Which files are tests by their place. Of what cargo compiled its own kinds of targets tell that.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TestFiles {
    /// What the project's settings name beside those that every project calls so.
    more: Globs,
}

impl TestFiles {
    /// Those of a project with the settings `rules`.
    pub(crate) fn of(rules: &Rules) -> TestFiles {
        TestFiles {
            more: rules.tests.files.clone(),
        }
    }

    /// Whether `file` is one, or stands beside them.
    pub(crate) fn hold(&self, file: &str) -> bool {
        // Cargo's own folders for them in a package.
        let is_of_cargo = |part: &str| matches!(part, "benches" | "examples" | "tests");
        self.more.holds(file)
            || match file.rsplit_once('.') {
                Some((_, "sol")) => file.is_beside_deployed(),
                Some((_, "rs")) => file.split('/').any(is_of_cargo),
                _ => file.is_test(),
            }
    }
}

/// The code of a commit that serves tests alone.
#[derive(Debug)]
pub(crate) struct TestCode<'t> {
    /// The files that are tests by their place.
    files: &'t TestFiles,
    /// The files of the modules that are compiled for tests alone, without their ending.
    pub(crate) modules: BTreeSet<String>,
    /// The lines of each other file that a test's attribute marks.
    lines: HashMap<&'t str, Vec<RangeInclusive<u32>>>,
}

impl<'t> TestCode<'t> {
    /// That of `texts`, where `files` are tests by their place.
    pub(crate) fn of(texts: &'t Texts, files: &'t TestFiles) -> TestCode<'t> {
        let mut code = TestCode {
            files,
            modules: BTreeSet::new(),
            lines: HashMap::new(),
        };
        for (file, text) in texts {
            let lines: Vec<&str> = text.lines().collect();
            let marked = (0..)
                .zip(&lines)
                .filter(|(_, line)| ATTRIBUTE.is_match(line));
            for (at, _) in marked {
                code.mark(file, &lines, at);
            }
        }
        code
    }

    /// Takes in what the attribute on the line `at` of `file` marks.
    fn mark(&mut self, file: &'t str, lines: &[&str], at: usize) {
        let item = lines.iter().enumerate().skip(at).find(|(_, line)| {
            let line = line.trim_start();
            !line.starts_with("#[") && !line.starts_with("//")
        });
        let Some((item, head)) = item else { return };
        if let Some(module) = MODULE.captures(head).and_then(|found| found.get(1)) {
            self.modules
                .insert(format!("{}/{}", folder(file), module.as_str()));
            return;
        }
        let whole = head.trim_end().ends_with([';', '}']);
        let more = lines.iter().skip(item + 1).position(|line| {
            let closes =
                line.trim_start().starts_with('}') || line.trim_end().ends_with(';');
            closes && indent(line) <= indent(head)
        });
        let last = if whole {
            item
        } else {
            item + 1 + more.unwrap_or(lines.len())
        };
        if let (Ok(first), Ok(last)) = (u32::try_from(at + 1), u32::try_from(last + 1)) {
            self.lines.entry(file).or_default().push(first..=last);
        }
    }

    /// Whether the line `line` of `file` serves tests alone.
    pub(crate) fn holds(&self, file: &str, line: u32) -> bool {
        let marked = self.lines.get(file);
        self.is_file(file)
            || marked
                .is_some_and(|marked| marked.iter().any(|lines| lines.contains(&line)))
    }

    /// Whether all of `file` does.
    pub(crate) fn is_file(&self, file: &str) -> bool {
        self.files.hold(file)
            || self.modules.iter().any(|module| {
                let rest = file.strip_prefix(module.as_str());
                rest.is_some_and(|rest| rest == ".rs" || rest.starts_with('/'))
            })
    }
}

/// The folder in which the modules of `file` stand.
fn folder(file: &str) -> &str {
    let (around, name) = file.rsplit_once('/').unwrap_or(("", file));
    match name {
        "lib.rs" | "main.rs" | "mod.rs" => around,
        _ => file.trim_end_matches(".rs"),
    }
}

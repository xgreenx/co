//! Company lessons per role: `knowledge/roles/<role>.md` and `all.md`, curated from task lessons.
//!
//! Each lesson is one bullet, `- **Lead.** body. Evidence: <link or task id>[, …], <YYYY-MM-DD>.`, saying how to work.
//! They load after the owner's text in every agent's prompt and rank below it, so the check refuses a lesson that
//! restates or contradicts one of those rules, a duplicate, a credential, or a role past its word budget.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::LazyLock;

use co_core::company::OWNER;
use co_core::{Approvals, PyLines};
use co_ledger::lessons::Lesson as Row;
use indexmap::IndexMap;
use regex::Regex;
use thiserror::Error;

use super::catalog::Catalog;
use super::personality::{PersonalityError, git};
use super::templates::{Part, Templates};
use crate::knowledge::{FileText, KnowledgeError, Outside, OutsideError, Sentence, Words};

/// The role files' folder, in the checkout.
pub const FOLDER: &str = "knowledge/roles";
/// The line that opens the lessons in a role's prompt; they run to its end.
pub const LESSONS_HEADING: &str = "## Company lessons";
/// The lessons every role loads.
pub const ALL: &str = "all";
/// A role's own file and `all.md` together; past it the curation PR merges or retires before adding.
const WORDS: usize = 1500;
/// How many existing lessons and rules a candidate is shown beside.
const NEAREST: usize = 3;
static LESSON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^- \*\*(?P<lead>[^*]+)\*\* (?P<body>.+?) Evidence: (?P<evidence>(?:(?:https://\S+|T-\d{4,}), )+)(?P<date>\d{4}-\d{2}-\d{2})\.$",
    )
    .expect("a valid pattern")
});

/// One curated lesson of a role file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lesson {
    file: String,
    line: usize,
    /// Its bold lead.
    pub lead: String,
    /// What follows the lead, up to its evidence.
    pub body: String,
    /// The line as written.
    pub source: String,
}

/// A role file's bullets: its lessons, and each bullet without a lesson's shape, both in file order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bullets {
    /// The lessons.
    pub lessons: Vec<Lesson>,
    /// The bullets that are no lesson.
    pub misshapen: Vec<Misshapen>,
}

/// A bullet of a role file without a lesson's shape.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{file}:{line}: not a lesson: `- **Lead.** body. Evidence: <link or task id>, <YYYY-MM-DD>.`")]
pub struct Misshapen {
    /// The role file, by its path in the checkout.
    pub file: String,
    /// Its line, from 1.
    pub line: usize,
}

impl Bullets {
    /// The bullets of the role file `file`.
    pub fn of(file: FileText<'_>) -> Bullets {
        let mut bullets = Bullets::default();
        for (n, line) in file.text.py_lines().into_iter().enumerate() {
            if !line.starts_with("- ") {
                continue;
            }
            match LESSON.captures(line) {
                Some(m) => bullets.lessons.push(Lesson {
                    file: file.path.to_owned(),
                    line: n + 1,
                    lead: m["lead"].trim().to_owned(),
                    body: m["body"].trim().to_owned(),
                    source: line.to_owned(),
                }),
                None => bullets.misshapen.push(Misshapen {
                    file: file.path.to_owned(),
                    line: n + 1,
                }),
            }
        }
        bullets
    }
}

impl Lesson {
    /// Its lead and body.
    pub fn text(&self) -> String {
        format!("{} {}", self.lead, self.body)
    }

    fn words(&self) -> Words {
        Words::of(&self.text())
    }

    /// How many words its line holds, toward the role's budget.
    fn size(&self) -> usize {
        self.source.split_whitespace().count()
    }

    fn at(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }
}

/// The role files of a checkout.
#[derive(Clone, Copy, Debug)]
pub struct Lessons<'r>(pub &'r Path);

impl Lessons<'_> {
    /// A role file from the working tree, empty when the role has none yet.
    pub fn read(&self, name: &str) -> Result<String, PersonalityError> {
        let path = self.0.join(FOLDER).join(format!("{name}.md"));
        match fs::read_to_string(&path) {
            Ok(text) => Ok(text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(PersonalityError::io(&path)(e)),
        }
    }

    fn parsed(&self, name: &str) -> Result<Vec<Lesson>, PersonalityError> {
        let text = self.read(name)?;
        let path = format!("{FOLDER}/{name}.md");
        Ok(Bullets::of(FileText {
            path: &path,
            text: &text,
        })
        .lessons)
    }

    /// The lessons part of a role's prompt: every role's, then its own; empty when there are none.
    pub fn section(&self, catalog: &Catalog, key: &str) -> Result<String, PersonalityError> {
        let role = catalog.role(key).map_err(|e| PersonalityError::Pin(e.to_string()))?;
        let mut parts = Vec::new();
        for (name, title) in [(ALL, "Every role"), (key, role.title.as_str())] {
            let lessons = self.parsed(name)?;
            if !lessons.is_empty() {
                let lines: Vec<&str> = lessons.iter().map(|l| l.source.as_str()).collect();
                parts.push(format!("### {title}\n\n{}\n", lines.join("\n")));
            }
        }
        if parts.is_empty() {
            return Ok(String::new());
        }
        let above = match role.brief.is_empty() {
            true => format!("the gate, your brief and {OWNER}'s text"),
            false => "the gate and your brief".to_owned(),
        };
        let values = [("above", above.as_str()), ("lessons", &parts.join("\n"))];
        Templates::under(self.0).part(Part::LESSONS, &values)
    }

    /// Why the role files may not load: shape, unknown file, word budget, duplicate, credential, the owner's rules.
    pub fn check(
        &self,
        catalog: &Catalog,
        approvals: &Approvals,
        rules: &[Sentence],
    ) -> Result<Vec<String>, PersonalityError> {
        let folder = self.0.join(FOLDER);
        if !folder.is_dir() {
            return Ok(Vec::new());
        }
        let mut problems = Vec::new();
        let roles: Vec<&str> = catalog.roles.keys().map(String::as_str).collect();
        let mut paths: Vec<_> = fs::read_dir(&folder)
            .map_err(PersonalityError::io(&folder))?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<Result<_, _>>()
            .map_err(PersonalityError::io(&folder))?;
        paths.sort();
        let mut files: IndexMap<String, Vec<Lesson>> = IndexMap::new();
        for path in paths {
            let file = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = format!("{FOLDER}/{file}");
            let stem = file.strip_suffix(".md");
            let plain = fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file());
            let Some(stem) = stem.filter(|s| plain && (*s == ALL || roles.contains(s))) else {
                problems.push(format!(
                    "{name}: not a role file; role files are `all.md` and `<role>.md` for {}",
                    roles.join(", ")
                ));
                continue;
            };
            let text = fs::read_to_string(&path).map_err(PersonalityError::io(&path))?;
            if let Some(found) = approvals.secret(&text) {
                problems.push(format!("{name}: holds a credential ({found})"));
            }
            let bullets = Bullets::of(FileText {
                path: &name,
                text: &text,
            });
            problems.extend(bullets.misshapen.iter().map(ToString::to_string));
            files.insert(stem.to_owned(), bullets.lessons);
        }
        let every = files.get(ALL).map(Vec::as_slice).unwrap_or_default();
        problems.extend(duplicates(every, None));
        for key in &roles {
            let own = files.get(*key).map(Vec::as_slice).unwrap_or_default();
            let size: usize = every.iter().chain(own).map(Lesson::size).sum();
            if size > WORDS {
                problems.push(format!(
                    "{FOLDER}/{key}.md with all.md: {size} words, over {WORDS}; merge or retire before adding"
                ));
            }
            problems.extend(duplicates(own, None));
            problems.extend(duplicates(every, Some(own)));
        }
        for lesson in files.values().flatten() {
            problems.extend(
                conflicts(&lesson.words(), rules)
                    .into_iter()
                    .map(|(verb, s)| format!("{}: {verb} {}: {}", lesson.at(), s.source, s.text)),
            );
        }
        Ok(problems)
    }

    /// Each lesson a task's members wrote, by its row number, with its nearest lessons and rules and any conflict,
    /// for curation.
    pub fn candidates(&self, catalog: &Catalog, rows: &[Row], rules: &[Sentence]) -> Result<String, PersonalityError> {
        let mut out = Vec::new();
        for (n, row) in rows.iter().enumerate() {
            let curator = row.curator.to_lowercase();
            if row.none() || curator.starts_with("accepted") || curator.starts_with("rejected") {
                continue;
            }
            let words = Words::of(&row.lesson);
            let mut existing = self.parsed(ALL)?;
            if catalog.roles.contains_key(&row.role) {
                existing.extend(self.parsed(&row.role)?);
            }
            out.push(format!("{} {} {}: {}", n + 1, row.role, row.member, row.lesson));
            out.extend(
                conflicts(&words, rules)
                    .into_iter()
                    .map(|(verb, s)| format!("  {verb} {}: {}", s.source, s.text)),
            );
            for (score, near) in nearest(&words, existing.iter(), |l| l.words()) {
                let verb = if words.same(&near.words()) {
                    "duplicates"
                } else {
                    "near"
                };
                out.push(format!("  {verb} {} ({score:.2}): {}", near.at(), near.lead));
            }
            for (score, s) in nearest(&words, rules.iter(), |s| s.words.clone()) {
                out.push(format!("  {} ({score:.2}): {}", s.source, s.text));
            }
        }
        Ok(out.iter().map(|line| format!("{line}\n")).collect())
    }

    /// Lessons added and retired since a date, by role, from the git history of `knowledge/roles/`.
    pub fn digest(&self, since: &str) -> Result<String, PersonalityError> {
        let root = Some(self.0);
        let log = git(
            &[
                "log",
                &format!("--since={since}"),
                "--reverse",
                "--format=%H %cs %s",
                "--",
                FOLDER,
            ],
            root,
            None,
        )?;
        let log = String::from_utf8_lossy(&log).into_owned();
        let mut changes: IndexMap<String, Vec<String>> = IndexMap::new();
        for entry in log.py_lines() {
            let mut fields = entry.splitn(3, ' ');
            let (Some(commit), Some(day), subject) = (fields.next(), fields.next(), fields.next().unwrap_or("")) else {
                continue;
            };
            let short = commit.get(..7).unwrap_or(commit);
            let changed = git(
                &[
                    "diff-tree",
                    "--root",
                    "--no-commit-id",
                    "-r",
                    "--name-only",
                    commit,
                    "--",
                    FOLDER,
                ],
                root,
                None,
            )?;
            for path in String::from_utf8_lossy(&changed).py_lines() {
                let before = self.at(&format!("{commit}^"), path);
                let after = self.at(commit, path);
                let line =
                    |sign: char, l: &Lesson| format!("  {sign} {day} {short} {} {}  ({subject})", l.lead, l.body);
                let role = Path::new(path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let lines = changes.entry(role).or_default();
                lines.extend(
                    after
                        .values()
                        .filter(|l| !before.contains_key(&l.text()))
                        .map(|l| line('+', l)),
                );
                lines.extend(
                    before
                        .values()
                        .filter(|l| !after.contains_key(&l.text()))
                        .map(|l| line('-', l)),
                );
            }
        }
        if changes.is_empty() {
            return Ok(format!("No lesson changed since {since}.\n"));
        }
        let roles: String = changes
            .iter()
            .map(|(role, lines)| format!("\n{role}\n{}\n", lines.join("\n")))
            .collect();
        Ok(format!("Lessons since {since}\n{roles}"))
    }

    /// The lessons of `path` at `rev` by their text; none where the file is missing there.
    fn at(&self, rev: &str, path: &str) -> IndexMap<String, Lesson> {
        let text = git(&["show", &format!("{rev}:{path}")], Some(self.0), None)
            .map(|out| String::from_utf8_lossy(&out).into_owned())
            .unwrap_or_default();
        Bullets::of(FileText { path, text: &text })
            .lessons
            .into_iter()
            .map(|l| (l.text(), l))
            .collect()
    }
}

/// The owner's rules from the rule files `globs` name, sentence by sentence; a glob naming no file refuses, since the
/// check would pass without them.
pub fn rules(globs: &[String]) -> Result<Vec<Sentence>, KnowledgeError> {
    if let Some(glob) = Outside::unmatched(globs)? {
        return Err(OutsideError::NoRules(glob.clone()).into());
    }
    Ok(Outside::load(globs, &[])?.sentences(&IndexMap::new()))
}

/// Lessons of `second` that say what one of `first` says; within one list (`second` none), each pair once.
fn duplicates(first: &[Lesson], second: Option<&[Lesson]>) -> Vec<String> {
    let mut found = Vec::new();
    for (i, a) in first.iter().enumerate() {
        let others = match second {
            Some(second) => second,
            None => &first[i + 1..],
        };
        found.extend(
            others
                .iter()
                .filter(|b| a.words().same(&b.words()))
                .map(|b| format!("{}: duplicates {}", b.at(), a.at())),
        );
    }
    found
}

/// The owner's rules a lesson restates, or that share its subject with the opposite negation.
fn conflicts<'g>(words: &Words, rules: &'g [Sentence]) -> Vec<(&'static str, &'g Sentence)> {
    rules
        .iter()
        .filter_map(|s| {
            if words.restates(&s.words) {
                Some(("restates", s))
            } else if words.related(&s.words) && words.negated() != s.words.negated() {
                Some(("contradicts", s))
            } else {
                None
            }
        })
        .collect()
}

/// The `NEAREST` of `items` closest to `words`, closest first, ties in their order.
fn nearest<'i, T>(words: &Words, items: impl Iterator<Item = &'i T>, of: impl Fn(&T) -> Words) -> Vec<(f64, &'i T)> {
    let content = words.content();
    let mut scored: Vec<(f64, &T)> = items.map(|item| (content.jaccard(&of(item).content()), item)).collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.truncate(NEAREST);
    scored
}

//! The lints that a change is read by, and `lints.toml`, which says what each of them does.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    Build,
    ConfigError,
    Globs,
    Refuses,
    Repo,
};
use serde::Deserialize;
use thiserror::Error;

use crate::{
    change::Edited,
    find::{
        Find,
        Found,
        LintName,
    },
    script::Script,
    tree::Tree,
    words::Tongue,
};

/// The settings' name in the build folder.
const LINTS: &str = "lints.toml";
/// The lint for code that nobody uses: it has to know where a repository's programs start.
const UNUSED_CODE: &str = "unused-code";
/// The lint for a setter that changes what a check read before something was stored under it.
pub(crate) const LOOSENED_CHECK: &str = "loosened-check";
/// The lint for the classic holes of a contract.
pub(crate) const CONTRACT_HOLE: &str = "contract-hole";
/// The lint for a check of a contract that no test misses.
pub(crate) const UNTESTED_GUARD: &str = "untested-guard";

/// A lint: what it is called, what the author of a change is asked at each place it finds, and how it finds them.
#[derive(Debug)]
pub struct Lint {
    /// Its name, in the settings and in an answer.
    pub name: &'static str,
    /// The question, where the settings give no other words.
    pub question: &'static str,
    /// What it does where the settings don't say.
    pub starts: LintMode,
    /// How the names of the files end whose text it reads.
    pub reads: &'static [&'static str],
    /// Whether it asks about Rust, which our clippy reads as it compiles.
    pub in_rust: bool,
    /// How it finds places.
    pub finds: Finds,
}

/// How a lint finds the places that a change adds. What stood before the change is no find.
#[derive(Clone, Copy, Debug)]
pub enum Finds {
    /// In one file at a time, in the process that parses it; else why the file does not read.
    InFile(fn(&Edited<'_>) -> Result<Vec<Find>, String>),
    /// Over the whole repository at the head: a change is compared with what it does not touch.
    InTree(fn(&Tree<'_>) -> Vec<(String, Find)>),
    /// Over the whole change, by whoever holds what it needs beside the files' texts.
    InChange,
}

/// What a lint does with what it finds.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum LintMode {
    /// Nothing.
    Off,
    /// The author of the change is asked, and nothing waits for the answer.
    #[default]
    Told,
    /// An approve waits for the author's answers and for a reviewer's judgement of them.
    Ask,
    /// The author is asked, and the request stays a draft as long as a find is there.
    Refuse,
}

impl Lint {
    /// What a change adds or leaves behind without a caller outside tests. Whoever holds an index of who calls whom finds it.
    pub const NO_CALLER: Lint = Lint {
        name: "no-caller",
        question: "Who calls it? Else take it out.",
        starts: LintMode::Told,
        reads: &[],
        in_rust: true,
        finds: Finds::InChange,
    };
    /// Every lint.
    pub const ALL: &[Lint] = &[
        Lint {
            name: "free-function",
            question: "Why is this no method of its first parameter's type?",
            starts: LintMode::Refuse,
            reads: &[],
            in_rust: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "branches-on-one-value",
            question: "Would a table or a `switch` say it once, with all its cases at one look?",
            starts: LintMode::Told,
            reads: Script::READS,
            in_rust: false,
            finds: Finds::InFile(Script::chains_added),
        },
        Lint {
            name: "value-written-twice",
            question: "Which one goes, or why may they differ?",
            starts: LintMode::Told,
            reads: Script::READS,
            in_rust: false,
            finds: Finds::InTree(|tree| {
                let [project, before] = tree.projects();
                project.new_doubles(before)
            }),
        },
        Lint {
            name: UNUSED_CODE,
            question: "Who uses it? Else take it out.",
            starts: LintMode::Told,
            reads: Script::READS,
            in_rust: false,
            finds: Finds::InTree(|tree| {
                let unused = tree.entries.map(|entries| {
                    let [project, before] = tree.projects();
                    project.newly_unused(before, entries)
                });
                unused.unwrap_or_default()
            }),
        },
        Lint {
            name: "copied-block",
            question: "Which one goes?",
            starts: LintMode::Told,
            reads: Tongue::ENDINGS,
            in_rust: true,
            finds: Finds::InTree(|tree| tree.copied()),
        },
        Lint {
            name: "growing-function",
            question: "Which part of it can stand alone?",
            starts: LintMode::Told,
            reads: Script::READS,
            in_rust: false,
            finds: Finds::InFile(|file| file.growth().map_err(|why| why.to_string())),
        },
        Lint {
            name: "untested-solidity",
            question: "Which test sees it?",
            starts: LintMode::Told,
            reads: &[".sol"],
            in_rust: false,
            finds: Finds::InTree(|tree| tree.untested()),
        },
        Lint {
            name: "nested-deep",
            question: "Can the inner part be a function of its own, or an early return take a level away?",
            starts: LintMode::Told,
            reads: &[],
            in_rust: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "nested-too-deep",
            question: "Which part becomes a function of its own?",
            starts: LintMode::Told,
            reads: &[],
            in_rust: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "stored-form",
            question: "Does this read what the version before wrote, and that version what this one writes?",
            starts: LintMode::Told,
            reads: &[],
            in_rust: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "ask-in-loop",
            question: "Can one ask give all, or can they run side by side?",
            starts: LintMode::Told,
            reads: &[],
            in_rust: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "program-start",
            question: "Two programs that start at once on macOS can hold each other's pipes. Does this one wait its turn?",
            starts: LintMode::Off,
            reads: &[],
            in_rust: true,
            finds: Finds::InChange,
        },
        Lint {
            name: LOOSENED_CHECK,
            question: "This setter changes what that check read. Does the check still hold, and where?",
            starts: LintMode::Told,
            reads: &[".sol"],
            in_rust: false,
            finds: Finds::InChange,
        },
        Lint {
            name: CONTRACT_HOLE,
            question: "What keeps somebody from using this against the contract or its users?",
            starts: LintMode::Told,
            reads: &[".sol"],
            in_rust: false,
            finds: Finds::InChange,
        },
        Lint {
            name: UNTESTED_GUARD,
            question: "Without this guard every test passes. Which test do you add, or why can the guard go?",
            starts: LintMode::Told,
            reads: &[".sol"],
            in_rust: false,
            finds: Finds::InChange,
        },
        Lint::NO_CALLER,
    ];

    /// The lint called `name`; none where there is none, as of a later version.
    fn called(name: &str) -> Option<&'static Lint> {
        Lint::ALL.iter().find(|lint| lint.name == name)
    }

    /// The names of those of `lints` that read one of `files`, joined.
    pub fn over<'f>(
        lints: &[&Lint],
        files: impl Iterator<Item = &'f str> + Clone,
    ) -> Option<String> {
        let reads = |lint: &&&Lint| files.clone().any(|file| lint.reads(file));
        let names: Vec<&str> = lints.iter().filter(reads).map(|lint| lint.name).collect();
        (!names.is_empty()).then(|| names.join(", "))
    }

    /// What the lint called `name` finds in `tree`, where it is one over a whole repository.
    pub(crate) fn in_tree(name: &LintName, tree: &Tree<'_>) -> Vec<Found> {
        let Some(Finds::InTree(finds)) =
            Lint::called(name.as_str()).map(|lint| lint.finds)
        else {
            return Vec::new();
        };
        let finds = finds(tree).into_iter().map(|(file, find)| Found {
            lint: name.clone(),
            file,
            find,
        });
        finds.collect()
    }

    /// Whether `path` is one of Rust.
    pub fn is_rust(path: &str) -> bool {
        path.ends_with(".rs")
    }

    /// Whether it reads the text of the file at `path`.
    fn reads_text(&self, path: &str) -> bool {
        self.reads.iter().any(|end| path.ends_with(end))
    }

    /// Whether it asks about the file at `path`.
    pub fn reads(&self, path: &str) -> bool {
        self.in_rust && Lint::is_rust(path) || self.reads_text(path)
    }

    /// What those of `lints` that read one file at a time find in `file`, and the first word of one that can't read it.
    pub fn in_file<'l>(
        lints: impl Iterator<Item = &'l Lint>,
        file: &Edited<'_>,
    ) -> (Vec<Found>, Option<String>) {
        let mut found = Vec::new();
        let mut unread = None;
        for lint in lints.filter(|lint| lint.reads_text(file.path)) {
            let Finds::InFile(finds) = lint.finds else {
                continue;
            };
            match finds(file) {
                Ok(finds) => found.extend(finds.into_iter().map(|find| Found {
                    lint: LintName::fixed(lint.name),
                    file: file.path.to_owned(),
                    find,
                })),
                Err(why) => drop(unread.get_or_insert(why)),
            }
        }
        (found, unread)
    }
}

/// `lints.toml`: what each lint does in a company.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    /// Whether the authors of changes are asked. Where they are not, those lints alone run that refuse from the start.
    #[serde(default = "Settings::asked")]
    asked: bool,
    /// By the lint's name. One that is not named does what it starts with.
    #[serde(default)]
    lint: BTreeMap<LintName, OfLint>,
    /// By the version of solc, the sha256 of each file that may be it, in hex: one for each kind of machine.
    #[serde(default)]
    solc: BTreeMap<String, Vec<String>>,
}

impl Settings {
    fn asked() -> bool {
        true
    }
}

/// What the settings say of one lint.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OfLint {
    /// What it does; none for what it starts with.
    mode: Option<LintMode>,
    /// The words of its question; none for its own.
    question: Option<String>,
    /// For the lint of unused code: by repository, the files where its programs start, its tests and settings among them.
    #[serde(default)]
    entries: BTreeMap<Repo, Globs>,
}

/// What runs over a repository.
#[derive(Clone, Debug, Default)]
pub struct OverTree {
    /// The lints.
    pub lints: BTreeSet<LintName>,
    /// The files where its programs start; none where the settings name none.
    pub entries: Option<Globs>,
    /// Each lint that the settings give nothing to look with, and what they lack.
    pub lacks: BTreeMap<LintName, String>,
}

/// Settings that can't be followed.
#[derive(Debug, Error)]
pub enum LintsError {
    /// The file does not parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// Only the lint of unused code asks where programs start.
    #[error("{LINTS}: `entries` stands at {0}, and {UNUSED_CODE} alone reads it")]
    Entries(LintName),
    /// No lint has this name.
    #[error("{LINTS}: there is no lint {0}")]
    NoLint(LintName),
}

impl Refuses for LintsError {}

/// What each lint does, by a company's settings. Without them, or where they ask nobody, those alone run that refuse from
/// the start.
#[derive(Debug)]
pub struct LintRules(Option<Settings>);

impl LintRules {
    /// Those of the build folder.
    pub fn of(build: &Build) -> Result<LintRules, LintsError> {
        let settings = build.read_if_there::<Settings>(LINTS)?;
        let mut lints = settings.iter().flat_map(|settings| &settings.lint);
        let odd = lints
            .find(|(name, of)| !of.entries.is_empty() && name.as_str() != UNUSED_CODE);
        if let Some((name, _)) = odd {
            return Err(LintsError::Entries(name.clone()));
        }
        let mut named = settings.iter().flat_map(|settings| settings.lint.keys());
        match named.find(|name| Lint::called(name.as_str()).is_none()) {
            Some(name) => Err(LintsError::NoLint(name.clone())),
            None => Ok(LintRules(settings.filter(|settings| settings.asked))),
        }
    }

    /// The sha256 of each file that may be solc `version`; empty where the settings name none.
    pub(crate) fn solc(&self, version: &str) -> &[String] {
        let sums = self
            .0
            .as_ref()
            .and_then(|settings| settings.solc.get(version));
        sums.map_or(&[], Vec::as_slice)
    }

    /// Whether the author of a change is asked about what they find.
    pub fn ask(&self) -> bool {
        self.0.is_some() && self.any(|mode| mode != LintMode::Off)
    }

    /// The lints that are not off and need nothing but the texts of the changed files.
    pub fn by_text(&self) -> BTreeSet<LintName> {
        let on = Lint::ALL
            .iter()
            .filter(|lint| matches!(lint.finds, Finds::InFile(_)));
        on.filter(|lint| self.of_lint(lint) != LintMode::Off)
            .map(|lint| LintName::fixed(lint.name))
            .collect()
    }

    /// Whether a lint that is not off, and needs nothing but the texts of the changed files or of the whole repository,
    /// reads the file at `path`.
    pub fn read(&self, path: &str) -> bool {
        let mut by_text = Lint::ALL
            .iter()
            .filter(|lint| matches!(lint.finds, Finds::InFile(_) | Finds::InTree(_)));
        by_text.any(|lint| lint.reads_text(path) && self.of_lint(lint) != LintMode::Off)
    }

    /// The lints that are not off and ask about Rust.
    pub fn in_rust(&self) -> impl Iterator<Item = &'static Lint> {
        let asks = |lint: &&Lint| lint.in_rust && self.of_lint(lint) != LintMode::Off;
        Lint::ALL.iter().filter(asks)
    }

    /// Whether an approve may have to wait for answers.
    pub fn hold(&self) -> bool {
        self.any(|mode| mode == LintMode::Ask)
    }

    fn any(&self, does: impl Fn(LintMode) -> bool) -> bool {
        Lint::ALL.iter().any(|lint| does(self.of_lint(lint)))
    }

    /// What runs over the repository `repo` where a change touches the files at `paths`: the lints that are not off and
    /// read one of them. That of unused code runs only where the settings name the files that its programs start in.
    pub fn over_tree(&self, repo: &Repo, paths: &[&str]) -> OverTree {
        let settings = self.0.as_ref();
        let unused = settings.and_then(|settings| settings.lint.get(UNUSED_CODE));
        let entries = unused.and_then(|of| of.entries.get(repo)).cloned();
        let mut over = OverTree {
            entries,
            ..OverTree::default()
        };
        for lint in Lint::ALL {
            if !matches!(lint.finds, Finds::InTree(_))
                || self.of_lint(lint) == LintMode::Off
                || !paths.iter().any(|path| lint.reads_text(path))
            {
                continue;
            }
            let name = LintName::fixed(lint.name);
            match lint.name == UNUSED_CODE && over.entries.is_none() {
                true => {
                    let why = format!(
                        "code that nobody uses was not looked for: `[lint.{UNUSED_CODE}.entries]` of {LINTS} names no \
                         file where a program of {repo} starts"
                    );
                    over.lacks.insert(name, why);
                }
                false => {
                    over.lints.insert(name);
                }
            }
        }
        over
    }

    /// The lints that an approve waits for and that are not among those that `looked`.
    pub fn unlooked(&self, looked: &BTreeSet<LintName>) -> Vec<&'static Lint> {
        let asks = |lint: &&Lint| self.of_lint(lint) == LintMode::Ask;
        let asking = Lint::ALL.iter().filter(asks);
        asking.filter(|lint| !looked.contains(lint.name)).collect()
    }

    /// What the lint called `name` does; nothing where this version has none.
    pub fn mode(&self, name: &str) -> LintMode {
        Lint::called(name).map_or(LintMode::Off, |lint| self.of_lint(lint))
    }

    fn of_lint(&self, lint: &Lint) -> LintMode {
        match &self.0 {
            Some(settings) => settings
                .lint
                .get(lint.name)
                .and_then(|of| of.mode)
                .unwrap_or(lint.starts),
            None if lint.starts == LintMode::Refuse => LintMode::Refuse,
            None => LintMode::Off,
        }
    }

    /// The question of the lint called `name`; none where this version has no such lint.
    pub fn question(&self, name: &str) -> Option<&str> {
        let own = Lint::called(name)?.question;
        let settings = self.0.as_ref();
        let worded = settings.and_then(|settings| settings.lint.get(name));
        Some(worded.and_then(|of| of.question.as_deref()).unwrap_or(own))
    }
}

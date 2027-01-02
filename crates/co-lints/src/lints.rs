//! The lints that a change is read by, and `lints.toml`, which says what each of them does.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    Build,
    CodePath as _,
    ConfigError,
    Positions,
    Refuses,
    SwitchPosition,
    Switches,
};
use co_facts::Block;
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};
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
/// The names of lints that are gone: settings that still name one read, and it is off.
const GONE: [&str; 2] = ["loosened-check", "stored-unprovable"];
/// The lint that counts the lines of a function.
const GROWING: &str = "growing-function";
/// The lint that counts the words of a block.
const COPIED: &str = "copied-block";
/// How the names of Rust's files end.
const RUST: &[&str] = &[".rs"];
/// How the names of contracts end.
const CONTRACTS: &[&str] = &[".sol"];
/// Both.
const RUST_AND_CONTRACTS: &[&str] = &[".rs", ".sol"];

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
    /// How the names of the files end that a compiler reads for it.
    pub compiled: &'static [&'static str],
    /// Whether it asks that compiler for types or for what a name means. One that does not finds the same where the
    /// compiler's parser alone read the file.
    pub needs_types: bool,
    /// How it finds places.
    pub finds: Finds,
}

/// How a lint finds the places that a change adds. What stood before the change is no find.
#[derive(Clone, Copy, Debug)]
pub enum Finds {
    /// In one file at a time, in the process that parses it; else why the file does not read.
    InFile(fn(&Edited<'_>, Bounds) -> Result<Vec<Find>, String>),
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
    /// Rust, and what [`Script::READS`].
    const RUST_AND_SCRIPTS: &'static [&'static str] = &[
        ".rs", ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs",
    ];
    /// What [`Script::READS`], and contracts.
    const SCRIPTS_AND_CONTRACTS: &'static [&'static str] = &[
        ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".sol",
    ];
    /// How a block that stands too deep comes up.
    const OUT_OF_DEPTH: &'static str = "Which of the three takes a level away: to go on early, as by `continue`, `?` or \
                                `let … else`; a closure, named before the block, that holds the inner part; or a trait \
                                whose method holds it? Many arguments are no reason to leave it: a closure takes what \
                                stands around it by itself.";
    /// What a change adds or leaves behind without a caller outside tests. Whoever holds an index of who calls whom finds it.
    pub const NO_CALLER: Lint = Lint {
        name: "no-caller",
        question: "Who calls it? Else take it out.",
        starts: LintMode::Told,
        reads: &[],
        compiled: RUST,
        needs_types: true,
        finds: Finds::InChange,
    };
    /// A check of a contract that no test misses. Whoever runs the tests without it finds it.
    pub const UNTESTED_GUARD: Lint = Lint {
        name: "untested-guard",
        question: "With this guard off, every test still passes. Do you add a test, or is it right so? You decide.",
        starts: LintMode::Told,
        reads: CONTRACTS,
        compiled: &[],
        needs_types: false,
        finds: Finds::InChange,
    };
    /// Every lint.
    pub const ALL: &[Lint] = &[
        Lint {
            name: "free-function",
            question: "Why is this no method of its first parameter's type?",
            starts: LintMode::Told,
            reads: &[],
            compiled: RUST,
            needs_types: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "branches-on-one-value",
            question: "Would a table or a `switch` say it once, with all its cases at one look?",
            starts: LintMode::Told,
            reads: &[],
            compiled: Script::READS,
            needs_types: false,
            finds: Finds::InChange,
        },
        Lint {
            name: "repeated-branches",
            question: "Can one function give all that a case has, so that a new case is added at one place?",
            starts: LintMode::Told,
            reads: &[],
            compiled: CONTRACTS,
            needs_types: false,
            finds: Finds::InChange,
        },
        Lint {
            name: "flags-for-one-state",
            question: "Can one value with a name for each state say it, so that no two hold at once?",
            starts: LintMode::Told,
            reads: &[],
            compiled: Lint::SCRIPTS_AND_CONTRACTS,
            needs_types: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "loop-in-loop",
            question: "Can a map or a set, made once, take the inner loop's place?",
            starts: LintMode::Told,
            reads: &[],
            compiled: Lint::SCRIPTS_AND_CONTRACTS,
            needs_types: false,
            finds: Finds::InChange,
        },
        Lint {
            name: "value-written-twice",
            question: "Which one goes, or why may they differ?",
            starts: LintMode::Told,
            reads: Script::READS,
            compiled: RUST_AND_CONTRACTS,
            needs_types: false,
            finds: Finds::InTree(|tree| {
                let [project, before] = tree.projects();
                project.new_doubles(before)
            }),
        },
        Lint {
            name: "unused-code",
            question: "Who uses it? Else take it out. A module that somebody has whole, as by `import * as` handed on, by \
                       `import()` or by its file's name, is not looked through.",
            starts: LintMode::Told,
            reads: &[],
            compiled: Lint::SCRIPTS_AND_CONTRACTS,
            needs_types: true,
            finds: Finds::InChange,
        },
        Lint {
            name: COPIED,
            question: "Which one goes?",
            starts: LintMode::Told,
            reads: Tongue::ENDINGS,
            compiled: RUST_AND_CONTRACTS,
            needs_types: false,
            finds: Finds::InTree(|tree| tree.copied()),
        },
        Lint {
            name: GROWING,
            question: "Which part of it can stand alone?",
            starts: LintMode::Told,
            reads: Script::READS,
            compiled: &[],
            needs_types: false,
            finds: Finds::InFile(|file, bounds| {
                file.growth(bounds.lines).map_err(|why| why.to_string())
            }),
        },
        Lint {
            name: "untested-solidity",
            question: "Which test sees it?",
            starts: LintMode::Told,
            reads: CONTRACTS,
            compiled: &[],
            needs_types: false,
            finds: Finds::InTree(|tree| tree.untested()),
        },
        Lint {
            name: "nested-deep",
            question: Lint::OUT_OF_DEPTH,
            starts: LintMode::Told,
            reads: &[],
            compiled: RUST,
            needs_types: false,
            finds: Finds::InChange,
        },
        Lint {
            name: "nested-too-deep",
            question: Lint::OUT_OF_DEPTH,
            starts: LintMode::Told,
            reads: &[],
            compiled: RUST,
            needs_types: false,
            finds: Finds::InChange,
        },
        Lint {
            name: "stored-form",
            question: "Does backward compatibility matter for this change?",
            starts: LintMode::Told,
            reads: &[],
            compiled: RUST,
            needs_types: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "ask-in-loop",
            question: "Can one ask give all, or can they run side by side?",
            starts: LintMode::Told,
            reads: &[],
            compiled: Lint::RUST_AND_SCRIPTS,
            needs_types: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "words-decide",
            question: "Is there a code, a typed field or a parser that says this? If none, put the words with the reason into one \
                       `Wording`.",
            starts: LintMode::Told,
            reads: &[],
            compiled: RUST,
            needs_types: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "program-start",
            question: "Two programs that start at once on macOS can hold each other's pipes. Does this one wait its turn?",
            starts: LintMode::Off,
            reads: &[],
            compiled: RUST,
            needs_types: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "contract-hole",
            question: "What keeps somebody from using this against the contract or its users?",
            starts: LintMode::Told,
            reads: &[],
            compiled: CONTRACTS,
            needs_types: true,
            finds: Finds::InChange,
        },
        Lint {
            name: "open-list-loop",
            question: "What keeps somebody from making the list so long that this call runs out of gas?",
            starts: LintMode::Told,
            reads: &[],
            compiled: CONTRACTS,
            needs_types: true,
            finds: Finds::InChange,
        },
        Lint::UNTESTED_GUARD,
        Lint::NO_CALLER,
    ];

    /// The lint called `name`; none where there is none, as of a later version.
    pub(crate) fn called(name: &str) -> Option<&'static Lint> {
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

    /// Its name.
    pub fn name(&self) -> LintName {
        LintName::fixed(self.name)
    }

    /// Whether a compiler reads the file at `path` for it.
    pub fn reads_compiled(&self, path: &str) -> bool {
        self.compiled.iter().any(|end| path.ends_with(end))
    }

    /// Whether it reads the text of the file at `path`.
    pub(crate) fn reads_text(&self, path: &str) -> bool {
        self.reads.iter().any(|end| path.ends_with(end))
    }

    /// Whether it asks about the file at `path`.
    pub fn reads(&self, path: &str) -> bool {
        self.reads_compiled(path) || self.reads_text(path)
    }

    /// What those of `lints` that read one file at a time find in `file`, and the first word of one that can't read it.
    pub fn in_file<'l>(
        lints: impl Iterator<Item = &'l Lint>,
        bounds: Bounds,
        file: &Edited<'_>,
    ) -> (Vec<Found>, Option<String>) {
        let mut found = Vec::new();
        let mut unread = None;
        for lint in lints.filter(|lint| lint.reads_text(file.path)) {
            let Finds::InFile(finds) = lint.finds else {
                continue;
            };
            match finds(file, bounds) {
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

/// From which size on the lints that count ask, by a company's settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Bounds {
    /// A function that grows is asked about once it has more lines than these.
    pub lines: usize,
    /// How many words a copied block has at least.
    pub words: usize,
}

impl Default for Bounds {
    fn default() -> Self {
        Bounds {
            lines: 200,
            words: Block::WORDS,
        }
    }
}

/// `lints.toml`: what each lint does in a company.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    /// Whether the authors of changes are asked. Where they are not, no lint runs.
    #[serde(default = "Settings::asked")]
    asked: bool,
    /// By the lint's name. One that is not named does what it starts with.
    #[serde(default)]
    lint: BTreeMap<LintName, OfLint>,
    /// The sums of compilers, which versions up to 0.9 ask for: nothing reads them.
    #[serde(default, rename = "solc")]
    _solc: IgnoredAny,
}

impl Settings {
    fn asked() -> bool {
        true
    }

    /// The bounds that they set, and the usual ones.
    fn bounds(&self) -> Bounds {
        let usual = Bounds::default();
        let of = |name| self.lint.get(name);
        Bounds {
            lines: of(GROWING).and_then(|of| of.lines).unwrap_or(usual.lines),
            words: of(COPIED).and_then(|of| of.words).unwrap_or(usual.words),
        }
    }

    /// Whether each lint that they name is there, and each bound stands at the lint that counts by it.
    fn check(&self) -> Result<(), LintsError> {
        for (name, of) in &self.lint {
            let is_known =
                GONE.contains(&name.as_str()) || Lint::called(name.as_str()).is_some();
            if !is_known {
                return Err(LintsError::NoLint(name.clone()));
            }
            let astray = [("lines", of.lines, GROWING), ("words", of.words, COPIED)]
                .into_iter()
                .find(|(_, bound, counts)| bound.is_some() && name.as_str() != *counts);
            if let Some((key, _, counts)) = astray {
                return Err(LintsError::CountsNone {
                    lint: name.clone(),
                    key,
                    counts,
                });
            }
        }
        match self.bounds().words {
            words if words < Block::WORDS => Err(LintsError::TooFewWords(words)),
            _ => Ok(()),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            asked: Settings::asked(),
            lint: BTreeMap::new(),
            _solc: IgnoredAny,
        }
    }
}

/// What the settings say of one lint.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct OfLint {
    /// What it does; none for what it starts with.
    mode: Option<LintMode>,
    /// The words of its question; none for its own.
    question: Option<String>,
    /// [`Bounds::lines`], where it is the lint that counts them.
    lines: Option<usize>,
    /// [`Bounds::words`], where it is the lint that counts them.
    words: Option<usize>,
}

/// What runs over a repository.
#[derive(Clone, Debug, Default)]
pub struct OverTree {
    /// The lints.
    pub lints: BTreeSet<LintName>,
    /// From which size on they ask.
    pub bounds: Bounds,
    /// The files among those that the change touches that a program writes, by what the repository declares.
    pub made: BTreeSet<String>,
}

/// Settings that can't be followed.
#[derive(Debug, Error)]
pub enum LintsError {
    /// The file does not parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// No lint has this name.
    #[error("{LINTS}: there is no lint {0}")]
    NoLint(LintName),
    /// The lint does not count what the key bounds.
    #[error(
        "{LINTS}: `{key}` is a key of [lint.{counts}] alone, and it stands at [lint.{lint}]"
    )]
    CountsNone {
        /// The lint.
        lint: LintName,
        /// The key.
        key: &'static str,
        /// The lint that has the key.
        counts: &'static str,
    },
    /// No copy as short as that is known.
    #[error(
        "{LINTS}: `words` of [lint.{COPIED}] is {0}, and the least is {least}",
        least = Block::WORDS
    )]
    TooFewWords(usize),
}

impl Refuses for LintsError {}

/// What each lint does, by a company's settings: what it starts with where they are not there, and nothing where they ask
/// nobody.
#[derive(Clone, Debug, PartialEq)]
pub struct LintRules(Option<Settings>);

impl Switches for LintRules {
    fn switches(&self) -> Positions {
        let LintRules(settings) = self;
        let asked = ("asked".to_owned(), settings.is_some().into());
        let lints = Lint::ALL.iter().map(|lint| {
            let stands = match self.of_lint(lint) {
                // One switch keeps them all from asking.
                LintMode::Off if settings.is_none() => SwitchPosition::Told,
                LintMode::Off => SwitchPosition::Off,
                LintMode::Told => SwitchPosition::Told,
                LintMode::Ask | LintMode::Refuse => SwitchPosition::On,
            };
            (format!("lint.{}.mode", lint.name), stands)
        });
        let gone = settings.iter().flat_map(|settings| settings.lint.keys());
        let gone = gone.filter(|name| GONE.contains(&name.as_str()));
        let gone = gone.map(|name| (format!("lint.{name}.mode"), SwitchPosition::Off));
        [asked].into_iter().chain(lints).chain(gone).collect()
    }
}

impl LintRules {
    /// Those of the build folder.
    pub fn of(build: &Build) -> Result<LintRules, LintsError> {
        let settings = build.read_if_there::<Settings>(LINTS)?.unwrap_or_default();
        settings.check()?;
        Ok(LintRules(settings.asked.then_some(settings)))
    }

    /// From which size on the lints that count ask.
    pub fn bounds(&self) -> Bounds {
        self.0.as_ref().map(Settings::bounds).unwrap_or_default()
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

    /// The code among `paths` that no lint which is on reads: how many files in each language, and the names of the first few.
    /// None where they read it all, and where no lint is on.
    pub fn unread_code<'p>(
        &self,
        paths: impl IntoIterator<Item = &'p str>,
    ) -> Option<String> {
        /// How many files are named.
        const NAMED: usize = 3;
        if !self.ask() {
            return None;
        }
        let on = Lint::ALL
            .iter()
            .filter(|lint| self.of_lint(lint) != LintMode::Off);
        let on: Vec<&Lint> = on.collect();
        let mut files: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for path in paths {
            if let Some(language) = path.code_language()
                && !on.iter().any(|lint| lint.reads(path))
            {
                files.entry(language).or_default().push(path);
            }
        }
        let counts = files.iter().map(|(language, files)| match files.len() {
            1 => format!("{language} (1 file)"),
            many => format!("{language} ({many} files)"),
        });
        let counts: Vec<String> = counts.collect();
        let all: Vec<&str> = files.into_values().flatten().collect();
        let named = all.iter().take(NAMED).map(|file| format!("{file:?}"));
        let named: Vec<String> = named.collect();
        let more = match all.len().saturating_sub(NAMED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        (!all.is_empty()).then(|| {
            format!(
                "no lint reads its code in {}: {}{more}",
                counts.join(", "),
                named.join(", ")
            )
        })
    }

    /// The lints that are not off and that read the text of the file at `path`.
    pub fn of_text(&self, path: &str) -> impl Iterator<Item = LintName> {
        let on = |lint: &&Lint| {
            !matches!(lint.finds, Finds::InChange)
                && lint.reads_text(path)
                && self.of_lint(lint) != LintMode::Off
        };
        Lint::ALL
            .iter()
            .filter(on)
            .map(|lint| LintName::fixed(lint.name))
    }

    /// The lints that are not off and that a compiler reads files for.
    pub fn compiled(&self) -> impl Iterator<Item = &'static Lint> {
        let asks = |lint: &&Lint| {
            !lint.compiled.is_empty() && self.of_lint(lint) != LintMode::Off
        };
        Lint::ALL.iter().filter(asks)
    }

    /// Whether an approve may have to wait for answers.
    pub fn hold(&self) -> bool {
        self.any(|mode| mode == LintMode::Ask)
    }

    fn any(&self, does: impl Fn(LintMode) -> bool) -> bool {
        Lint::ALL.iter().any(|lint| does(self.of_lint(lint)))
    }

    /// What runs over a repository where a change touches the files at `paths`: the lints that are not off and read one of
    /// them.
    pub fn over_tree(&self, paths: &[&str]) -> OverTree {
        let on = Lint::ALL.iter().filter(|lint| {
            matches!(lint.finds, Finds::InTree(_))
                && self.of_lint(lint) != LintMode::Off
                && paths.iter().any(|path| lint.reads_text(path))
        });
        OverTree {
            lints: on.map(|lint| LintName::fixed(lint.name)).collect(),
            bounds: self.bounds(),
            made: BTreeSet::new(),
        }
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

    /// Whether a find of the lint called `name` keeps a request a draft.
    pub fn refuses(&self, name: &LintName) -> bool {
        self.mode(name.as_str()) == LintMode::Refuse
    }

    fn of_lint(&self, lint: &Lint) -> LintMode {
        match &self.0 {
            Some(settings) => settings
                .lint
                .get(lint.name)
                .and_then(|of| of.mode)
                .unwrap_or(lint.starts),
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

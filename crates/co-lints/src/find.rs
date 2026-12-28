//! What a lint finds in a change.

use std::{
    borrow::Borrow,
    collections::BTreeSet,
    fmt,
};

use co_core::checked_text;
use serde::{
    Deserialize,
    Serialize,
};

use crate::lints::{
    Lint,
    LintMode,
    LintRules,
};

/// A lint's name: `free-function`.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct LintName(String);

checked_text!(
    LintName,
    |text| text
        .split('-')
        .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase())),
    String,
    |text| format!("a lint's name is lower-case words joined by `-`: {text:?}")
);

impl LintName {
    /// That of a lint the program itself holds.
    pub(crate) fn fixed(name: &'static str) -> LintName {
        LintName(name.to_owned())
    }

    /// Its text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for LintName {
    fn borrow(&self) -> &str {
        &self.0
    }
}

/// A place in a changed file that a lint asks about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Find {
    /// Its line in the file after the change, from 1.
    pub line: usize,
    /// What it is known by at a later head, where its line may have moved: `Last::branch`. An answer stays with it.
    pub key: String,
    /// One sentence that says what was found.
    pub says: String,
}

impl Find {
    /// How many characters of the code a find repeats.
    const SHOWN: usize = 60;

    /// The first characters of `code`, on one line.
    pub(crate) fn short(code: &str) -> String {
        let line: Vec<&str> = code.split_whitespace().collect();
        let line = line.join(" ");
        match line.char_indices().nth(Find::SHOWN) {
            Some((end, _)) => format!("{}…", &line[..end]),
            None => line,
        }
    }
}

/// A find with its file and the lint that made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// The lint.
    pub lint: LintName,
    /// The file's path after the change.
    pub file: String,
    /// What it found there.
    #[serde(flatten)]
    pub find: Find,
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Found {
            lint: _,
            file,
            find: Find { line, says, .. },
        } = self;
        write!(f, "{file}:{line}: {says}")
    }
}

/// What the lints say of a change.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Linted {
    /// The lints that looked at it. What another one found before stands as it did.
    pub read: BTreeSet<LintName>,
    /// What they found.
    pub finds: Vec<Found>,
    /// What did not read, a line each with why; nothing is said of that.
    pub unread: Vec<String>,
    /// What no lint can look at in such a change, a line each: somebody does it by hand.
    #[serde(default)]
    pub by_hand: Vec<String>,
    /// Whether some have not looked yet and will, once the head is built.
    #[serde(default)]
    pub waits: bool,
    /// Whether they wait for the first build of the head, which nothing hindered so far.
    #[serde(default)]
    pub unbuilt: bool,
}

impl Linted {
    /// What the author does where a refusing lint is wrong.
    const WRONG: &str = "Where a lint is wrong, write the code another way all the same, and name the place: \
                         `co gripe \"<the lint>, <file>:<line>: <why>\"`.\n";

    /// It and what `other` lints say of the same change.
    pub fn join(mut self, other: Linted) -> Linted {
        self.read.extend(other.read);
        self.finds.extend(other.finds);
        self.unread.extend(other.unread);
        self.by_hand.extend(other.by_hand);
        self.waits |= other.waits;
        self.unbuilt |= other.unbuilt;
        self
    }

    /// The finds that keep the request a draft by `rules`, a line each with its lint, then what to do where a lint is wrong;
    /// none where there are none.
    pub fn refused(&self, rules: &LintRules) -> Option<String> {
        let refused = self
            .finds
            .iter()
            .filter(|found| rules.mode(found.lint.as_str()) == LintMode::Refuse);
        let lines: String = refused
            .map(|found| format!("- {}, {found}\n", found.lint))
            .collect();
        (!lines.is_empty()).then(|| lines + Linted::WRONG)
    }

    /// Whether a lint that may keep the request a draft by `rules` has not looked, since the head is not built yet.
    pub fn is_unlooked(&self, rules: &LintRules) -> bool {
        let refuses = |lint: &Lint| rules.mode(lint.name) == LintMode::Refuse;
        self.unbuilt && rules.compiled().any(refuses)
    }

    /// Adds that `lint` looked at the whole change, and what it `finds`: each with its file.
    pub fn over_change(
        &mut self,
        lint: &Lint,
        finds: impl IntoIterator<Item = (String, Find)>,
    ) {
        let name = LintName::fixed(lint.name);
        self.finds
            .extend(finds.into_iter().map(|(file, find)| Found {
                lint: name.clone(),
                file,
                find,
            }));
        self.read.insert(name);
    }

    /// The same with the finds alone that hold a request by `rules`: those of a lint that asks or refuses.
    pub fn held(mut self, rules: &LintRules) -> Linted {
        self.finds.retain(|found| {
            matches!(
                rules.mode(found.lint.as_str()),
                LintMode::Ask | LintMode::Refuse
            )
        });
        self
    }

    /// What did not read, a line each; none where all did.
    pub fn unread(&self) -> Option<String> {
        Linted::lines(&self.unread)
    }

    /// What somebody looks at by hand, a line each; none where there is nothing.
    pub fn by_hand(&self) -> Option<String> {
        Linted::lines(&self.by_hand)
    }

    fn lines(all: &[String]) -> Option<String> {
        let lines: String = all.iter().map(|one| format!("- {one}\n")).collect();
        (!lines.is_empty()).then_some(lines)
    }
}

/// Each find, then what did not read, a line each; empty for neither.
impl fmt::Display for Linted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for found in &self.finds {
            writeln!(f, "- {found}")?;
        }
        f.write_str(&self.unread().unwrap_or_default())
    }
}

//! What a lint finds in a change.

use std::{
    borrow::Borrow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    NamesChange,
    UnreadFiles,
    checked_text,
};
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

    /// Whether the lint called so reads the text of the file at `path`.
    pub fn reads_text(&self, path: &str) -> bool {
        Lint::called(&self.0).is_some_and(|lint| lint.reads_text(path))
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

/// Why a lint says nothing of a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Gap {
    /// Nothing hindered it so far: it waits for a build or a look.
    NotYet(String),
    /// The commit before the change does, as what does not compile there: no try and no push of the author ends it.
    Base(String),
    /// Something beside the change keeps it from being read.
    Tool(String),
    /// The change itself does, as what does not compile.
    Author(String),
}

impl Gap {
    /// Why, in one sentence.
    pub fn why(&self) -> &str {
        match self {
            Gap::NotYet(why) | Gap::Base(why) | Gap::Author(why) | Gap::Tool(why) => why,
        }
    }

    /// The same for `change`, with how it goes on where neither time nor its author helps.
    pub fn told(&self, change: &impl NamesChange) -> String {
        match self {
            Gap::NotYet(why) | Gap::Author(why) => why.clone(),
            Gap::Base(why) => format!(
                "{why}\nOnly a commit without that fault ends it. A team lead of its task lets a file pass that can't wait for \
                 one: `co pr pass {change} --file <file> --because \"<why>\"`."
            ),
            Gap::Tool(why) => format!(
                "{why}\nIt is tried again by itself. A team lead of its task lets a file pass that can't wait for the mend: \
                 `co pr pass {change} --file <file> --because \"<why>\"`."
            ),
        }
    }
}

/// Whose a change is, by the list of the open requests that the daemon keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    /// The company's.
    #[default]
    Ours,
    /// Somebody else's, or of a request that nobody here knows.
    Outside,
    /// The list has not told yet.
    NotKnown,
}

impl Origin {
    /// That of an answer which does not name it.
    fn untold() -> Origin {
        Origin::NotKnown
    }

    /// Whether it is known to be the company's.
    pub fn is_ours(self) -> bool {
        self == Origin::Ours
    }
}

/// What the lints say of a change.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Linted {
    /// Each lint that was due, with the files that it did not read: with none it read them all. What another one found before
    /// stands as it did.
    pub looks: BTreeMap<LintName, BTreeMap<String, Gap>>,
    /// What they found.
    pub finds: Vec<Found>,
    /// What no lint can look at in such a change, a line each: somebody does it by hand.
    #[serde(default)]
    pub by_hand: Vec<String>,
    /// Whose it is: nothing may run of one that is not known to be ours.
    #[serde(default = "Origin::untold")]
    pub origin: Origin,
}

impl Linted {
    /// What the author does where a refusing lint is wrong.
    const WRONG: &str = "Where a lint is wrong, write the code another way all the same, and name the place: \
                         `co gripe \"<the lint>, <file>:<line>: <why>\"`.\n";
    /// How many files of one gap are named.
    const NAMED: usize = 5;

    /// It and what `other` lints say of the same change.
    pub fn join(mut self, other: Linted) -> Linted {
        for (lint, gaps) in other.looks {
            self.looks.entry(lint).or_default().extend(gaps);
        }
        self.finds.extend(other.finds);
        self.by_hand.extend(other.by_hand);
        self
    }

    /// Adds that `lint` was due at `file` and did not read it.
    pub fn miss(&mut self, lint: LintName, file: &str, gap: Gap) {
        let gaps = self.looks.entry(lint).or_default();
        gaps.insert(file.to_owned(), gap);
    }

    /// The lints that need no other look at the change: what one of them could not read is told, and holds no approve.
    pub fn looked(&self) -> impl Iterator<Item = &LintName> {
        let waits = |gap: &Gap| matches!(gap, Gap::NotYet(_));
        let looks = self.looks.iter();
        looks
            .filter(move |(_, gaps)| !gaps.values().any(waits))
            .map(|(lint, _)| lint)
    }

    /// Each file that a lint did not read, with that lint and why.
    fn unread_files(&self) -> impl Iterator<Item = (&LintName, &str, &Gap)> {
        let looks = self.looks.iter();
        looks.flat_map(|(lint, gaps)| {
            let gaps = gaps.iter();
            gaps.map(move |(file, gap)| (lint, file.as_str(), gap))
        })
    }

    /// What the lints did not read of what `counts`, by why, each with its files.
    fn gaps(
        &self,
        counts: impl Fn(&LintName, &str, &Gap) -> bool,
    ) -> BTreeMap<&Gap, BTreeSet<&str>> {
        let mut gaps: BTreeMap<&Gap, BTreeSet<&str>> = BTreeMap::new();
        for (lint, file, gap) in self.unread_files() {
            if counts(lint, file, gap) {
                gaps.entry(gap).or_default().insert(file);
            }
        }
        gaps
    }

    /// Whether `gap` is one that a team lead lets pass: neither time nor the author helps. A fault of the commit before the
    /// change keeps nothing of a request from outside: no push of its author mends that, and people read it whole.
    fn is_for_a_lead(&self, gap: &Gap) -> bool {
        match gap {
            Gap::Tool(_) => true,
            Gap::Base(_) => self.origin != Origin::Outside,
            Gap::NotYet(_) | Gap::Author(_) => false,
        }
    }

    /// The files that a lint which refuses by `rules` can't read, where that is for a team lead to let pass.
    pub fn unread_by_tool(&self, rules: &LintRules) -> UnreadFiles {
        let mut files = UnreadFiles::default();
        for (lint, file, gap) in self.unread_files() {
            if self.is_for_a_lead(gap) && rules.refuses(lint) {
                let lints = files.0.entry(file.to_owned()).or_default();
                lints.insert(lint.to_string());
            }
        }
        files
    }

    /// Whether a lint did not read all that it was due at.
    pub fn has_gaps(&self) -> bool {
        self.looks.values().any(|gaps| !gaps.is_empty())
    }

    /// Whether a lint that refuses by `rules` still waits for a build or a look, so that it may find more in the change.
    pub fn waits(&self, rules: &LintRules) -> bool {
        let refusing = self.looks.iter();
        let mut refusing =
            refusing.filter(|(lint, _)| rules.mode(lint.as_str()) == LintMode::Refuse);
        refusing.any(|(_, gaps)| gaps.values().any(|gap| matches!(gap, Gap::NotYet(_))))
    }

    /// Why the change stays a draft, or does not merge yet, by `rules`: it has a place that a lint refuses, or such a lint can't read it for a
    /// fault of its own, of the commit before it or of the tool, or has not looked so far. A lint that refuses nothing keeps
    /// nothing. A fault of the last two keeps nothing where `passed` has the file, and is told with all its causes and files.
    pub fn stops(&self, rules: &LintRules, passed: &UnreadFiles) -> Option<Gap> {
        if let Some(refused) = self.refused(rules) {
            return Some(Gap::Author(format!("the lints refuse:\n{refused}")));
        }
        // What the author mends is told first.
        let counts = |lint: &LintName, file: &str, gap: &Gap| {
            let keeps = match gap {
                Gap::NotYet(_) | Gap::Author(_) => true,
                Gap::Tool(_) | Gap::Base(_) => {
                    self.is_for_a_lead(gap) && !passed.has(file, lint.as_str())
                }
            };
            rules.refuses(lint) && keeps
        };
        let gaps = self.gaps(counts);
        let (last, files) = gaps.last_key_value()?;
        let told = |why: &str| format!("the lints did not read {why}");
        let one = || told(&Linted::told(last, files, Linted::NAMED));
        Some(match last {
            Gap::Author(_) => Gap::Author(one()),
            Gap::NotYet(_) => Gap::NotYet(one()),
            // A team lead lets each file pass by its name.
            Gap::Tool(_) | Gap::Base(_) => {
                let of_lead = gaps.iter().filter(|(gap, _)| self.is_for_a_lead(gap));
                let all: Vec<String> = of_lead
                    .map(|(gap, files)| Linted::told(gap, files, usize::MAX))
                    .collect();
                let all = told(&all.join("\nnor "));
                match last {
                    Gap::Base(_) => Gap::Base(all),
                    _ => Gap::Tool(all),
                }
            }
        })
    }

    /// `files`, of which `most` are named, with why none of them was read.
    fn told(gap: &Gap, files: &BTreeSet<&str>, most: usize) -> String {
        let named = files.iter().take(most);
        let named: Vec<String> = named.map(|file| format!("`{file}`")).collect();
        let more = match files.len().saturating_sub(most) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        format!("{}{more}: {}", named.join(", "), gap.why())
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

    /// Whether each lint that was due has looked, so that none of them finds more by a later build or look.
    pub fn is_whole(&self) -> bool {
        self.looked().count() == self.looks.len()
    }

    /// The finds that keep nothing by `rules`: the question of each lint, then its places, a line each; none where there are
    /// none.
    pub fn asked(&self, rules: &LintRules) -> Option<String> {
        let mut asked: BTreeMap<&str, String> = BTreeMap::new();
        for found in &self.finds {
            let lint = found.lint.as_str();
            if let LintMode::Told | LintMode::Ask = rules.mode(lint)
                && let Some(question) = rules.question(lint)
            {
                let lines = asked
                    .entry(lint)
                    .or_insert_with(|| format!("- {lint}: {question}\n"));
                lines.push_str(&format!("  - {found}\n"));
            }
        }
        (!asked.is_empty()).then(|| asked.into_values().collect())
    }

    /// Whether a find of it waits by `rules` for its author's answer.
    pub fn asks(&self, rules: &LintRules) -> bool {
        let mut finds = self.finds.iter();
        finds.any(|found| rules.mode(found.lint.as_str()) == LintMode::Ask)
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
        self.looks.entry(name).or_default();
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
        let gaps = self.gaps(|_, _, _| true);
        let gaps = gaps
            .iter()
            .map(|(gap, files)| Linted::told(gap, files, Linted::NAMED));
        Linted::lines(gaps)
    }

    /// What somebody looks at by hand, a line each; none where there is nothing.
    pub fn by_hand(&self) -> Option<String> {
        Linted::lines(self.by_hand.iter())
    }

    fn lines(all: impl Iterator<Item = impl fmt::Display>) -> Option<String> {
        let lines: String = all.map(|one| format!("- {one}\n")).collect();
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

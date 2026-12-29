//! What becomes of the values that serde writes: which types no other version reads, and which texts of an older version the
//! tests read.

use super::stored::Broken;
use crate::{
    build::BuildError,
    compiled::Compiled,
    tests::Tests,
    texts::{
        Files,
        MOST_TEXT,
    },
};
use co_facts::{
    Constant,
    Passed,
    Reader,
    Stored,
    StoredField,
};
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
};

/// The file at the top of a repository that tells which values no other version reads.
pub(crate) const MARKS: &str = "stored.toml";
/// Where a package's tests keep the texts that an older version wrote.
pub(crate) const TEXTS: &str = "tests/stored/";
/// The endings of such a text: of one value, and of one on each line.
const ENDINGS: [&str; 2] = [".json", ".jsonl"];
/// These texts of one commit have as many bytes at most: they are examples, and the daemon reads those of strangers too.
pub(crate) const MOST_OLDER: u64 = 1 << 20;
/// Between the names of a type's path in the name of its text.
const DOT: &str = ".";

/// The values that no other version reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Marks {
    /// What goes over a socket, and only to a program of the same build.
    socket: BTreeSet<Socket>,
    /// What stands in a file whose name another form changes.
    named: BTreeSet<NamedBy>,
}

/// The types that an `impl` of a trait names as its own.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Socket {
    /// The trait's path.
    #[serde(rename = "trait")]
    by: String,
}

/// A type, with all that only it holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedBy {
    /// Its path.
    #[serde(rename = "type")]
    of: String,
    /// The path of the constant in the name of its file.
    by: String,
}

/// What the name of a file is made of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    value: String,
    /// The files and folders that the build script names which gives it; none where the code gives it.
    made_of: Option<BTreeSet<String>>,
}

/// A text that an older version wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Text {
    file: String,
    /// Its values, each as it is written.
    values: Vec<String>,
    /// The first test that names it, of those that run.
    test: Option<String>,
}

/// What a commit tells of the values that serde writes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Kept {
    marks: Marks,
    /// The types that lie in each one that serde writes or reads.
    holds: BTreeMap<String, BTreeSet<String>>,
    /// The types that the code gives to serde.
    passed: BTreeSet<Passed>,
    /// The constants that `marks` name.
    constants: BTreeMap<String, Mark>,
    /// The older texts, by the type's path.
    texts: BTreeMap<String, Vec<Text>>,
}

/// What the texts of a commit tell of one type as it stood before.
pub(crate) struct Older<'k> {
    /// Why no text can show what a change does to it.
    beyond: Option<&'static str>,
    /// Each text, with what its values say: those that say the same once.
    texts: Vec<(&'k Text, BTreeSet<Told>)>,
}

/// Whether a text of an older version shows what a change does to it.
pub(crate) enum Proof {
    /// This test reads one.
    By(String),
    /// None does, though one could: what is missing.
    Lacking(Lack),
    /// No text can: this is why.
    Beyond(&'static str),
}

/// What is missing for a proof.
pub(crate) enum Lack {
    /// Any text of the type.
    Text,
    /// A value that meets the break in those that are there, in words.
    Value(String),
    /// A test that reads this file, which has one.
    Test(String),
}

impl Marks {
    /// Those of the commit of `files`; none where it has no such file.
    fn at(files: &Files<'_>) -> Result<Marks, BuildError> {
        let texts = files.texts_within([MARKS], MOST_TEXT)?;
        let texts = texts.ok_or(BuildError::TooMuch)?;
        let marks = texts.get(MARKS).map(|marks| toml::from_str(marks));
        marks
            .transpose()
            .map(Option::unwrap_or_default)
            .map_err(BuildError::Marks)
    }
}

impl Kept {
    /// What the `compiled` crates and the `files` of a commit tell, whose build scripts read what `tests` says.
    pub(crate) fn of(
        compiled: &Compiled,
        files: &Files<'_>,
        tests: Option<&Tests>,
    ) -> Result<Kept, BuildError> {
        let marks = Marks::at(files)?;
        let facts = || compiled.facts.values().flatten();
        let mut holds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for carrier in facts().flat_map(|facts| &facts.carriers) {
            let held = holds.entry(carrier.path.clone()).or_default();
            held.extend(carrier.holds.iter().cloned());
        }
        let ours: BTreeSet<String> = holds.keys().cloned().collect();
        for held in holds.values_mut() {
            held.retain(|of| ours.contains(of));
        }
        let passed = facts().flat_map(|facts| &facts.passed);
        let passed = passed.filter(|one| ours.contains(&one.path)).cloned();
        let named: BTreeSet<&str> =
            marks.named.iter().map(|one| one.by.as_str()).collect();
        let constants = facts().flat_map(|facts| &facts.constants);
        let constants = constants.filter(|one| named.contains(one.path.as_str()));
        let constants = constants.map(|one| (one.path.clone(), Mark::of(one, tests)));
        Ok(Kept {
            passed: passed.collect(),
            constants: constants.collect(),
            texts: Text::all(compiled, files)?,
            holds,
            marks,
        })
    }

    /// Whether no other version reads a value of `of`, which stood in this commit, once the change is in that gives `after`:
    /// it lies in what goes over a socket alone, or in a file that gets another name by the change. In doubt it is read.
    pub(crate) fn is_apart(&self, after: &Kept, of: &Stored) -> bool {
        let renamed: BTreeSet<&str> = self
            .marks
            .named
            .iter()
            .filter(|mark| {
                let both = (self.constants.get(&mark.by), after.constants.get(&mark.by));
                matches!(both, (Some(stood), Some(mark)) if stood.changes(mark, &of.file))
            })
            .map(|mark| mark.of.as_str())
            .collect();
        let held: BTreeSet<&str> = self
            .holds
            .iter()
            .flat_map(|(by, held)| held.iter().filter(move |of| *of != by))
            .map(String::as_str)
            .collect();
        let sockets: BTreeSet<&str> = self
            .marks
            .socket
            .iter()
            .map(|one| one.by.as_str())
            .collect();
        let mut given: BTreeMap<&str, bool> = BTreeMap::new();
        for one in &self.passed {
            let by_socket = one.by.as_deref().is_some_and(|by| sockets.contains(by));
            *given.entry(&one.path).or_insert(true) &= by_socket;
        }
        let read = self.holds.keys().map(String::as_str).filter(|of| {
            given
                .get(of)
                .map_or(!held.contains(of), |by_socket| !by_socket)
        });
        let over_sockets = given.iter().filter(|(_, by_socket)| **by_socket);
        let apart = over_sockets
            .map(|(of, _)| *of)
            .chain(renamed.iter().copied());
        let path = of.path.as_str();
        !self.reached(read, &renamed).contains(path)
            && self.reached(apart, &BTreeSet::new()).contains(path)
    }

    /// The types `from` with all that lies in them, but for those of `without` and what lies in these alone.
    fn reached<'k>(
        &'k self,
        from: impl Iterator<Item = &'k str>,
        without: &BTreeSet<&str>,
    ) -> BTreeSet<&'k str> {
        let mut next: Vec<&str> = from.collect();
        let mut reached = BTreeSet::new();
        while let Some(of) = next.pop() {
            if !without.contains(of) && reached.insert(of) {
                let held = self.holds.get(of).into_iter().flatten();
                next.extend(held.map(String::as_str));
            }
        }
        reached
    }

    /// What the texts of this commit tell of the type `stood`, as the version before wrote it.
    pub(crate) fn older(&self, stood: &Stored) -> Older<'_> {
        let beyond = if stood.told_by.iter().any(|told| told == "untagged") {
            Some("its kinds are told apart without their names")
        } else if stood.fields.iter().any(|field| field.flat.is_some()) {
            Some("the fields of another type stand among its own")
        } else {
            None
        };
        let texts = self.texts.get(&stood.path).filter(|_| beyond.is_none());
        let told = |text: &Text| {
            let values = text.values.iter();
            values
                .filter_map(|value| stood.told(serde_json::from_str(value).ok()?))
                .collect()
        };
        let texts = texts.into_iter().flatten().map(|text| (text, told(text)));
        Older {
            beyond,
            texts: texts.collect(),
        }
    }
}

impl Older<'_> {
    /// Whether a test reads a value that `broken` is about.
    pub(crate) fn shows(&self, broken: &Broken) -> Proof {
        if let Some(why) = self.beyond {
            return Proof::Beyond(why);
        }
        let meets =
            |told: &BTreeSet<Told>| told.iter().any(|told| broken.is_met_by(told));
        let met: Vec<&Text> = self
            .texts
            .iter()
            .filter(|(_, told)| meets(told))
            .map(|(text, _)| *text)
            .collect();
        if let Some(test) = met.iter().find_map(|text| text.test.as_ref()) {
            return Proof::By(test.clone());
        }
        Proof::Lacking(match (met.first(), &self.texts[..]) {
            (Some(text), _) => Lack::Test(text.file.clone()),
            (None, []) => Lack::Text,
            // A stranger may lay any number of them.
            (None, [(first, _), more @ ..]) => {
                let others = match more.len() {
                    0 => " holds".to_owned(),
                    more => format!(" and {more} more hold"),
                };
                let (file, wants) = (&first.file, broken.wants());
                Lack::Value(format!(
                    "`{file}`{others} none of the version before {wants}"
                ))
            }
        })
    }
}

impl Mark {
    fn of(constant: &Constant, tests: Option<&Tests>) -> Mark {
        let made_of = || {
            let tests = tests?;
            let within = |folder: &str| {
                let below = constant.file.strip_prefix(folder);
                folder.is_empty() || below.is_some_and(|below| below.starts_with('/'))
            };
            let packages = tests.links.packages.iter();
            let own = packages.filter(|(folder, _)| within(folder));
            let (folder, home) = own.max_by_key(|(folder, _)| folder.len())?;
            let read = tests.scripts.get(&home.name)?.iter().map(|read| &read.path);
            // Its whole package stands there for a script that names no file.
            let named = read.filter(|path| *path != folder && !path.is_empty());
            Some(named.cloned().collect())
        };
        Mark {
            value: constant.value.clone(),
            made_of: constant.built.then(|| made_of().unwrap_or_default()),
        }
    }

    /// Whether a change of `file` that leaves `after` in its place gives the file another name: a digest is made anew of what
    /// its build script reads.
    fn changes(&self, after: &Mark, file: &str) -> bool {
        match (&self.made_of, &after.made_of) {
            (Some(_), Some(read)) => read.iter().any(|path| {
                let below = file.strip_prefix(path.as_str());
                below.is_some_and(|below| below.is_empty() || below.starts_with('/'))
            }),
            (None, None) => self.value != after.value,
            _ => false,
        }
    }
}

impl Text {
    /// Those of a commit's `files`, each by the path of the type that its name tells.
    fn all(
        compiled: &Compiled,
        files: &Files<'_>,
    ) -> Result<BTreeMap<String, Vec<Text>>, BuildError> {
        let paths = files.paths()?;
        let named = paths.iter().filter_map(|path| {
            let (above, name) = path.rsplit_once(TEXTS)?;
            let is_folder = above.is_empty() || above.ends_with('/');
            let name = ENDINGS.iter().find_map(|end| name.strip_suffix(end))?;
            (is_folder && !name.contains('/')).then(|| (path, name.replace(DOT, "::")))
        });
        let named: Vec<(&String, String)> = named.collect();
        if named.is_empty() {
            return Ok(BTreeMap::new());
        }
        let texts = files
            .texts_within(named.iter().map(|(path, _)| path.as_str()), MOST_OLDER)?;
        let mut texts = texts.ok_or(BuildError::MuchOlder)?;
        let readers = compiled.facts.values().flatten();
        let readers: BTreeSet<&Reader> =
            readers.flat_map(|facts| &facts.readers).collect();
        let mut first: BTreeMap<&str, &str> = BTreeMap::new();
        for reader in readers {
            if let Some((_, name)) = reader.names.rsplit_once(Reader::FOLDER) {
                first.entry(name).or_insert(&reader.test);
            }
        }
        let mut all: BTreeMap<String, Vec<Text>> = BTreeMap::new();
        for (path, of) in named {
            let Some(text) = texts.remove(path) else {
                continue;
            };
            let values = match path.ends_with(ENDINGS[0]) {
                true => vec![text],
                false => text.lines().map(str::to_owned).collect(),
            };
            let name = path.rsplit('/').next().unwrap_or(path);
            let test = first.get(name).map(|test| (*test).to_owned());
            let file = path.clone();
            all.entry(of).or_default().push(Text { file, values, test });
        }
        Ok(all)
    }
}

/// A value of JSON, as far as it tells a type.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Word(String),
    List(Vec<Written>),
    Fields(BTreeMap<String, Written>),
    Other(IgnoredAny),
}

/// What a value says of its type.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Told {
    /// Its kind, by the name as it is written; none of a type without kinds.
    pub(crate) kind: Option<String>,
    /// The names of its fields.
    pub(crate) fields: BTreeSet<String>,
}

/// A type that a value is held against.
trait Fits {
    /// What `written` says; none where the type writes no such value.
    fn told(&self, written: Written) -> Option<Told>;

    /// The text behind `word` among what tells the kinds of the type apart.
    fn tag(&self, word: &str) -> Option<&str>;
}

impl Fits for Stored {
    fn told(&self, written: Written) -> Option<Told> {
        let (kind, inner) = match (self.tag("tag "), written) {
            (Some(tag), Written::Fields(mut fields)) => {
                let kind = match fields.remove(tag)? {
                    Written::Word(kind) => kind,
                    _ => return None,
                };
                let inner = match self.tag("content ") {
                    Some(content) => fields.remove(content),
                    None => Some(Written::Fields(fields)),
                };
                (Some(kind), inner)
            }
            (Some(_), _) => return None,
            (None, written) if self.kinds.is_empty() => (None, Some(written)),
            (None, Written::Word(kind)) => (Some(kind), None),
            (None, Written::Fields(fields)) if fields.len() == 1 => {
                let (kind, inner) = fields.into_iter().next()?;
                (Some(kind), Some(inner))
            }
            _ => return None,
        };
        let kind = kind.filter(|_| !self.kinds.is_empty());
        if let Some(kind) = &kind {
            self.kinds.iter().find(|known| known.writes == *kind)?;
        }
        let own = self.fields.iter().filter(|field| field.kind == kind);
        let own: Vec<&StoredField> = own.collect();
        let is_unnamed = own
            .iter()
            .all(|field| field.name.writes.parse::<usize>().is_ok());
        let fields: BTreeSet<String> = match inner {
            None => BTreeSet::new(),
            // A type with one field that has no name is written as that alone.
            Some(_) if is_unnamed && own.len() == 1 => ["0".to_owned()].into(),
            Some(Written::List(all)) if is_unnamed => {
                (0..all.len()).map(|at| at.to_string()).collect()
            }
            Some(Written::Fields(fields)) => fields.into_keys().collect(),
            Some(_) => return None,
        };
        let has = |field: &StoredField| fields.contains(&field.name.writes);
        let is_known = |name: &String| own.iter().any(|field| field.name.writes == *name);
        let fits = own
            .iter()
            .filter(|field| field.required)
            .all(|field| has(field))
            && fields.iter().all(is_known);
        fits.then_some(Told { kind, fields })
    }

    fn tag(&self, word: &str) -> Option<&str> {
        self.told_by.iter().find_map(|told| told.strip_prefix(word))
    }
}

//! The constants of Rust whose values stand in another one too.

use co_facts::{
    Find,
    Written,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeSet,
        HashMap,
        HashSet,
    },
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
};

/// The lint's name.
const LINT: &str = "value-written-twice";
/// The shortest value that is looked at, without the quotes of a text: what is shorter stands anywhere.
const SHORTEST: usize = 4;
/// The most letters of a value that are told.
const TOLD: usize = 40;

/// A constant whose value is written out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Constant {
    /// Its file.
    file: String,
    /// The line of its name, from 1.
    line: u32,
    /// Its name, behind that of the type it belongs to.
    name: String,
    /// What two of the same value have in common.
    mark: u64,
    /// How its value begins.
    begins: String,
    /// Whether the value alone says that two mean the same: a number or a single word stands in many places by chance.
    speaks: bool,
}

impl Constant {
    /// That of `written`; none where its value is a short one.
    fn of(written: &Written) -> Option<Constant> {
        let value = written.value.as_str();
        // From the first quote to the last one: no sign of a list, nor the letter before a text of bytes.
        let quoted = value.split_once('"');
        let quoted = quoted.and_then(|(_, behind)| behind.rsplit_once('"'));
        let bare = quoted.map_or(value, |(text, _)| text);
        if bare.chars().count() < SHORTEST {
            return None;
        }
        let mut mark = DefaultHasher::new();
        value.hash(&mut mark);
        Some(Constant {
            file: written.file.clone(),
            line: written.line,
            name: written.name.clone(),
            mark: mark.finish(),
            begins: value.chars().take(TOLD).collect(),
            speaks: written.has_text && !bare.chars().all(char::is_alphabetic),
        })
    }

    /// Its name without its type.
    fn own_name(&self) -> &str {
        self.name.rsplit("::").next().unwrap_or(&self.name)
    }

    /// Whether `other` of the same value says the same. Where the value does not tell, a name of several words does: one
    /// word, such as `LIMIT`, is the name of many things.
    fn repeats(&self, other: &Constant) -> bool {
        let is_other = (&self.file, &self.name) != (&other.file, &other.name);
        let name = self.own_name();
        let is_named = name == other.own_name() && name.contains('_');
        is_other && self.mark == other.mark && (self.speaks || is_named)
    }

    /// Its place, by which two that a change brings have an order.
    fn place(&self) -> (&str, u32) {
        (&self.file, self.line)
    }

    /// The find that says that `other` has its value too.
    fn find(&self, other: &Constant) -> Find {
        Find {
            file: self.file.clone(),
            line: self.line,
            lint: LINT.to_owned(),
            key: self.name.clone(),
            says: format!(
                "`{}` is `{}`, and so is `{}` at {}:{}",
                self.name, self.begins, other.name, other.file, other.line
            ),
        }
    }
}

/// The constants of a repository's Rust whose values are written out, but for those of tests.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Doubles(Vec<Constant>);

impl Doubles {
    /// Those of `written`, each once.
    pub(crate) fn among<'w>(written: impl Iterator<Item = &'w Written>) -> Doubles {
        // A crate is compiled once more with its own tests.
        let written: BTreeSet<&Written> = written.collect();
        Doubles(written.into_iter().filter_map(Constant::of).collect())
    }

    /// Each file that holds one.
    pub(crate) fn files(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|one| one.file.as_str())
    }

    /// The texts of each that others wrote.
    pub(crate) fn texts_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.0
            .iter_mut()
            .flat_map(|one| [&mut one.name, &mut one.begins])
    }

    /// Those that a change writes down though their value stands in a constant already, where `before` stood without it. One
    /// that moved or got another name is none. The other one's file has to be one that `is_known`, and its own one that
    /// `is_asked` about. Of two that the change brings the later one asks.
    pub(crate) fn added(
        &self,
        before: &Doubles,
        is_known: &dyn Fn(&str) -> bool,
        is_asked: &dyn Fn(&str) -> bool,
    ) -> Vec<Find> {
        let (had, has) = (before.by_value(), self.by_value());
        let stood: HashSet<(&str, &str, u64)> = before
            .0
            .iter()
            .map(|one| (one.file.as_str(), one.name.as_str(), one.mark))
            .collect();
        let times = |of: &HashMap<u64, Vec<&Constant>>, one: &Constant| {
            of.get(&one.mark).map_or(0, Vec::len)
        };
        let is_new = |one: &Constant| {
            !stood.contains(&(&one.file, &one.name, one.mark))
                && times(&has, one) > times(&had, one)
        };
        let new = self
            .0
            .iter()
            .filter(|one| is_asked(&one.file) && is_new(one));
        let finds = new.filter_map(|one| {
            let others = has.get(&one.mark).into_iter().flatten();
            let others = others.filter(|other| {
                one.repeats(other)
                    && is_known(&other.file)
                    && (!is_new(other) || other.place() < one.place())
            });
            let other = others.min_by_key(|other| {
                (other.own_name() != one.own_name(), other.place())
            })?;
            Some(one.find(other))
        });
        finds.collect()
    }

    /// Those of each value.
    fn by_value(&self) -> HashMap<u64, Vec<&Constant>> {
        let mut by_value: HashMap<u64, Vec<&Constant>> = HashMap::new();
        for one in &self.0 {
            by_value.entry(one.mark).or_default().push(one);
        }
        by_value
    }
}

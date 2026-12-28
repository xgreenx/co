//! What a change does to the form that serde stores a type in.

use co_facts::{
    Find,
    Stored,
    StoredField,
    StoredName,
};
use std::collections::{
    BTreeSet,
    HashMap,
};

/// The lint's name.
const LINT: &str = "stored-form";

/// Compares the stored types of two commits.
pub(crate) trait Changes: Sized {
    /// Where the form of a type changes so that the version before fails on what the one after writes, or the one after on
    /// what the version before wrote. A new kind passes, though the version before fails on it.
    fn changed(before: &[Self], after: &[Self]) -> Vec<Find>;

    /// What it does to a reader of `stood`, the same type before: one find for all of it.
    fn breaks(&self, stood: &Self) -> Option<Find>;
}

impl Changes for Stored {
    fn changed(before: &[Stored], after: &[Stored]) -> Vec<Find> {
        let stood: HashMap<&str, &Stored> =
            before.iter().map(|one| (one.path.as_str(), one)).collect();
        let both = after
            .iter()
            .filter_map(|one| Some((one, stood.get(one.path.as_str())?)));
        both.filter_map(|(one, stood)| one.breaks(stood)).collect()
    }

    fn breaks(&self, stood: &Stored) -> Option<Find> {
        let mut breaks = Breaks::default();
        if self.told_by != stood.told_by {
            breaks.add(self.line, Break::Tag, "tag");
        }
        for had in &stood.kinds {
            let own = self.kinds.iter().find(|kind| kind.reads(had));
            let is_known =
                own.is_some_and(|own| stood.kinds.iter().any(|had| had.reads(own)));
            if own.is_none() && !self.takes_any_kind {
                breaks.add(self.line, Break::LostKind, &had.writes);
            } else if own.is_some() && !is_known && !stood.takes_any_kind {
                breaks.add(self.line, Break::NewName, &had.writes);
            }
        }
        for (kind, stood_kind) in self.pairs(stood) {
            // What stands in the place of a flat field has names of its own, which nobody sees here.
            if self.flat_of(kind) == stood.flat_of(stood_kind) {
                let own = self.of_kind(kind);
                let had = stood.of_kind(stood_kind);
                breaks.come(&own, &had, stood.strict);
                breaks.go(self, &own, &had);
            }
        }
        breaks.find(self)
    }
}

/// The parts of a stored type.
trait Parts {
    /// Its kinds that `stood` had too, by the name of each here and there; the type itself where it has none.
    fn pairs<'s>(&'s self, stood: &'s Self) -> Vec<(Option<&'s str>, Option<&'s str>)>;

    /// The types whose fields stand in the place of a field of `kind`.
    fn flat_of(&self, kind: Option<&str>) -> BTreeSet<&str>;

    /// The fields of `kind` that stand under a name of their own.
    fn of_kind(&self, kind: Option<&str>) -> Vec<&StoredField>;
}

impl Parts for Stored {
    fn pairs<'s>(&'s self, stood: &'s Stored) -> Vec<(Option<&'s str>, Option<&'s str>)> {
        if self.kinds.is_empty() && stood.kinds.is_empty() {
            return vec![(None, None)];
        }
        let both = self.kinds.iter().filter_map(|kind| {
            let had = stood.kinds.iter().find(|had| kind.reads(had))?;
            Some((Some(kind.writes.as_str()), Some(had.writes.as_str())))
        });
        both.collect()
    }

    fn flat_of(&self, kind: Option<&str>) -> BTreeSet<&str> {
        let own = self
            .fields
            .iter()
            .filter(|field| field.kind.as_deref() == kind);
        own.filter_map(|field| field.flat.as_deref()).collect()
    }

    fn of_kind(&self, kind: Option<&str>) -> Vec<&StoredField> {
        self.fields
            .iter()
            .filter(|field| field.kind.as_deref() == kind && field.flat.is_none())
            .collect()
    }
}

/// A name that serde writes and reads.
trait Named {
    /// Whether it reads what `writer` writes.
    fn reads(&self, writer: &Self) -> bool;
}

impl Named for StoredName {
    fn reads(&self, writer: &StoredName) -> bool {
        self.reads.contains(&writer.writes)
    }
}

/// A field as a find names it.
trait Says {
    /// Its name, behind that of its kind.
    fn says(&self) -> String;
}

impl Says for StoredField {
    fn says(&self) -> String {
        match &self.kind {
            Some(kind) => format!("{kind}.{}", self.name.writes),
            None => self.name.writes.clone(),
        }
    }
}

/// How a change breaks a reader.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Break {
    /// A field has to be there that the version before does not write, or not always.
    Required,
    /// The version before refuses the field.
    Refused,
    /// A field is gone without which one of the two versions fails.
    LostField,
    /// A field is gone, and one of another name came.
    Renamed,
    /// A field or a kind is written under a name that the version before does not read.
    NewName,
    /// A kind is gone.
    LostKind,
    /// The kinds are told apart in another way.
    Tag,
}

impl Break {
    /// What it does with `names`.
    fn says(self, names: &str) -> String {
        match self {
            Break::Required => format!("needs {names}, which stored data may lack"),
            Break::Refused => format!("got {names}, which the version before refuses"),
            Break::LostField => {
                format!("lost {names}, which one of the two versions fails on")
            }
            Break::Renamed => format!("reads what stood as {names} no more"),
            Break::NewName => format!(
                "writes what stood as {names} under a name that the version before does not read"
            ),
            Break::LostKind => format!("reads the kind {names} no more"),
            Break::Tag => "tells its kinds apart in another way".to_owned(),
        }
    }
}

/// What a change breaks in one type.
#[derive(Default)]
struct Breaks {
    /// Each with its line and the name that it is about.
    all: Vec<(Break, u32, String)>,
}

impl Breaks {
    fn add(&mut self, line: u32, how: Break, name: &str) {
        self.all.push((how, line, name.to_owned()));
    }

    /// Adds what comes with the fields `own`, where those before were `had`, in a type that refused what it did not know
    /// where it was `strict`.
    fn come(&mut self, own: &[&StoredField], had: &[&StoredField], strict: bool) {
        for field in own {
            let stood = had.iter().find(|had| field.name.reads(&had.name));
            let is_known = had.iter().any(|had| had.name.reads(&field.name));
            if field.required && stood.is_none_or(|had| !had.required) {
                self.add(field.line, Break::Required, &field.says());
            }
            match stood {
                Some(had) if !is_known => {
                    self.add(field.line, Break::NewName, &had.says())
                }
                None if strict && !is_known && !field.required => {
                    self.add(field.line, Break::Refused, &field.says())
                }
                _ => {}
            }
        }
    }

    /// Adds what goes with those of `had` that none of `own`, the fields of the type `of`, reads.
    fn go(&mut self, of: &Stored, own: &[&StoredField], had: &[&StoredField]) {
        let has_new = own
            .iter()
            .any(|field| !had.iter().any(|had| field.name.reads(&had.name)));
        let gone = had
            .iter()
            .filter(|had| !own.iter().any(|field| field.name.reads(&had.name)));
        for had in gone {
            if had.required || of.strict {
                self.add(of.line, Break::LostField, &had.says());
            } else if has_new {
                // Its value is lost without a word where another name took its place.
                self.add(of.line, Break::Renamed, &had.says());
            }
        }
    }

    /// The find that names them all, for the type `of`; none where nothing breaks.
    fn find(mut self, of: &Stored) -> Option<Find> {
        self.all.sort();
        let line = self.all.iter().map(|(_, line, _)| *line).min()?;
        let says: Vec<String> = self
            .all
            .chunk_by(|(one, ..), (next, ..)| one == next)
            .map(|same| {
                let names: Vec<String> =
                    same.iter().map(|(.., name)| format!("`{name}`")).collect();
                same[0].0.says(&names.join(", "))
            })
            .collect();
        let names: Vec<&str> = self.all.iter().map(|(.., name)| name.as_str()).collect();
        let name = of.path.rsplit("::").next().unwrap_or(&of.path);
        Some(Find {
            file: of.file.clone(),
            line,
            lint: LINT.to_owned(),
            key: format!("{name}::{}", names.join(",")),
            says: format!("`{name}` {}", says.join(", and ")),
        })
    }
}

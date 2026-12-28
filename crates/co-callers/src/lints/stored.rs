//! What a change does to the form that serde stores a type in.

use co_facts::{
    Find,
    Stored,
    StoredField,
    StoredKind,
};
use std::collections::HashMap;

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
        if self.case != stood.case {
            breaks.add(self.line, Break::Case, "case");
        }
        let lost = stood
            .kinds
            .iter()
            .filter(|had| !self.kinds.iter().any(|kind| kind.reads(&had.name)));
        for kind in lost.filter(|_| !self.takes_any_kind) {
            breaks.add(self.line, Break::LostKind, &kind.name);
        }
        for (kind, stood_kind) in self.pairs(stood) {
            let own = self.of_kind(kind);
            let had = stood.of_kind(stood_kind);
            // What stands in the place of a flat field has names of its own, which nobody sees here.
            let is_flat = own.iter().chain(&had).any(|field| field.flat);
            let new: Vec<&StoredField> = own
                .iter()
                .filter(|field| !had.iter().any(|had| field.reads(&had.name)))
                .copied()
                .collect();
            for field in &new {
                if field.required && !is_flat {
                    breaks.add(field.line, Break::Required, &field.says());
                } else if stood.strict && !field.flat {
                    breaks.add(field.line, Break::Refused, &field.says());
                }
            }
            for had in had.iter().filter(|_| !is_flat) {
                match own.iter().find(|field| field.reads(&had.name)) {
                    Some(field) if field.required && !had.required => {
                        breaks.add(field.line, Break::Required, &field.says())
                    }
                    Some(_) => {}
                    None if had.required || self.strict => {
                        breaks.add(self.line, Break::LostField, &had.says())
                    }
                    // Its value is lost without a word where another name took its place.
                    None if !new.is_empty() => {
                        breaks.add(self.line, Break::Renamed, &had.says())
                    }
                    None => {}
                }
            }
        }
        breaks.find(self)
    }
}

/// The parts of a stored type.
trait Parts {
    /// Its kinds that `stood` had too, by the name of each here and there; the type itself where it has none.
    fn pairs<'s>(&'s self, stood: &'s Self) -> Vec<(Option<&'s str>, Option<&'s str>)>;

    /// The fields of `kind`.
    fn of_kind(&self, kind: Option<&str>) -> Vec<&StoredField>;
}

impl Parts for Stored {
    fn pairs<'s>(&'s self, stood: &'s Stored) -> Vec<(Option<&'s str>, Option<&'s str>)> {
        if self.kinds.is_empty() && stood.kinds.is_empty() {
            return vec![(None, None)];
        }
        let both = self.kinds.iter().filter_map(|kind| {
            let had = stood.kinds.iter().find(|had| kind.reads(&had.name))?;
            Some((Some(kind.name.as_str()), Some(had.name.as_str())))
        });
        both.collect()
    }

    fn of_kind(&self, kind: Option<&str>) -> Vec<&StoredField> {
        self.fields
            .iter()
            .filter(|field| field.kind.as_deref() == kind)
            .collect()
    }
}

/// A name that serde writes and reads.
trait Named {
    /// Whether what is stored as `name` is read by it.
    fn reads(&self, name: &str) -> bool;
}

impl Named for str {
    /// Serde's cases differ in capitals and in what stands between words alone.
    fn reads(&self, name: &str) -> bool {
        let bare = |name: &str| name.replace(['_', '-'], "").to_lowercase();
        bare(self) == bare(name)
    }
}

impl Named for StoredKind {
    fn reads(&self, name: &str) -> bool {
        self.name.reads(name) || self.aliases.iter().any(|own| own.reads(name))
    }
}

impl Named for StoredField {
    fn reads(&self, name: &str) -> bool {
        self.name.reads(name) || self.aliases.iter().any(|own| own.reads(name))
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
            Some(kind) => format!("{kind}.{}", self.name),
            None => self.name.clone(),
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
    /// A kind is gone.
    LostKind,
    /// All names are written in another case.
    Case,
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
            Break::LostKind => format!("reads the kind {names} no more"),
            Break::Case => "writes its names in another case".to_owned(),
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

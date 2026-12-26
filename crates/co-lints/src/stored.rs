//! The types that are written and read again by serde, and what a change does to the form they are stored in.

use crate::{
    attributes::Attributes as _,
    change::Edited,
    find::Find,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
};
use syn::{
    Attribute,
    Field,
    Fields,
    File,
    ItemEnum,
    ItemMod,
    ItemStruct,
    Type,
    spanned::Spanned as _,
    visit::{
        self,
        Visit,
    },
};

impl Edited<'_> {
    /// Where the form of a stored type changes so that the version before and the one after may not read each other: a
    /// field that has to be there, any field where the version before refuses one it does not know, or a kind.
    pub(crate) fn stored_forms(&self) -> Result<Vec<Find>, String> {
        let (Some(before), Some(after)) = (self.before, self.after) else {
            return Ok(Vec::new());
        };
        if self.is_test() {
            return Ok(Vec::new());
        }
        let after = Forms::of(&Self::rust(after)?);
        // What a file held that did not read is not known, so nothing in it is called new.
        let Ok(before) = Self::rust(before) else {
            return Ok(Vec::new());
        };
        let before = Forms::of(&before);
        let both = after.0.iter().filter_map(|(name, form)| {
            let stood = before.0.get(name)?;
            Some((name.rsplit("::").next().unwrap_or(name), stood, form))
        });
        let mut finds: Vec<Find> = both
            .filter_map(|(name, stood, form)| form.since(name, stood))
            .collect();
        finds.sort_by_key(|find| find.line);
        Ok(finds)
    }
}

/// A type that serde writes and reads.
#[derive(Default)]
struct Form {
    /// Whether it refuses a field that it does not know.
    strict: bool,
    /// Whether it reads a kind that it does not know.
    takes_any_kind: bool,
    /// Its fields, those of a kind behind the kind's name.
    fields: BTreeMap<String, Stored>,
    /// The line of each of its kinds.
    kinds: BTreeMap<String, usize>,
}

/// A field that is stored.
struct Stored {
    line: usize,
    /// The kind it belongs to.
    kind: Option<String>,
    /// Whether the type does not read without it.
    required: bool,
}

impl Form {
    fn new(words: &BTreeSet<String>) -> Form {
        Form {
            strict: words.contains("deny_unknown_fields"),
            ..Form::default()
        }
    }

    /// Adds `fields`; none of them is required where the whole type has a default.
    fn takes(&mut self, fields: &Fields, kind: Option<&str>, has_default: bool) {
        for (at, field) in fields.iter().enumerate() {
            let words = field.attrs.words("serde");
            if words.contains("skip") {
                continue;
            }
            let name = field
                .ident
                .as_ref()
                .map_or_else(|| at.to_string(), ToString::to_string);
            let name = match kind {
                Some(kind) => format!("{kind}.{name}"),
                None => name,
            };
            let stored = Stored {
                line: field.ident.as_ref().map_or_else(
                    || field.span().start().line,
                    |name| name.span().start().line,
                ),
                kind: kind.map(str::to_owned),
                required: !has_default && field.is_required(&words),
            };
            self.fields.insert(name, stored);
        }
    }

    /// What it has and `stood`, the type `name` before, had not: one find at the first of it.
    fn since(&self, name: &str, stood: &Form) -> Option<Find> {
        let mut new = New::default();
        for (field, stored) in &self.fields {
            // All that a new kind has is new with it.
            let new_kind = |kind| !stood.kinds.contains_key(kind);
            if stood.fields.contains_key(field)
                || stored.kind.as_ref().is_some_and(new_kind)
            {
                continue;
            }
            if stored.required {
                new.required.insert(stored.line, field);
            } else if stood.strict {
                new.refused.insert(stored.line, field);
            }
        }
        if !stood.takes_any_kind {
            let kinds = self.kinds.iter();
            let kinds = kinds.filter(|(kind, _)| !stood.kinds.contains_key(*kind));
            new.kinds
                .extend(kinds.map(|(kind, line)| (*line, kind.as_str())));
        }
        new.find(name)
    }
}

/// What a type got, each by its line.
#[derive(Default)]
struct New<'f> {
    /// The fields that have to be there.
    required: BTreeMap<usize, &'f str>,
    /// Those that the version before refuses.
    refused: BTreeMap<usize, &'f str>,
    kinds: BTreeMap<usize, &'f str>,
}

impl New<'_> {
    /// The find that names them all, for the type `name`; none where it got nothing.
    fn find(&self, name: &str) -> Option<Find> {
        let parts = [
            ("the required field", &self.required, ""),
            (
                "the field",
                &self.refused,
                ", which the version before refuses",
            ),
            ("the kind", &self.kinds, ""),
        ];
        let got = parts.iter().filter(|(_, new, _)| !new.is_empty());
        let says: Vec<String> = got
            .map(|(what, new, then)| {
                let names: Vec<String> =
                    new.values().map(|name| format!("`{name}`")).collect();
                let many = if names.len() > 1 { "s" } else { "" };
                format!("{what}{many} {}{then}", names.join(", "))
            })
            .collect();
        let all = parts.iter().flat_map(|(_, new, _)| new.iter());
        let line = all.clone().map(|(line, _)| *line).min()?;
        let names: Vec<&str> = all.map(|(_, name)| *name).collect();
        Some(Find {
            line,
            key: format!("{name}::{}", names.join(",")),
            says: format!("`{name}` got {}", says.join(", and ")),
        })
    }
}

/// A field as serde reads it.
trait Reads {
    /// Whether serde refuses a value without it, by the `words` of its own attributes.
    fn is_required(&self, words: &BTreeSet<String>) -> bool;
}

impl Reads for Field {
    fn is_required(&self, words: &BTreeSet<String>) -> bool {
        let optional = matches!(&self.ty, Type::Path(path)
            if path.path.segments.last().is_some_and(|last| last.ident == "Option"));
        // A reader of its own is called for a value that is there alone.
        let read_apart = ["with", "deserialize_with"]
            .iter()
            .any(|word| words.contains(*word));
        let spared = ["default", "flatten", "skip_deserializing"]
            .iter()
            .any(|word| words.contains(*word));
        !spared && (!optional || read_apart)
    }
}

/// The stored types of a file by their names below its modules, without those for tests.
#[derive(Default)]
struct Forms(BTreeMap<String, Form>);

impl Forms {
    fn of(file: &File) -> Forms {
        let mut walk = Walk::default();
        walk.visit_file(file);
        walk.forms
    }
}

/// A walk through a file.
#[derive(Default)]
struct Walk {
    /// The modules around it.
    modules: Vec<String>,
    forms: Forms,
}

impl Walk {
    /// The words that serde reads at a type with `attributes`; none for a type that is not both written and read.
    fn stored(attributes: &[Attribute]) -> Option<BTreeSet<String>> {
        let derived = attributes.words("derive");
        let both = ["Serialize", "Deserialize"]
            .iter()
            .all(|word| derived.contains(*word));
        (both && !attributes.for_tests()).then(|| attributes.words("serde"))
    }

    fn keep(&mut self, name: &syn::Ident, form: Form) {
        let mut path = self.modules.clone();
        path.push(name.to_string());
        self.forms.0.insert(path.join("::"), form);
    }
}

impl<'ast> Visit<'ast> for Walk {
    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        if !item.attrs.for_tests() {
            self.modules.push(item.ident.to_string());
            visit::visit_item_mod(self, item);
            self.modules.pop();
        }
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        let Some(words) = Walk::stored(&item.attrs) else {
            return;
        };
        let mut form = Form::new(&words);
        form.takes(&item.fields, None, words.contains("default"));
        self.keep(&item.ident, form);
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        let Some(words) = Walk::stored(&item.attrs) else {
            return;
        };
        let mut form = Form::new(&words);
        for kind in &item.variants {
            let words = kind.attrs.words("serde");
            if words.contains("skip") {
                continue;
            }
            form.takes_any_kind |= words.contains("other");
            let name = kind.ident.to_string();
            form.takes(&kind.fields, Some(&name), false);
            form.kinds.insert(name, kind.ident.span().start().line);
        }
        self.keep(&item.ident, form);
    }
}

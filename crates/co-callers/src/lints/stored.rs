//! What a change does to the form that serde stores a type in.

use co_facts::{
    Find,
    Stored,
    StoredField,
};
use std::collections::{
    BTreeMap,
    HashMap,
};

/// The lint's name.
const LINT: &str = "stored-form";

/// Compares the stored types of two commits.
pub(crate) trait Changes: Sized {
    /// Where the form of a type changes so that the version before and the one after may not read each other: a field that
    /// has to be there, any field where the version before refuses one it does not know, or a kind.
    fn changed(before: &[Self], after: &[Self]) -> Vec<Find>;

    /// What it has and `stood`, the same type before, had not: one find at the first of it.
    fn since(&self, stood: &Self) -> Option<Find>;
}

impl Changes for Stored {
    fn changed(before: &[Stored], after: &[Stored]) -> Vec<Find> {
        let stood: HashMap<&str, &Stored> =
            before.iter().map(|one| (one.path.as_str(), one)).collect();
        let both = after
            .iter()
            .filter_map(|one| Some((one, stood.get(one.path.as_str())?)));
        both.filter_map(|(one, stood)| one.since(stood)).collect()
    }

    fn since(&self, stood: &Stored) -> Option<Find> {
        let had_kind = |kind: &str| stood.kinds.iter().any(|(had, _)| had == kind);
        let new = self.fields.iter().filter(|field| {
            let had =
                |one: &StoredField| (&one.name, &one.kind) == (&field.name, &field.kind);
            // All that a new kind has is new with it.
            !stood.fields.iter().any(had) && field.kind.as_deref().is_none_or(had_kind)
        });
        let mut got = New::default();
        for field in new {
            let name = match &field.kind {
                Some(kind) => format!("{kind}.{}", field.name),
                None => field.name.clone(),
            };
            if field.required {
                got.required.insert(field.line, name);
            } else if stood.strict {
                got.refused.insert(field.line, name);
            }
        }
        if !stood.takes_any_kind {
            let kinds = self.kinds.iter().filter(|(kind, _)| !had_kind(kind));
            got.kinds
                .extend(kinds.map(|(kind, line)| (*line, kind.clone())));
        }
        got.find(self)
    }
}

/// What a type got, each by its line.
#[derive(Default)]
struct New {
    /// The fields that have to be there.
    required: BTreeMap<u32, String>,
    /// Those that the version before refuses.
    refused: BTreeMap<u32, String>,
    kinds: BTreeMap<u32, String>,
}

impl New {
    /// The find that names them all, for the type `of`; none where it got nothing.
    fn find(&self, of: &Stored) -> Option<Find> {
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
        let all = || parts.iter().flat_map(|(_, new, _)| new.iter());
        let line = all().map(|(line, _)| *line).min()?;
        let names: Vec<&str> = all().map(|(_, name)| name.as_str()).collect();
        let name = of.path.rsplit("::").next().unwrap_or(&of.path);
        Some(Find {
            file: of.file.clone(),
            line,
            lint: LINT.to_owned(),
            key: format!("{name}::{}", names.join(",")),
            says: format!("`{name}` got {}", says.join(", and ")),
        })
    }
}

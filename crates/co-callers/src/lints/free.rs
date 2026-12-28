//! Which free functions belong on the type of their first parameter: what holds a value alone, such as a text or a list,
//! has no methods of ours.

use co_facts::{
    Find,
    Free,
    Held,
};
use serde::{
    Deserialize,
    Deserializer,
    de::Error as _,
};
use std::collections::BTreeSet;

use crate::facts::{
    crate_of,
    last,
};

/// What a project says of a type where its form tells it wrongly.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TypeRow {
    /// Its crate and its name: `sqlx_core::PgRow`.
    #[serde(deserialize_with = "crate_and_name")]
    name: (String, String),
    /// Whether it holds a value alone.
    value: bool,
    /// Why.
    #[serde(deserialize_with = "reason")]
    why: String,
}

/// A type's crate and name, with `_` for each `-` of the crate's.
fn crate_and_name<'de, D: Deserializer<'de>>(
    found: D,
) -> Result<(String, String), D::Error> {
    let written = String::deserialize(found)?;
    match written.split_once("::") {
        Some((of, name)) if !of.is_empty() && !name.is_empty() && !name.contains(':') => {
            Ok((of.replace('-', "_"), name.to_owned()))
        }
        _ => Err(D::Error::custom(format!(
            "`{written}` is no type: write `<crate>::<name>`, without the modules between"
        ))),
    }
}

/// A reason, which says something.
fn reason<'de, D: Deserializer<'de>>(found: D) -> Result<String, D::Error> {
    let why = String::deserialize(found)?;
    match why.trim().is_empty() {
        true => Err(D::Error::custom("`why` is empty")),
        false => Ok(why),
    }
}

/// What tells the types that hold a value alone.
pub(crate) struct Values<'a> {
    /// The crates of the project: none of their types is one.
    pub(crate) own: BTreeSet<&'a str>,
    /// The project's rows, which count before all else.
    pub(crate) rows: &'a [TypeRow],
}

impl Values<'_> {
    /// Whether `held` is one.
    fn has(&self, held: &Held) -> bool {
        let (of, name) = (crate_of(&held.path), last(&held.path));
        let row = self
            .rows
            .iter()
            .find(|row| row.name.0 == of && row.name.1 == name);
        row.map_or(held.is_value && !self.own.contains(of), |row| row.value)
    }

    /// What the lint says of `free`; none where it is right as it is.
    pub(crate) fn finds(&self, free: &Free) -> Option<Find> {
        Some(Find {
            file: free.file.clone(),
            line: free.line,
            lint: "free-function".to_owned(),
            key: format!("fn {}", free.name),
            says: free.belongs(|held| self.has(held))?,
        })
    }
}

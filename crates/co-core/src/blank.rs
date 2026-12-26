//! An optional field that a log or the board holds as `""` when it has none.

use serde::{
    Deserialize,
    Deserializer,
    Serializer,
    de::Error,
};
use std::{
    fmt,
    str::FromStr,
};

/// The field as its text, `""` for none.
pub fn serialize<T: fmt::Display, S: Serializer>(
    value: &Option<T>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(value) => serializer.collect_str(value),
        None => serializer.serialize_str(""),
    }
}

/// The field its text gives, none for `""`.
pub fn deserialize<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: FromStr<Err: fmt::Display>,
    D: Deserializer<'de>,
{
    match String::deserialize(deserializer)?.as_str() {
        "" => Ok(None),
        text => text.parse().map(Some).map_err(D::Error::custom),
    }
}

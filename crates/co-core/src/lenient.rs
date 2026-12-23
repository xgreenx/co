//! Fields of another program's JSON that read as absent when their shape is unexpected, and values read only from a
//! JSON object.

use std::fmt;
use std::marker::PhantomData;

use serde::Deserialize;
use serde::de::value::MapAccessDeserializer;
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};

/// A field of another program's file: read when it has the expected shape, absent when it is missing, null or
/// anything else, so a format change drops one field instead of the whole line.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Lenient<T> {
    /// The field had the expected shape.
    Read(T),
    /// The field was null or of another shape.
    Other(IgnoredAny),
}

impl<T> Default for Lenient<T> {
    fn default() -> Self {
        Self::Other(IgnoredAny)
    }
}

impl<T> Lenient<T> {
    /// The value, when the field had the expected shape.
    pub fn get(&self) -> Option<&T> {
        match self {
            Self::Read(value) => Some(value),
            Self::Other(_) => None,
        }
    }

    /// The value, owned, when the field had the expected shape.
    pub fn into_option(self) -> Option<T> {
        match self {
            Self::Read(value) => Some(value),
            Self::Other(_) => None,
        }
    }
}

impl<'de, T: Deserialize<'de>> Lenient<T> {
    /// For `deserialize_with` on an `Option`: the value, none when the field is null or of another shape.
    pub(crate) fn option<D: Deserializer<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
        Lenient::deserialize(deserializer).map(Lenient::into_option)
    }
}

/// A value read only from a JSON object; a list or any other value is refused, where a struct would take a list.
#[derive(Debug)]
pub struct Object<T>(pub T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

struct ObjectVisitor<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
    type Value = Object<T>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        T::deserialize(MapAccessDeserializer::new(map)).map(Object)
    }
}

//! What the JSON body of a call says, once its escapes are read.

use std::fmt;

use serde::de::{
    Deserialize,
    Deserializer,
    MapAccess,
    SeqAccess,
    Visitor,
};

/// Each name and text of a JSON document in its order, one that stands twice there twice.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Said(pub Vec<String>);

/// Reads any value for its texts.
struct Texts;

impl Said {
    /// Those of `body`.
    pub(crate) fn of(body: &[u8]) -> Result<Said, serde_json::Error> {
        serde_json::from_slice(body)
    }

    /// Whether `body` opens as an object or a list does.
    pub(crate) fn opens(body: &[u8]) -> bool {
        matches!(body.trim_ascii_start().first(), Some(b'{' | b'['))
    }
}

impl<'de> Deserialize<'de> for Said {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Said, D::Error> {
        deserializer.deserialize_any(Texts)
    }
}

impl<'de> Visitor<'de> for Texts {
    type Value = Said;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_str<E>(self, text: &str) -> Result<Said, E> {
        Ok(Said(vec![text.to_owned()]))
    }

    fn visit_bool<E>(self, _: bool) -> Result<Said, E> {
        Ok(Said::default())
    }

    fn visit_i64<E>(self, _: i64) -> Result<Said, E> {
        Ok(Said::default())
    }

    fn visit_u64<E>(self, _: u64) -> Result<Said, E> {
        Ok(Said::default())
    }

    fn visit_f64<E>(self, _: f64) -> Result<Said, E> {
        Ok(Said::default())
    }

    fn visit_unit<E>(self) -> Result<Said, E> {
        Ok(Said::default())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Said, A::Error> {
        let mut texts = Vec::new();
        while let Some(Said(said)) = list.next_element()? {
            texts.extend(said);
        }
        Ok(Said(texts))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut object: A) -> Result<Said, A::Error> {
        let mut texts = Vec::new();
        while let Some((name, Said(said))) = object.next_entry::<String, Said>()? {
            texts.push(name);
            texts.extend(said);
        }
        Ok(Said(texts))
    }
}

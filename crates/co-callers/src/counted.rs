//! How long the lists of a text may be that another machine wrote: they are counted before anything holds them.

use std::fmt;

use serde::{
    Deserialize,
    Deserializer,
    de::{
        Error,
        IgnoredAny,
        MapAccess,
        SeqAccess,
        Visitor,
    },
};

/// The most entries of one list or one map. The longest of a workspace with 25 crates, its pieces of code, has 52,000.
const MOST: usize = 500_000;

/// A text of which no list and no map is longer than [`MOST`], however deep it stands and whether or not anybody reads it. It
/// holds nothing of the text.
pub(crate) struct Counted;

impl<'de> Deserialize<'de> for Counted {
    fn deserialize<D: Deserializer<'de>>(text: D) -> Result<Counted, D::Error> {
        text.deserialize_any(Counting)
    }
}

struct Counting;

impl Counting {
    /// Refuses one entry more where `count` stand before it.
    fn another<E: Error>(count: &mut usize) -> Result<(), E> {
        *count += 1;
        match *count > MOST {
            true => Err(E::custom(format_args!(
                "one of its lists has more than {MOST} entries"
            ))),
            false => Ok(()),
        }
    }
}

impl<'de> Visitor<'de> for Counting {
    type Value = Counted;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value of JSON")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Counted, A::Error> {
        let mut count = 0;
        while let Some(Counted) = seq.next_element()? {
            Counting::another(&mut count)?;
        }
        Ok(Counted)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Counted, A::Error> {
        let mut count = 0;
        while let Some((IgnoredAny, Counted)) = map.next_entry()? {
            Counting::another(&mut count)?;
        }
        Ok(Counted)
    }

    fn visit_str<E: Error>(self, _: &str) -> Result<Counted, E> {
        Ok(Counted)
    }

    fn visit_u64<E: Error>(self, _: u64) -> Result<Counted, E> {
        Ok(Counted)
    }

    fn visit_i64<E: Error>(self, _: i64) -> Result<Counted, E> {
        Ok(Counted)
    }

    fn visit_f64<E: Error>(self, _: f64) -> Result<Counted, E> {
        Ok(Counted)
    }

    fn visit_bool<E: Error>(self, _: bool) -> Result<Counted, E> {
        Ok(Counted)
    }

    fn visit_unit<E: Error>(self) -> Result<Counted, E> {
        Ok(Counted)
    }
}

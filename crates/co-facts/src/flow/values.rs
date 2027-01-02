//! The values of a write or a call.

use super::{
    Value,
    purse,
};
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    Serializer,
    de::{
        SeqAccess,
        Visitor,
    },
};
use std::{
    fmt::{
        self,
        Formatter,
    },
    marker::PhantomData,
    ops::Deref,
    slice,
};

/// Values in a row. Nearly every write has one alone, which lies here itself and not in a list of its own.
#[derive(Clone, Debug)]
pub struct Values<T>(Of<T>);

#[derive(Clone, Debug)]
enum Of<T> {
    One(Value<T>),
    All(Box<[Value<T>]>),
}

impl<T> Values<T> {
    /// They, in their order.
    pub fn as_slice(&self) -> &[Value<T>] {
        match &self.0 {
            Of::One(one) => slice::from_ref(one),
            Of::All(all) => all,
        }
    }
}

impl<T> Deref for Values<T> {
    type Target = [Value<T>];

    fn deref(&self) -> &[Value<T>] {
        self.as_slice()
    }
}

impl<'v, T> IntoIterator for &'v Values<T> {
    type Item = &'v Value<T>;
    type IntoIter = slice::Iter<'v, Value<T>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T> FromIterator<Value<T>> for Values<T> {
    fn from_iter<I: IntoIterator<Item = Value<T>>>(values: I) -> Self {
        let mut values = values.into_iter();
        Self(match (values.next(), values.next()) {
            (Some(one), None) => Of::One(one),
            (first, second) => {
                Of::All(first.into_iter().chain(second).chain(values).collect())
            }
        })
    }
}

impl<T> From<Vec<Value<T>>> for Values<T> {
    fn from(values: Vec<Value<T>>) -> Self {
        values.into_iter().collect()
    }
}

impl<T: Serialize> Serialize for Values<T> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.as_slice().serialize(to)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Values<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        from.deserialize_seq(Read(PhantomData))
    }
}

struct Read<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for Read<T> {
    type Value = Values<T>;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("a list of values")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut parts: A) -> Result<Values<T>, A::Error> {
        let Some(first) = parts.next_element()? else {
            return Ok(Values(Of::All(Box::default())));
        };
        let Some(second) = parts.next_element()? else {
            return Ok(Values(Of::One(first)));
        };
        let all = purse::rest(vec![first, second], parts)?;
        Ok(Values(Of::All(all.into())))
    }
}

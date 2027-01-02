//! How much memory may go into what is read of a file. A list of a file's bytes may hold as many parts as it has bytes, and each
//! part takes up to some hundred bytes once it is read.

use super::NoFacts;
use serde::{
    Deserialize,
    Deserializer,
    de::{
        Error,
        SeqAccess,
        Visitor,
    },
};
use std::{
    cell::Cell,
    fmt::{
        self,
        Formatter,
    },
    marker::PhantomData,
};

/// How many bytes the lists and the boxed values may take that are read at once [`within`] it.
const MOST: usize = 256 * 1024 * 1024;

/// For how many parts of a list there is room before the first is read.
const READY: usize = 64;

/// What they may still take.
#[derive(Clone, Copy)]
enum Left {
    /// As much as they need: whoever wrote the bytes is trusted, or they were looked at before.
    All,
    /// This many bytes.
    Bytes(usize),
    /// Nothing: one of them asked for more than there was.
    Over,
}

impl Left {
    fn without(self, bytes: usize) -> Left {
        match self {
            Left::Bytes(left) => left.checked_sub(bytes).map_or(Left::Over, Left::Bytes),
            left => left,
        }
    }
}

thread_local! {
    static LEFT: Cell<Left> = const { Cell::new(Left::All) };
}

/// What `read` makes of bytes, whose lists and boxed values may take [`MOST`] bytes together.
pub(crate) fn within<T>(
    read: impl FnOnce() -> postcard::Result<T>,
) -> Result<T, NoFacts> {
    LEFT.set(Left::Bytes(MOST));
    let read = read();
    let left = LEFT.replace(Left::All);
    read.map_err(|error| match left {
        Left::Over => NoFacts::TooMuch(MOST >> 20),
        Left::All | Left::Bytes(_) => NoFacts::Form(error),
    })
}

/// A list, for which the memory is there.
pub(crate) fn list<'de, D, T>(from: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    from.deserialize_seq(Parts(PhantomData))
}

/// A list that never grows, for which the memory is there.
pub(crate) fn fixed<'de, D, T>(from: D) -> Result<Box<[T]>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    list(from).map(Vec::into_boxed_slice)
}

/// `all` and the parts that are still to be read behind them, for which the memory is there.
pub(crate) fn rest<'de, A, T>(mut all: Vec<T>, mut parts: A) -> Result<Vec<T>, A::Error>
where
    A: SeqAccess<'de>,
    T: Deserialize<'de>,
{
    take(size_of::<T>() * all.len())?;
    // The bytes may name any length, so no more than this is made ready for it.
    all.reserve_exact(parts.size_hint().unwrap_or(0).min(READY));
    while let Some(part) = parts.next_element()? {
        take(size_of::<T>())?;
        all.push(part);
    }
    all.shrink_to_fit();
    Ok(all)
}

/// A value in a place of its own, for which the memory is there.
pub(crate) fn boxed<'de, D, T>(from: D) -> Result<Box<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let one = T::deserialize(from)?;
    take(size_of::<T>())?;
    Ok(Box::new(one))
}

/// Takes so many bytes of what is left.
fn take<E: Error>(bytes: usize) -> Result<(), E> {
    LEFT.set(LEFT.get().without(bytes));
    match LEFT.get() {
        Left::Over => Err(E::custom("it takes too much memory")),
        Left::All | Left::Bytes(_) => Ok(()),
    }
}

struct Parts<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for Parts<T> {
    type Value = Vec<T>;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("a list")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, parts: A) -> Result<Vec<T>, A::Error> {
        rest(Vec::new(), parts)
    }
}

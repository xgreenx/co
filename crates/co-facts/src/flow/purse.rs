//! How much memory may go into what is read of a file. A list of a file's bytes may hold as many parts as it has bytes, and each
//! part takes up to some hundred bytes once it is read.

use super::NoFacts;
use serde::{
    Deserialize,
    Deserializer,
    de::{
        Error as _,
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

/// How many bytes the lists may take that are read at once [`within`] it.
const MOST: usize = 256 * 1024 * 1024;

/// What the lists may still take.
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

/// What `read` makes of bytes, whose lists may take [`MOST`] bytes together.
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

struct Parts<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for Parts<T> {
    type Value = Vec<T>;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("a list")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut parts: A) -> Result<Vec<T>, A::Error> {
        let mut all = Vec::new();
        while let Some(part) = parts.next_element()? {
            LEFT.set(LEFT.get().without(size_of::<T>()));
            if matches!(LEFT.get(), Left::Over) {
                return Err(A::Error::custom("its lists take too much memory"));
            }
            all.push(part);
        }
        Ok(all)
    }
}

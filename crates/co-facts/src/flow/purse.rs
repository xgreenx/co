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

/// How many bytes the lists may take that are read at once.
const MOST: usize = 256 * 1024 * 1024;

thread_local! {
    /// What is left of them; none once a list asked for more.
    static LEFT: Cell<Option<usize>> = const { Cell::new(Some(MOST)) };
}

/// What `read` makes of bytes, whose lists may take [`MOST`] bytes together.
pub(crate) fn within<T>(
    read: impl FnOnce() -> postcard::Result<T>,
) -> Result<T, NoFacts> {
    LEFT.set(Some(MOST));
    read().map_err(|error| match LEFT.get() {
        Some(_) => NoFacts::Form(error),
        None => NoFacts::TooMuch(MOST >> 20),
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
            let left = LEFT.get().and_then(|left| left.checked_sub(size_of::<T>()));
            LEFT.set(left);
            if left.is_none() {
                return Err(A::Error::custom("its lists take too much memory"));
            }
            all.push(part);
        }
        Ok(all)
    }
}

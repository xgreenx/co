//! Types that a document holds as one text: `#[serde(try_from = "String")]`, and `into = "String"` where they are
//! written too; and enums that it holds as the name serde gives each variant.

use serde::{
    Deserialize,
    de::value::{
        BorrowedStrDeserializer,
        Error,
    },
};

/// The variant whose name for serde is `text`.
pub fn named<'t, T: Deserialize<'t>>(text: &'t str) -> Option<T> {
    T::deserialize(BorrowedStrDeserializer::<Error>::new(text)).ok()
}

/// Displays each enum of plain variants by the name serde writes a variant with.
#[macro_export]
macro_rules! named {
    ($($name:ident),+ $(,)?) => {$(
        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                ::serde::Serialize::serialize(self, f)
            }
        }
    )+};
}

/// Reads each type from a document's text by its own `FromStr`.
#[macro_export]
macro_rules! from_text {
    ($($name:ident),+ $(,)?) => {$(
        impl TryFrom<String> for $name {
            type Error = <$name as ::std::str::FromStr>::Err;

            fn try_from(text: String) -> Result<$name, Self::Error> {
                text.parse()
            }
        }
    )+};
}

/// Reads each type from a document's text by its own `FromStr`, and writes it by its own `Display`.
#[macro_export]
macro_rules! as_text {
    ($($name:ident),+ $(,)?) => {$(
        $crate::from_text!($name);

        impl From<$name> for String {
            fn from(value: $name) -> String {
                value.to_string()
            }
        }
    )+};
}

/// Makes `$name(String)` of a text that `$holds` lets through, spelled as it came, and `$error` by `$refused` of any
/// other.
#[macro_export]
macro_rules! checked_text {
    ($name:ident, $holds:expr, $error:ty, $refused:expr) => {
        impl ::std::str::FromStr for $name {
            type Err = $error;

            fn from_str(text: &str) -> Result<$name, $error> {
                let holds: fn(&str) -> bool = $holds;
                let refused: fn(String) -> $error = $refused;
                match holds(text) {
                    true => Ok($name(text.to_owned())),
                    false => Err(refused(text.to_owned())),
                }
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(&self.0)
            }
        }

        $crate::as_text!($name);
    };
}

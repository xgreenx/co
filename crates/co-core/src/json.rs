//! JSON in the layout most of the company's stores other than the task logs are written in: a space after each comma
//! and colon.

use serde::ser::Error as SerError;
use std::io::{
    self,
    Write,
};

use serde::Serialize;
use serde_json::{
    Serializer,
    ser::Formatter,
};

/// A store's layout: `", "` between items, `": "` after a key, and with `ascii` every character past `~` escaped as
/// `\uXXXX`, a surrogate pair past the basic plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreJson {
    /// Whether it escapes every character past `~`; each store keeps the one it was begun with.
    pub ascii: bool,
}

impl StoreJson {
    /// `value` in this layout.
    pub fn write<T: Serialize + ?Sized>(
        self,
        value: &T,
    ) -> Result<String, serde_json::Error> {
        let mut out = Vec::new();
        value.serialize(&mut Serializer::with_formatter(&mut out, self))?;
        // The formatter writes what serde_json hands it, which is UTF-8, and ASCII escapes.
        String::from_utf8(out).map_err(|e| SerError::custom(e.utf8_error()))
    }
}

impl Formatter for StoreJson {
    fn begin_array_value<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        if first {
            Ok(())
        } else {
            writer.write_all(b", ")
        }
    }

    fn begin_object_key<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        if first {
            Ok(())
        } else {
            writer.write_all(b", ")
        }
    }

    fn begin_object_value<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
    ) -> io::Result<()> {
        writer.write_all(b": ")
    }

    fn write_string_fragment<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        if !self.ascii {
            return writer.write_all(fragment.as_bytes());
        }
        for c in fragment.chars() {
            if (' '..='~').contains(&c) {
                writer.write_all(&[c as u8])?;
            } else {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    write!(writer, "\\u{unit:04x}")?;
                }
            }
        }
        Ok(())
    }
}

//! JSON in the layout most of the company's stores other than the task logs are written in: a space after each comma
//! and colon.

use serde::ser::Error as SerError;
use std::io::{self, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Serializer;
use serde_json::ser::Formatter;

/// A store's layout: `", "` between items, `": "` after a key, and with `ascii` every character past `~` escaped as
/// `\uXXXX`, a surrogate pair past the basic plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreJson {
    /// Whether it escapes every character past `~`; each store keeps the one it was begun with.
    pub ascii: bool,
}

impl StoreJson {
    /// A line read, whoever wrote it. JavaScript writes a lone surrogate escape for a text cut inside a pair, and
    /// serde refuses it, so a line that does not parse is read once more with each one replaced by U+FFFD.
    pub fn read<T: DeserializeOwned>(line: &[u8]) -> serde_json::Result<T> {
        serde_json::from_slice(line).or_else(
            |error| match error.is_syntax().then(|| Self::unpaired(line)).flatten() {
                Some(replaced) => serde_json::from_slice(&replaced),
                None => Err(error),
            },
        )
    }

    /// The line with each lone surrogate escape (`\ud800` without its pair) replaced by `\ufffd`; none when it holds
    /// none.
    fn unpaired(line: &[u8]) -> Option<Vec<u8>> {
        let surrogate = |at: usize| {
            let hex = line.get(at..at + 4)?;
            let code = u16::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
            (0xD800..=0xDFFF).contains(&code).then_some(code)
        };
        let mut replaced = Vec::with_capacity(line.len());
        let mut changed = false;
        let mut at = 0;
        while at < line.len() {
            if line[at] != b'\\' {
                replaced.push(line[at]);
                at += 1;
                continue;
            }
            if line.get(at + 1) != Some(&b'u') {
                replaced.extend_from_slice(&line[at..(at + 2).min(line.len())]);
                at += 2;
                continue;
            }
            match surrogate(at + 2) {
                Some(0xD800..=0xDBFF)
                    if line.get(at + 6..at + 8) == Some(br"\u")
                        && surrogate(at + 8).is_some_and(|low| low >= 0xDC00) =>
                {
                    replaced.extend_from_slice(&line[at..at + 12]);
                    at += 12;
                }
                Some(_) => {
                    replaced.extend_from_slice(br"\ufffd");
                    changed = true;
                    at += 6;
                }
                None => {
                    replaced.extend_from_slice(&line[at..(at + 2).min(line.len())]);
                    at += 2;
                }
            }
        }
        changed.then_some(replaced)
    }

    /// `value` in this layout.
    pub fn write<T: Serialize + ?Sized>(self, value: &T) -> Result<String, serde_json::Error> {
        let mut out = Vec::new();
        value.serialize(&mut Serializer::with_formatter(&mut out, self))?;
        // The formatter writes what serde_json hands it, which is UTF-8, and ASCII escapes.
        String::from_utf8(out).map_err(|e| SerError::custom(e.utf8_error()))
    }
}

impl Formatter for StoreJson {
    fn begin_array_value<W: ?Sized + Write>(&mut self, writer: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { writer.write_all(b", ") }
    }

    fn begin_object_key<W: ?Sized + Write>(&mut self, writer: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { writer.write_all(b", ") }
    }

    fn begin_object_value<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b": ")
    }

    fn write_string_fragment<W: ?Sized + Write>(&mut self, writer: &mut W, fragment: &str) -> io::Result<()> {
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

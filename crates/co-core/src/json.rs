//! JSON in the layout of Python's `json.dumps` with its default separators, which most of the company's stores other
//! than the task logs are written in.

use serde::ser::Error as SerError;
use std::io::{self, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Serializer;
use serde_json::ser::Formatter;

/// Python's `json.dumps` layout: `", "` between items, `": "` after a key, a float as `repr` writes it, and with
/// `ascii` every character past `~` escaped as `\uXXXX`, a surrogate pair past the basic plane, as `ensure_ascii`
/// does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PythonJson {
    /// Whether it escapes every character past `~`, as `ensure_ascii=True` does.
    pub ascii: bool,
}

impl PythonJson {
    /// A line read as Python's `json.loads` reads it. Python reads a lone surrogate escape, which JavaScript writes for
    /// a text cut inside a pair, and serde refuses it, so a line that does not parse is read once more with each one
    /// replaced by U+FFFD.
    pub fn loads<T: DeserializeOwned>(line: &[u8]) -> serde_json::Result<T> {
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

    /// `value` as `json.dumps(value, ensure_ascii=self.ascii)` writes it.
    pub fn write<T: Serialize + ?Sized>(self, value: &T) -> Result<String, serde_json::Error> {
        let mut out = Vec::new();
        value.serialize(&mut Serializer::with_formatter(&mut out, self))?;
        // The formatter writes what serde_json hands it, which is UTF-8, and ASCII escapes.
        String::from_utf8(out).map_err(|e| SerError::custom(e.utf8_error()))
    }

    /// A finite float as Python's `repr` writes it: the shortest digits that read back, positional with at least one
    /// decimal from 1e-4 up to 1e16, otherwise `d.ddde+XX`. serde_json writes no other float.
    fn repr(value: f64) -> String {
        // `{:e}` gives the shortest digits that read back, as `1.5e-5`.
        let shortest = format!("{value:e}");
        let (mantissa, exponent) = shortest.split_once('e').unwrap_or((&shortest, "0"));
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let (sign, mantissa) = mantissa.strip_prefix('-').map_or(("", mantissa), |m| ("-", m));
        let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
        if !(-4..16).contains(&exponent) {
            let sign_e = if exponent < 0 { '-' } else { '+' };
            return format!("{sign}{mantissa}e{sign_e}{:02}", exponent.unsigned_abs());
        }
        let point = exponent + 1;
        if point <= 0 {
            return format!("{sign}0.{}{digits}", "0".repeat(point.unsigned_abs() as usize));
        }
        let point = point as usize;
        if digits.len() > point {
            format!("{sign}{}.{}", &digits[..point], &digits[point..])
        } else {
            format!("{sign}{digits}{}.0", "0".repeat(point - digits.len()))
        }
    }
}

impl Formatter for PythonJson {
    fn begin_array_value<W: ?Sized + Write>(&mut self, writer: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { writer.write_all(b", ") }
    }

    fn begin_object_key<W: ?Sized + Write>(&mut self, writer: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { writer.write_all(b", ") }
    }

    fn begin_object_value<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b": ")
    }

    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(PythonJson::repr(value).as_bytes())
    }

    fn write_f32<W: ?Sized + Write>(&mut self, writer: &mut W, value: f32) -> io::Result<()> {
        writer.write_all(PythonJson::repr(f64::from(value)).as_bytes())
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

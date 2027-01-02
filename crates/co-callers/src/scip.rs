//! A SCIP file: what an indexer such as rust-analyzer knows of each name in the code. It is a protocol buffer, of which
//! four kinds of message are read here, by the numbers that `scip.proto` gives their fields.

use crate::index::PartKind;
use std::ops::RangeInclusive;

/// A file that is no SCIP index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("no SCIP index: it breaks off, or holds what none holds")]
pub struct NotScip;

/// A file of the code and the names in it.
#[derive(Debug)]
pub(crate) struct Document<'s> {
    /// Its path in the repository.
    pub(crate) file: &'s str,
    /// Each name where it stands.
    pub(crate) names: Vec<Occurrence<'s>>,
    /// The variants and fields that it defines or names; only the compiler's facts tell them.
    pub(crate) parts: Vec<PartNamed<'s>>,
}

/// A variant or a field at a place.
#[derive(Debug)]
pub(crate) struct PartNamed<'s> {
    /// The line, from 1.
    pub(crate) line: u32,
    /// The symbol of its type.
    pub(crate) of: &'s str,
    /// Its name below that.
    pub(crate) name: &'s str,
    /// What it is, where it is defined here.
    pub(crate) defines: Option<PartKind>,
}

/// A name at a place.
#[derive(Debug)]
pub(crate) struct Occurrence<'s> {
    /// The line, from 1.
    pub(crate) line: u32,
    /// The column, from 0.
    pub(crate) column: u32,
    /// What it names.
    pub(crate) symbol: &'s str,
    /// The lines of the whole item, where the name is defined here.
    pub(crate) defines: Option<RangeInclusive<u32>>,
}

/// The files of the index `bytes`.
pub(crate) fn documents(bytes: &[u8]) -> Result<Vec<Document<'_>>, NotScip> {
    let mut documents = Vec::new();
    for field in Fields(bytes) {
        if let (2, Value::Bytes(document)) = field? {
            documents.push(Document::read(document)?);
        }
    }
    Ok(documents)
}

impl<'s> Document<'s> {
    fn read(bytes: &'s [u8]) -> Result<Self, NotScip> {
        let mut document = Document {
            file: "",
            names: Vec::new(),
            parts: Vec::new(),
        };
        for field in Fields(bytes) {
            match field? {
                (1, Value::Bytes(file)) => document.file = text(file)?,
                (2, Value::Bytes(name)) => document.names.push(Occurrence::read(name)?),
                _ => {}
            }
        }
        Ok(document)
    }
}

impl<'s> Occurrence<'s> {
    /// The bit of a name's roles that marks its definition.
    const DEFINITION: u64 = 1;

    fn read(bytes: &'s [u8]) -> Result<Self, NotScip> {
        let (mut at, mut column, mut symbol, mut roles, mut whole) =
            (None, 0, "", 0, None);
        for field in Fields(bytes) {
            match field? {
                (1, Value::Bytes(range)) => {
                    (at, column) = (Some(lines(range)?), self::column(range)?)
                }
                (2, Value::Bytes(name)) => symbol = text(name)?,
                (3, Value::Number(set)) => roles = set,
                (7, Value::Bytes(range)) => whole = Some(lines(range)?),
                _ => {}
            }
        }
        let at = at.ok_or(NotScip)?;
        Ok(Occurrence {
            line: *at.start(),
            column,
            symbol,
            defines: (roles & Occurrence::DEFINITION != 0).then(|| whole.unwrap_or(at)),
        })
    }
}

fn text(bytes: &[u8]) -> Result<&str, NotScip> {
    std::str::from_utf8(bytes).map_err(|_| NotScip)
}

/// The column at which a range begins, the second of its numbers.
fn column(mut bytes: &[u8]) -> Result<u32, NotScip> {
    varint(&mut bytes)?;
    u32::try_from(varint(&mut bytes)?).map_err(|_| NotScip)
}

/// The lines of a range, which is written as line, column, column or as line, column, line, column, from 0.
fn lines(mut bytes: &[u8]) -> Result<RangeInclusive<u32>, NotScip> {
    let mut numbers = [0; 4];
    let mut count = 0;
    while !bytes.is_empty() {
        let number = u32::try_from(varint(&mut bytes)?).map_err(|_| NotScip)?;
        *numbers.get_mut(count).ok_or(NotScip)? = number;
        count += 1;
    }
    let [first, _, last, _] = numbers;
    match count {
        3 => Ok(first + 1..=first + 1),
        4 => Ok(first + 1..=last + 1),
        _ => Err(NotScip),
    }
}

/// The next number, of seven bits a byte, the lowest first.
fn varint(bytes: &mut &[u8]) -> Result<u64, NotScip> {
    let mut number = 0;
    for shift in (0..64).step_by(7) {
        let (byte, rest) = bytes.split_first().ok_or(NotScip)?;
        *bytes = rest;
        number |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(number);
        }
    }
    Err(NotScip)
}

/// What a field holds.
enum Value<'s> {
    Number(u64),
    Bytes(&'s [u8]),
}

/// The fields of a message, each with its number.
struct Fields<'s>(&'s [u8]);

impl<'s> Fields<'s> {
    fn read(&mut self) -> Result<(u64, Value<'s>), NotScip> {
        let key = varint(&mut self.0)?;
        let value = match key & 7 {
            0 => Value::Number(varint(&mut self.0)?),
            kind @ (1 | 2 | 5) => {
                let length = match kind {
                    1 => 8,
                    5 => 4,
                    _ => usize::try_from(varint(&mut self.0)?).map_err(|_| NotScip)?,
                };
                let (bytes, rest) = self.0.split_at_checked(length).ok_or(NotScip)?;
                self.0 = rest;
                Value::Bytes(bytes)
            }
            _ => return Err(NotScip),
        };
        Ok((key >> 3, value))
    }
}

impl<'s> Iterator for Fields<'s> {
    type Item = Result<(u64, Value<'s>), NotScip>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let field = self.read();
        if field.is_err() {
            self.0 = &[];
        }
        Some(field)
    }
}

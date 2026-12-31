//! The marks of made-up credentials, by the lines on which they stand.

use std::{
    fmt,
    ops::RangeInclusive,
};

use serde::Deserialize;
use sha2::{
    Digest as _,
    Sha256,
};

/// A made-up credential, which opens nothing anywhere.
#[derive(Debug, Deserialize)]
#[serde(try_from = "Row")]
pub(crate) struct MadeUp {
    pub(crate) lines: LinesSum,
}

/// A row `[[made_up]]` as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    lines: LinesSum,
    /// Where it stands.
    place: String,
    /// The security auditor who read it.
    read_by: String,
}

impl TryFrom<Row> for MadeUp {
    type Error = &'static str;

    fn try_from(row: Row) -> Result<MadeUp, &'static str> {
        let blank = |text: &str| text.trim().is_empty();
        if blank(&row.place) || blank(&row.read_by) {
            return Err("`place` says where it stands, and `read_by` who read it");
        }
        Ok(MadeUp { lines: row.lines })
    }
}

impl MadeUp {
    /// What to do about a credential that a mark may let go.
    pub(crate) const HOW: &str = "A key that opens nothing anywhere goes once `names.toml` has a row `[[made_up]]` with these \
                                  `lines`, its `place` and `read_by`, the security auditor who read it. Take a real one out of \
                                  the code and tell the security auditor";
}

/// The sha256 of whole lines, each without the white space around it, with a line feed between two.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct LinesSum(String);

impl LinesSum {
    /// That of `lines` of `text`, counted from 0.
    pub(crate) fn of(text: &str, lines: &RangeInclusive<usize>) -> LinesSum {
        let count = lines.end() - lines.start() + 1;
        let lines: Vec<&str> = text
            .split('\n')
            .skip(*lines.start())
            .take(count)
            .map(str::trim)
            .collect();
        LinesSum(hex::encode(Sha256::digest(lines.join("\n"))))
    }
}

impl TryFrom<String> for LinesSum {
    type Error = &'static str;

    fn try_from(sum: String) -> Result<LinesSum, &'static str> {
        let is_hex = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
        match sum.len() == 64 && sum.bytes().all(is_hex) {
            true => Ok(LinesSum(sum)),
            false => Err("`lines` is a sha256, 64 small hex digits"),
        }
    }
}

impl fmt::Display for LinesSum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

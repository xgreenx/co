//! Reading the logs' JSON as Python reads it: a line counts only as an object, and a value can be falsy.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::value::RawValue;

/// A JSON object's line as `T`; none for a line of another shape, which counts nothing.
pub(crate) fn object<'a, T: Deserialize<'a>>(line: &'a [u8]) -> Option<T> {
    let start = line.iter().position(|byte| !byte.is_ascii_whitespace())?;
    if line[start] != b'{' {
        return None;
    }
    serde_json::from_slice(line).ok()
}

/// A log's JSON value, read as Python reads it.
pub(crate) trait Raw {
    /// Whether Python reads it as false: none, false, zero, empty.
    fn falsy(&self) -> bool;
    /// It as a JSON text; none for any other value.
    fn text(&self) -> Option<String>;
    /// Whether it is a JSON object.
    fn is_object(&self) -> bool;
    /// The command of a Bash call's arguments; none when they are not an object with a text command.
    fn command(&self) -> Option<String>;
}

/// A Bash call's arguments, by the command they run.
#[derive(Deserialize)]
struct Bash {
    #[serde(default)]
    command: Option<String>,
}

impl Raw for RawValue {
    fn falsy(&self) -> bool {
        let text = self.get();
        match text.trim_start().as_bytes().first() {
            Some(b'n') => true,
            Some(b'f') => text.trim() == "false",
            Some(b'"') => {
                serde_json::from_str::<String>(text).is_ok_and(|text| text.is_empty())
            }
            Some(b'[') => serde_json::from_str::<Vec<&RawValue>>(text)
                .is_ok_and(|items| items.is_empty()),
            Some(b'{') => serde_json::from_str::<HashMap<&str, &RawValue>>(text)
                .is_ok_and(|fields| fields.is_empty()),
            Some(_) => {
                serde_json::from_str::<f64>(text).is_ok_and(|number| number == 0.0)
            }
            None => true,
        }
    }

    fn text(&self) -> Option<String> {
        serde_json::from_str(self.get()).ok()
    }

    fn is_object(&self) -> bool {
        self.get().trim_start().starts_with('{')
    }

    fn command(&self) -> Option<String> {
        serde_json::from_str::<Bash>(self.get()).ok()?.command
    }
}

/// A field that may be missing, read as Python's `or` reads it.
pub(crate) trait Given<'a> {
    /// The value unless it is missing or falsy.
    fn given(self) -> Option<&'a RawValue>;
}

impl<'a> Given<'a> for Option<&'a RawValue> {
    fn given(self) -> Option<&'a RawValue> {
        self.filter(|raw| !raw.falsy())
    }
}

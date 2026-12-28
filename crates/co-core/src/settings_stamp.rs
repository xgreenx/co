//! The stamp of the main checkout's `.claude/settings.json`: a sum of the file that stands in its own `env`, so each
//! session carries the one of the settings it runs with.

use std::{
    ffi::OsStr,
    fmt,
    fs,
    path::Path,
    sync::LazyLock,
};

use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};

use crate::{
    Env,
    pattern,
};

/// How many bytes of the sum it has.
const BYTES: usize = 8;
/// The variable with its value, as the file writes it.
static ENTRY: LazyLock<Regex> = pattern!(r#"("CO_SETTINGS_STAMP"\s*:\s*")([^"\\]*)(")"#);

/// The stamp of one text of the settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsStamp(String);

impl SettingsStamp {
    /// The variable that holds it.
    pub const VARIABLE: &str = "CO_SETTINGS_STAMP";

    /// The one that fits `text`, whatever stamp stands in it.
    pub fn of(text: &str) -> SettingsStamp {
        let sum = Sha256::digest(ENTRY.replace(text, "${1}${3}").as_bytes());
        SettingsStamp(hex::encode(&sum[..BYTES]))
    }

    /// The one that stands in `text`; none where its `env` has no place for one.
    pub fn in_text(text: &str) -> Option<SettingsStamp> {
        ENTRY
            .captures(text)
            .map(|entry| SettingsStamp(entry[2].to_owned()))
    }

    /// The one that stands in the settings `file`; none where that does not read or has no place for one.
    pub fn in_file(file: &Path) -> Option<SettingsStamp> {
        SettingsStamp::in_text(&fs::read_to_string(file).ok()?)
    }

    /// The one that `env` carries, that of the settings its session runs with.
    pub fn in_env(env: &Env) -> Option<SettingsStamp> {
        let stamp = env.0.get(OsStr::new(SettingsStamp::VARIABLE))?.to_str()?;
        Some(SettingsStamp(stamp.to_owned()))
    }

    /// `text` with this one in its place, all else as it was; none where it has no place for one.
    pub fn put(&self, text: &str) -> Option<String> {
        let entry = ENTRY.captures(text)?.get(2)?;
        let (before, after) = (&text[..entry.start()], &text[entry.end()..]);
        Some(format!("{before}{self}{after}"))
    }
}

impl fmt::Display for SettingsStamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

//! `[speech]` of `page.toml`: the program that writes down what the owner says into the page's microphone.

use std::{
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Build,
    ConfigError,
    attached::Sum,
};
use jiff::fmt::serde::unsigned_duration;
use serde::Deserialize;
use thiserror::Error;

use crate::page::PageFile;

/// The program that turns one recording into one line of text, and the sandbox it runs in. It reads raw sound on its
/// standard input until that closes, and prints the text.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, try_from = "Written")]
pub struct Speech {
    /// The program's file, by its full path.
    pub program: PathBuf,
    /// The SHA-256 of the program's file: a file of other bytes is never started.
    pub sum: Sum,
    /// The model the program reads, by its full path: its one argument.
    pub model: PathBuf,
    /// The `sandbox-exec` profile it runs under, by its full path.
    pub sandbox: PathBuf,
    /// The SHA-256 of the profile: one of other bytes starts nothing.
    pub sandbox_sum: Sum,
    /// How long a recording may go without a piece of sound, as a tab closed or a phone locked leaves it: then its sound
    /// ends, so the program writes and leaves. A minute where it is not written.
    pub idle: Duration,
}

/// `[speech]` as written, before its paths are checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    program: PathBuf,
    sum: Sum,
    model: PathBuf,
    sandbox: PathBuf,
    sandbox_sum: Sum,
    #[serde(
        default = "Written::idle",
        deserialize_with = "unsigned_duration::required::deserialize"
    )]
    idle: Duration,
}

impl Written {
    fn idle() -> Duration {
        Speech::IDLE
    }
}

/// A path of `[speech]` that is not a full one, which would be looked up from wherever `co page` started.
#[derive(Debug, Error)]
#[error("[speech] {0:?} is no full path: write it from /")]
pub(crate) struct NotFull(PathBuf);

impl TryFrom<Written> for Speech {
    type Error = NotFull;

    fn try_from(
        Written {
            program,
            sum,
            model,
            sandbox,
            sandbox_sum,
            idle,
        }: Written,
    ) -> Result<Speech, NotFull> {
        if let Some(path) = [&program, &model, &sandbox]
            .into_iter()
            .find(|path| !path.is_absolute())
        {
            return Err(NotFull(path.clone()));
        }
        Ok(Speech {
            program,
            sum,
            model,
            sandbox,
            sandbox_sum,
            idle,
        })
    }
}

impl Speech {
    /// How long a recording may go without a piece of sound where `page.toml` says nothing: a minute.
    pub const IDLE: Duration = Duration::from_secs(60);

    /// The program as `page.toml` names it; none where it names none, and the page has no microphone.
    pub fn of(build: &Build) -> Result<Option<Speech>, ConfigError> {
        Ok(PageFile::of(build)?.speech)
    }
}

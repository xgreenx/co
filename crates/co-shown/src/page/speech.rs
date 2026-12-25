//! `[speech]` of `page.toml`: the program that writes down what the owner says into the page's microphone.

use std::path::PathBuf;

use co_core::attached::Sum;
use co_core::{Build, ConfigError};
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
        })
    }
}

impl Speech {
    /// The program as `page.toml` names it; none where it names none, and the page has no microphone.
    pub fn of(build: &Build) -> Result<Option<Speech>, ConfigError> {
        Ok(PageFile::of(build)?.speech)
    }
}

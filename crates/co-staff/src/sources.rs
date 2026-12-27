//! Which settings a claude that co starts reads: the user's and one file, that of the company's main checkout, and none
//! of the folder it starts in, whose copy may be older.

use std::{
    ffi::OsString,
    path::PathBuf,
};

use thiserror::Error;

/// The flag that names the kinds of settings files a claude reads.
pub const SOURCES: &str = "--setting-sources";
/// The flag that names one more file.
pub const SETTINGS: &str = "--settings";

/// The one file a session gets beside the user's own settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources(pub PathBuf);

/// The file is not there: it holds the hooks and the refused commands, and a session without them runs unguarded.
#[derive(Debug, Error)]
#[error("the settings file {} is not there", .0.display())]
pub struct Gone(PathBuf);

impl Sources {
    /// The flags of a claude that reads the user's settings alone.
    pub fn of_user() -> Vec<OsString> {
        [SOURCES, "user"].map(OsString::from).to_vec()
    }

    /// The flags of a claude that reads this file too.
    pub fn flags(&self) -> Result<Vec<OsString>, Gone> {
        let Sources(file) = self;
        if !file.is_file() {
            return Err(Gone(file.clone()));
        }
        let mut flags = Sources::of_user();
        flags.extend([OsString::from(SETTINGS), file.into()]);
        Ok(flags)
    }
}

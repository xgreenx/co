//! A company store's id, which names its daemon's socket and state.

use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::{Hex as _, Refusal};

/// A store's id: 32 lowercase hex digits, the first half of the SHA-256 of the store folder's real path. The id is
/// the path's, never a file in the store: the store's folder is a published branch, so a file there would travel to
/// every clone and copy, and each would reach the daemon of the store it came from. Moving the store gives it a new
/// id, and so a daemon of its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StoreId(String);

/// A text that is no store id.
#[derive(Debug, thiserror::Error)]
#[error("a store id is {len} lowercase hex digits, not {text:?}", len = StoreId::LEN)]
pub struct BadStoreId {
    text: String,
}

/// A store folder whose real path cannot be read: missing, or behind a folder this user cannot search.
#[derive(Debug, thiserror::Error)]
#[error("the store {} has no real path: {source}; the first `co task new` makes a missing one", path.display())]
pub struct NoStoreId {
    /// The store folder as named.
    pub path: PathBuf,
    /// Why its real path cannot be read.
    #[source]
    pub source: io::Error,
}

impl From<NoStoreId> for Refusal {
    fn from(no: NoStoreId) -> Refusal {
        Refusal::new(no.to_string())
    }
}

impl StoreId {
    /// The number of hex digits in an id.
    pub const LEN: usize = 32;

    /// The id of the store whose folder is `tasks`, from its real path: links resolved, so every name of one folder
    /// gives one id.
    pub fn of(tasks: &Path) -> Result<StoreId, NoStoreId> {
        let real = fs::canonicalize(tasks).map_err(|source| NoStoreId {
            path: tasks.to_owned(),
            source,
        })?;
        let digest = Sha256::digest(real.as_os_str().as_bytes());
        Ok(StoreId(hex::encode(&digest[..StoreId::LEN / 2])))
    }

    /// The id's digits.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

crate::checked_text!(
    StoreId,
    |text| text.len() == StoreId::LEN && text.is_hex(),
    BadStoreId,
    |text| BadStoreId { text }
);

//! The files of a log outside every task: the message log's older ones in their order, and a read of them that no
//! rotation's rename crosses.

use std::{
    cmp::Ordering,
    ffi::{
        OsStr,
        OsString,
    },
    fs,
    os::unix::ffi::OsStrExt,
};

use super::{
    CURRENT,
    MESSAGES,
    ReadStore,
    StoreError,
};
use co_core::IfThere as _;

/// How often a read of a log starts while a rotation crosses each: one rotation takes [`ROTATE_AT`](super::ROTATE_AT)
/// bytes of new messages, so a log that crosses every read is broken, not busy.
const READS: usize = 3;

impl ReadStore {
    /// What `read` makes of `folder`'s log, none where a rotation's rename crossed that read: read again then,
    /// [`READS`] times in all, and refused as [`StoreError::Churning`] when each was crossed.
    pub(crate) fn uncrossed<T>(
        &self,
        folder: &str,
        read: impl Fn() -> Result<Option<T>, StoreError>,
    ) -> Result<T, StoreError> {
        for _ in 0..READS {
            if let Some(whole) = read()? {
                return Ok(whole);
            }
        }
        Err(StoreError::Churning {
            log: self.root.join(folder),
        })
    }

    /// The message log's older files, oldest first, by the number in their name; a task's log is its current file
    /// alone. A link or a folder is none of them. None where a listed file is gone: a rename crossed the listing.
    pub(crate) fn older(
        &self,
        folder: &str,
    ) -> Result<Option<Vec<OsString>>, StoreError> {
        let directory = self.root.join(folder);
        let mut names = Vec::new();
        for name in self.logs(folder)? {
            let path = directory.join(&name);
            match fs::symlink_metadata(&path).if_there() {
                Ok(Some(info)) if info.is_file() => names.push(name),
                Ok(Some(_)) => {}
                Ok(None) => return Ok(None),
                Err(source) => return Err(StoreError::Io { path, source }),
            }
        }
        names.sort_by(|a, b| Number::oldest_first(a, b));
        Ok(Some(names))
    }

    /// Every name in the message log's folder that ends in `.jsonl`, but its current file's, of any kind: a link or a
    /// folder still holds its number, so a rotation numbers past it. A task's folder has none.
    pub(crate) fn logs(&self, folder: &str) -> Result<Vec<OsString>, StoreError> {
        if folder != MESSAGES {
            return Ok(Vec::new());
        }
        let directory = self.root.join(folder);
        let Some(entries) =
            fs::read_dir(&directory)
                .if_there()
                .map_err(|source| StoreError::Io {
                    path: directory.clone(),
                    source,
                })?
        else {
            return Ok(Vec::new());
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| StoreError::Io {
                path: directory.clone(),
                source,
            })?;
            let name = entry.file_name();
            if name.as_bytes().ends_with(b".jsonl") && name != CURRENT {
                names.push(name);
            }
        }
        Ok(names)
    }
}

/// The first number in a file's name, compared by value at any length; 0 for a name with none.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Number<'a> {
    length: usize,
    digits: &'a [u8],
}

impl<'a> Number<'a> {
    /// Which of two files of a log is older: by number, then by name.
    pub(crate) fn oldest_first(a: &OsStr, b: &OsStr) -> Ordering {
        Number::of(a)
            .cmp(&Number::of(b))
            .then_with(|| a.as_bytes().cmp(b.as_bytes()))
    }

    /// The first run of digits in `name`, without its leading zeros.
    pub(crate) fn of(name: &'a OsStr) -> Number<'a> {
        let bytes = name.as_bytes();
        let Some(start) = bytes.iter().position(u8::is_ascii_digit) else {
            return Number {
                length: 0,
                digits: &[],
            };
        };
        let run = &bytes[start..];
        let digits = &run[..run
            .iter()
            .position(|b| !b.is_ascii_digit())
            .unwrap_or(run.len())];
        let digits = &digits[digits
            .iter()
            .position(|b| *b != b'0')
            .unwrap_or(digits.len())..];
        Number {
            length: digits.len(),
            digits,
        }
    }

    /// Its value; none past `u64`.
    pub(crate) fn value(&self) -> Option<u64> {
        self.digits.iter().try_fold(0u64, |n, digit| {
            n.checked_mul(10)?.checked_add(u64::from(digit - b'0'))
        })
    }
}

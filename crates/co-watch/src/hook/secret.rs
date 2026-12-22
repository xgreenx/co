//! The webhook's secret, which signs every delivery, and the signature a delivery carries.

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// The secret's length: 64 hex characters.
const SECRET_LEN: usize = 64;

/// The secret set as the App's webhook secret: 64 hex characters, which GitHub keys its HMAC with as they are written.
/// No method shows it; `Debug` prints none of it.
pub struct Secret([u8; SECRET_LEN]);

/// Why the secret's file was refused. Each names the file and the reason, never the bytes.
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    /// It could not be opened or read.
    #[error("{path}: not read: {source}")]
    Unread {
        /// The file.
        path: PathBuf,
        /// What the read answered.
        source: io::Error,
    },
    /// It is a symbolic link, which the listener does not follow.
    #[error("{path}: a symbolic link; the secret is a file of its own")]
    Link {
        /// The file.
        path: PathBuf,
    },
    /// It is a folder, a pipe or a device.
    #[error("{path}: not a regular file")]
    NotAFile {
        /// The file.
        path: PathBuf,
    },
    /// Its group or others may read or write it.
    #[error("{path}: mode {mode:o}; the secret's file is 600")]
    Open {
        /// The file.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
    /// It holds anything but 64 hex characters, a newline included.
    #[error("{path}: not 64 hex characters with no newline")]
    NotHex {
        /// The file.
        path: PathBuf,
    },
}

impl Secret {
    /// Reads the secret from `path`: a regular file of mode 600, never through a link, holding exactly 64 hex
    /// characters. A pipe is opened without waiting for a writer, then refused as no file.
    pub fn read(path: &Path) -> Result<Secret, SecretError> {
        let unread = |source: io::Error| match source.raw_os_error() {
            Some(libc::ELOOP) => SecretError::Link { path: path.to_owned() },
            _ => SecretError::Unread {
                path: path.to_owned(),
                source,
            },
        };
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(unread)?;
        let metadata = file.metadata().map_err(unread)?;
        if !metadata.file_type().is_file() {
            return Err(SecretError::NotAFile { path: path.to_owned() });
        }
        let mode = metadata.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(SecretError::Open {
                path: path.to_owned(),
                mode,
            });
        }
        let mut key = [0; SECRET_LEN];
        let mut more = [0; 1];
        let not_hex = || SecretError::NotHex { path: path.to_owned() };
        match file.read_exact(&mut key) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Err(not_hex()),
            Err(e) => return Err(unread(e)),
        }
        if file.read(&mut more).map_err(unread)? != 0 || !key.iter().all(u8::is_ascii_hexdigit) {
            return Err(not_hex());
        }
        Ok(Secret(key))
    }

    /// Whether `signature` is this secret's HMAC-SHA256 of `body`, compared in constant time.
    pub fn signs(&self, body: &[u8], signature: &Signature) -> bool {
        // An HMAC takes a key of any length, so the key is never refused.
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(&self.0) else {
            return false;
        };
        mac.update(body);
        mac.verify_slice(&signature.0).is_ok()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// `X-Hub-Signature-256`: `sha256=` and the HMAC-SHA256 of the body, in hex.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature([u8; 32]);

/// A header that is not `sha256=` and 64 hex digits.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not an X-Hub-Signature-256: sha256= and 64 hex digits")]
pub struct NotASignature;

impl FromStr for Signature {
    type Err = NotASignature;

    fn from_str(header: &str) -> Result<Signature, NotASignature> {
        let digest = header.strip_prefix("sha256=").ok_or(NotASignature)?;
        let mut bytes = [0; 32];
        hex::decode_to_slice(digest, &mut bytes).map_err(|_| NotASignature)?;
        Ok(Signature(bytes))
    }
}

//! Who signs in where, and the key by which the machine shows that it is the one.

use std::{
    fmt,
    net::IpAddr,
    str::FromStr,
};

use base64::{
    Engine as _,
    engine::general_purpose::{
        STANDARD,
        STANDARD_NO_PAD,
    },
};
use co_core::Refuses;
use sha2::{
    Digest as _,
    Sha256,
};

/// The user of all runs.
pub(crate) const RUNS: &str = "dev";
/// The kind of host key that is asked for.
const KIND: &str = "ssh-ed25519";

/// Who sets the machine up, and its address: `<user>@<IP address>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    /// The user, who is root or may become it without a password.
    pub user: String,
    /// The machine.
    pub address: IpAddr,
}

/// Why a text is no login.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{0:?} is no login: write <user>@<IP address>, with the user that the machine came with"
)]
pub struct NoLogin(String);

impl Refuses for NoLogin {}

impl FromStr for Login {
    type Err = NoLogin;

    fn from_str(text: &str) -> Result<Login, NoLogin> {
        let refused = || NoLogin(text.to_owned());
        let (user, address) = text.split_once('@').ok_or_else(refused)?;
        let named = user.starts_with(|sign: char| sign.is_ascii_lowercase())
            && user.bytes().all(|sign| {
                sign.is_ascii_lowercase()
                    || sign.is_ascii_digit()
                    || b"_-".contains(&sign)
            })
            && user != RUNS;
        match (named, address.parse()) {
            (true, Ok(address)) => Ok(Login {
                user: user.to_owned(),
                address,
            }),
            _ => Err(refused()),
        }
    }
}

impl Login {
    /// The user of the runs on the machine at `address`, who can't set it up.
    pub fn of_runs(address: IpAddr) -> Login {
        Login {
            user: RUNS.to_owned(),
            address,
        }
    }

    pub(crate) fn is_of_runs(&self) -> bool {
        self.user == RUNS
    }
}

impl fmt::Display for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.user, self.address)
    }
}

/// The machine's ED25519 host key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostKey(Vec<u8>);

/// A line that names no such key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("no ED25519 host key")]
pub struct NoHostKey;

impl FromStr for HostKey {
    type Err = NoHostKey;

    /// From a line of `known_hosts`, as `ssh-keyscan` prints it.
    fn from_str(line: &str) -> Result<HostKey, NoHostKey> {
        let mut words = line.split_whitespace().skip(1);
        match (words.next(), words.next()) {
            (Some(KIND), Some(key)) => {
                STANDARD.decode(key).map(HostKey).map_err(|_| NoHostKey)
            }
            _ => Err(NoHostKey),
        }
    }
}

impl HostKey {
    /// Its line of `known_hosts` for a machine called `name`.
    pub fn line(&self, name: &str) -> String {
        format!("{name} {KIND} {}\n", STANDARD.encode(&self.0))
    }

    /// Its fingerprint, as `ssh-keygen -l` prints it.
    pub fn fingerprint(&self) -> String {
        format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&self.0)))
    }
}

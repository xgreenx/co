//! The folder on this computer that says which machine it is and holds what opens it.

use std::{
    fs,
    io,
    net::IpAddr,
    os::unix::fs::DirBuilderExt as _,
    path::PathBuf,
};

use co_core::{
    IfThere as _,
    Refuses,
    Replace as _,
};

use crate::host::{
    HostKey,
    Login,
};

/// What the machine is called in `known_hosts`, whatever its address.
pub(crate) const HOST: &str = "build-server";

/// The folder. Runs go to the machine while its `address` stands, so that is written last, once the machine lacks nothing.
/// Another machine is set up in a folder of its own below this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerFolder(PathBuf);

/// Why the folder does not serve.
#[derive(Debug, thiserror::Error)]
#[error("{path}: {why}")]
pub struct FolderError {
    path: PathBuf,
    why: io::Error,
}

impl Refuses for FolderError {}

impl ServerFolder {
    /// The folder at `path`.
    pub fn at(path: impl Into<PathBuf>) -> ServerFolder {
        ServerFolder(path.into())
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn read(&self, name: &str) -> Result<Option<String>, FolderError> {
        let path = self.file(name);
        fs::read_to_string(&path)
            .if_there()
            .map_err(|why| FolderError { path, why })
    }

    fn write(&self, name: &str, text: &str) -> Result<(), FolderError> {
        let path = self.file(name);
        path.replace_synced(text.as_bytes())
            .map_err(|why| FolderError { path, why })
    }

    /// Who set the machine up; none before the first time.
    pub fn login(&self) -> Result<Option<Login>, FolderError> {
        let wrong = |error| FolderError {
            path: self.file("login"),
            why: io::Error::other(error),
        };
        let login = self.read("login")?;
        login
            .map(|text| text.trim().parse().map_err(wrong))
            .transpose()
    }

    /// The key of the machine that was trusted last.
    pub fn host_key(&self) -> Result<Option<HostKey>, FolderError> {
        let known = self.read("known_hosts")?;
        Ok(known.and_then(|text| text.lines().find_map(|line| line.parse().ok())))
    }

    /// Keeps who set up the machine, and the key it shows. No run goes there by this.
    pub fn trust(&self, login: &Login, key: &HostKey) -> Result<(), FolderError> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.0)
            .map_err(|why| FolderError {
                path: self.0.clone(),
                why,
            })?;
        self.write("known_hosts", &key.line(HOST))?;
        self.write("login", &format!("{login}\n"))
    }

    /// The folder of a machine that is to take this one's place, while it is set up.
    pub fn next(&self) -> ServerFolder {
        ServerFolder(self.file("next"))
    }

    /// Puts the machine of `next` in the place of this one's. Runs that begin meanwhile find a host key that is not the old
    /// machine's, and wait; the address comes last. The private key goes before the public one, so that a move that was cut
    /// off between them leaves no pair in `next`, and another one is made.
    pub fn replace_by(&self, next: &ServerFolder) -> Result<(), FolderError> {
        for name in ["known_hosts", "run-key", "run-key.pub", "login", "address"] {
            let path = next.file(name);
            fs::rename(&path, self.file(name))
                .map_err(|why| FolderError { path, why })?;
        }
        Ok(())
    }

    /// Lets runs go to the machine of `login`.
    pub fn open(&self, login: &Login) -> Result<(), FolderError> {
        self.write("address", &format!("{}\n", login.address))
    }

    /// The machine that runs go to; none where all stay on this computer.
    pub fn address(&self) -> Result<Option<IpAddr>, FolderError> {
        let wrong = |error| FolderError {
            path: self.file("address"),
            why: io::Error::other(error),
        };
        let address = self.read("address")?;
        address
            .map(|text| text.trim().parse().map_err(wrong))
            .transpose()
    }

    /// The private key that hands in runs; its public half stands beside it, as `run-key.pub`.
    pub(crate) fn run_key(&self) -> PathBuf {
        self.file("run-key")
    }

    /// The public half of [`ServerFolder::run_key`]; none where that one is not there.
    pub fn run_key_public(&self) -> Result<Option<String>, FolderError> {
        match self.run_key().is_file() {
            true => self.read("run-key.pub"),
            false => Ok(None),
        }
    }

    /// The key that signs in to set the machine up, where the folder holds one; else it is one of the account's own.
    pub fn setup_key(&self) -> Option<PathBuf> {
        let key = self.file("key");
        key.is_file().then_some(key)
    }

    /// The keys of the machines that are trusted.
    pub(crate) fn known_hosts(&self) -> PathBuf {
        self.file("known_hosts")
    }
}

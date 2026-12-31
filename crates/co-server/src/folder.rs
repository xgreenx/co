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
    MachineFolder,
    Refuses,
    Replace as _,
};

use crate::host::{
    HostKey,
    Login,
};

const ADDRESS: &str = MachineFolder::ADDRESS;
const RUN_KEY: &str = MachineFolder::RUN_KEY;
const KNOWN_HOSTS: &str = MachineFolder::KNOWN_HOSTS;
/// The file beside [`RUN_KEY`] that `ssh-keygen` writes.
const PUBLIC_KEY: &str = "run-key.pub";
/// The file that says who set the machine up.
const LOGIN: &str = "login";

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

    /// Its files that runs read too.
    pub(crate) fn opens(&self) -> MachineFolder<'_> {
        MachineFolder(&self.0)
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
            path: self.file(LOGIN),
            why: io::Error::other(error),
        };
        let login = self.read(LOGIN)?;
        login
            .map(|text| text.trim().parse().map_err(wrong))
            .transpose()
    }

    /// The key of the machine that was trusted last.
    pub fn host_key(&self) -> Result<Option<HostKey>, FolderError> {
        let known = self.read(KNOWN_HOSTS)?;
        Ok(known.and_then(|text| text.lines().find_map(|line| line.parse().ok())))
    }

    /// Keeps the key that the machine shows. No run goes there by this.
    pub fn trust(&self, key: &HostKey) -> Result<(), FolderError> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.0)
            .map_err(|why| FolderError {
                path: self.0.clone(),
                why,
            })?;
        self.write(KNOWN_HOSTS, &key.line(MachineFolder::HOST))
    }

    /// Keeps who sets the machine up, once it let them in.
    pub fn let_in(&self, login: &Login) -> Result<(), FolderError> {
        self.write(LOGIN, &format!("{login}\n"))
    }

    /// The folder of a machine that is to take this one's place, while it is set up.
    pub fn next(&self) -> ServerFolder {
        ServerFolder(self.file("next"))
    }

    /// Puts the machine of `next` in the place of this one's. Runs that begin meanwhile find a host key that is not the old
    /// machine's, and wait; the address comes last. Nothing reads the public key of the runs, so it goes along where it is
    /// there: `ssh-keygen` may have been cut off before it wrote it.
    pub fn replace_by(&self, next: &ServerFolder) -> Result<(), FolderError> {
        for name in [KNOWN_HOSTS, RUN_KEY, PUBLIC_KEY, LOGIN, ADDRESS] {
            let (path, own) = (next.file(name), self.file(name));
            let moved = match name {
                PUBLIC_KEY if !path.exists() => {
                    fs::remove_file(&own).if_there().map(|_| ())
                }
                _ => fs::rename(&path, own),
            };
            moved.map_err(|why| FolderError { path, why })?;
        }
        Ok(())
    }

    /// Lets runs go to the machine of `login`.
    pub fn open(&self, login: &Login) -> Result<(), FolderError> {
        self.write(ADDRESS, &format!("{}\n", login.address))
    }

    /// The machine that runs go to; none where all stay on this computer.
    pub fn address(&self) -> Result<Option<IpAddr>, FolderError> {
        let wrong = |error| FolderError {
            path: self.file(ADDRESS),
            why: io::Error::other(error),
        };
        let address = self.read(ADDRESS)?;
        address
            .map(|text| text.trim().parse().map_err(wrong))
            .transpose()
    }

    /// The key that signs in to set the machine up, where the folder holds one; else it is one of the account's own.
    pub fn setup_key(&self) -> Option<PathBuf> {
        let key = self.file("key");
        key.is_file().then_some(key)
    }
}

//! The folder on this computer that opens the build machine: how its files are called, and how ssh reads them.

use std::path::{
    Path,
    PathBuf,
};

/// The files of the folder at its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineFolder<'a>(pub &'a Path);

impl MachineFolder<'_> {
    /// What the machine is called in [`MachineFolder::KNOWN_HOSTS`], whatever its address.
    pub const HOST: &'static str = "build-server";
    /// The file of the address that runs go to; none is there while all stay on this computer.
    pub const ADDRESS: &'static str = "address";
    /// The file of the private key that hands in runs.
    pub const RUN_KEY: &'static str = "run-key";
    /// The file of the keys of the machines that are trusted.
    pub const KNOWN_HOSTS: &'static str = "known_hosts";

    /// Where [`MachineFolder::ADDRESS`] lies.
    pub fn address(&self) -> PathBuf {
        self.0.join(MachineFolder::ADDRESS)
    }

    /// Where [`MachineFolder::RUN_KEY`] lies.
    pub fn run_key(&self) -> PathBuf {
        self.0.join(MachineFolder::RUN_KEY)
    }

    fn known_hosts(&self) -> PathBuf {
        self.0.join(MachineFolder::KNOWN_HOSTS)
    }

    /// The words behind the name of `ssh` that call the machine, before whom to sign in as. It reads no settings of the
    /// account, asks nobody, and trusts the pinned host key alone. It signs in by `key`, or by one of the account's own without
    /// it.
    pub fn ssh(&self, key: Option<&Path>) -> Vec<String> {
        let mut words = ["-F", "/dev/null", "-T", "-a", "-x"]
            .map(str::to_owned)
            .to_vec();
        let mut settings = vec![
            "BatchMode=yes".to_owned(),
            "ConnectTimeout=10".to_owned(),
            "StrictHostKeyChecking=yes".to_owned(),
            format!("UserKnownHostsFile=\"{}\"", self.known_hosts().display()),
            format!("HostKeyAlias={}", MachineFolder::HOST),
            "HostKeyAlgorithms=ssh-ed25519".to_owned(),
        ];
        if let Some(key) = key {
            words.extend(["-i".to_owned(), key.display().to_string()]);
            settings.push("IdentitiesOnly=yes".to_owned());
        }
        words.extend(settings.into_iter().flat_map(|one| ["-o".to_owned(), one]));
        words
    }
}

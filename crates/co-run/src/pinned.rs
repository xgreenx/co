//! The toolchain that a repository's `rust-toolchain.toml` names, and what of it rustup's folder lacks.

use std::{
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::IfThere as _;
use serde::Deserialize;
use thiserror::Error;

use crate::{
    entry::What,
    report::Program,
    tree::{
        Files,
        TreeError,
    },
};

/// The files that name a toolchain, in the order rustup looks for them in a folder. The first may hold the bare name.
const NAMES: [&str; 2] = ["rust-toolchain", "rust-toolchain.toml"];
/// Where rustup lists what a toolchain holds, one name a line, below the toolchain's folder.
const HELD: &str = "lib/rustlib/components";
/// The program whose name in that list ends with the machine it was built for.
const CARGO: &str = "cargo";
/// What some components' names end with in the list and in no toolchain file.
const PREVIEW: &str = "-preview";

/// The toolchain file, as rustup reads it.
#[derive(Debug, Deserialize)]
struct ToolchainToml {
    toolchain: Pinned,
}

/// The toolchain that a repository names.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Pinned {
    /// Its version or channel, such as `1.100.1` or `nightly-2026-08-10`.
    channel: String,
    /// What it holds beside the compiler and cargo.
    #[serde(default)]
    components: Vec<String>,
    /// The machines it builds for beside this one.
    #[serde(default)]
    targets: Vec<String>,
}

/// What of a [`Pinned`] toolchain is not there. It prints what is missing and the command that installs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lacking {
    pinned: Pinned,
    /// The components and targets that a toolchain which is there lacks; none where the toolchain itself is missing.
    parts: Vec<String>,
}

/// Why the tests of a commit can't start the clippy that a run brings them: it links the libraries of the compiler that built it,
/// and beside those of another one it ends with a signal in the middle of the run.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "its commit names Rust {named}, and this version of co brings its tests a clippy built with Rust {clippy}. A branch behind \
     main takes main in; else a version of co that is built with Rust {named} has to serve first"
)]
pub struct OtherRust {
    named: String,
    clippy: &'static str,
}

impl What {
    /// Whether it runs the tests of a commit that names another Rust than `clippy`, the one that built the clippy they get.
    pub fn other_rust(
        &self,
        clippy: &'static str,
    ) -> Result<Option<OtherRust>, TreeError> {
        let tests = matches!(
            Program::of(&self.command),
            Some(Program::Cargo | Program::Nextest)
        );
        if !self.of_commit || !tests {
            return Ok(None);
        }
        let pinned = self.pinned()?.filter(|pinned| pinned.channel != clippy);
        Ok(pinned.map(|pinned| OtherRust {
            named: pinned.channel,
            clippy,
        }))
    }

    /// The toolchain that the nearest file of its tree names, from its folder up to the clone's top; none where no file does,
    /// or where it names one by its path or in a way that only rustup judges.
    pub fn pinned(&self) -> Result<Option<Pinned>, TreeError> {
        let Some(tree) = &self.tree else {
            return Ok(None);
        };
        let paths: Vec<PathBuf> = self
            .folder
            .ancestors()
            .flat_map(|folder| NAMES.map(|name| folder.join(name)))
            .collect();
        let Some((path, blob)) = Files::first_of(&self.clone, tree, &paths)? else {
            return Ok(None);
        };
        let text = Files::text(&self.clone, &blob)?;
        Ok(Pinned::read(&text, !path.ends_with(NAMES[1])))
    }
}

impl Pinned {
    /// The one of `channel` with nothing beside its compiler and cargo.
    pub fn of(channel: &str) -> Pinned {
        Pinned {
            channel: channel.to_owned(),
            components: Vec::new(),
            targets: Vec::new(),
        }
    }

    /// What `text` names; `bare` where it may be the name alone.
    fn read(text: &str, bare: bool) -> Option<Pinned> {
        let pinned = match toml::from_str::<ToolchainToml>(text) {
            Ok(file) => file.toolchain,
            Err(_) if bare => Pinned::of(text.trim()),
            Err(_) => return None,
        };
        // The names go into a command that somebody runs.
        let plain = |name: &String| {
            name.starts_with(|c: char| c.is_ascii_alphanumeric())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        };
        let named = [&pinned.channel]
            .into_iter()
            .chain(&pinned.components)
            .chain(&pinned.targets)
            .all(plain);
        named.then_some(pinned)
    }

    /// The name by which rustup knows it.
    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// What of it `toolchains`, rustup's folder of them, lacks; none where all is there.
    pub fn lacking(&self, toolchains: &Path) -> io::Result<Option<Lacking>> {
        let lacking = |parts| {
            Some(Lacking {
                pinned: self.clone(),
                parts,
            })
        };
        for toolchain in fs::read_dir(toolchains).if_there()?.into_iter().flatten() {
            let toolchain = toolchain?;
            let name = toolchain.file_name();
            let Some(machine) = name
                .to_str()
                .and_then(|name| name.strip_prefix(self.channel.as_str()))
            else {
                continue;
            };
            let held = fs::read_to_string(toolchain.path().join(HELD)).if_there()?;
            let Some(held) = held else {
                // One that somebody linked in under a name of their own has no list.
                if machine.is_empty() {
                    return Ok(None);
                }
                continue;
            };
            let held: Vec<&str> = held.lines().collect();
            // `nightly` is no beginning of `nightly-2026-08-10`: what follows the channel is the machine of its cargo.
            let is_its = |line: &&str| line.strip_prefix(CARGO) == Some(machine);
            if !machine.is_empty() && !held.iter().any(is_its) {
                continue;
            }
            let parts = self.missing(&held, machine);
            return Ok((!parts.is_empty()).then(|| lacking(parts)).flatten());
        }
        Ok(lacking(Vec::new()))
    }

    /// The components and targets that are not among `held`, the list of a toolchain for `machine`.
    fn missing(&self, held: &[&str], machine: &str) -> Vec<String> {
        let plain = |name: &str| {
            let name = name.strip_suffix(machine).unwrap_or(name);
            name.strip_suffix(PREVIEW).unwrap_or(name).to_owned()
        };
        let names: Vec<String> = held.iter().map(|line| plain(line)).collect();
        let components = self
            .components
            .iter()
            .filter(|component| !names.contains(&plain(component)))
            .map(|component| format!("the component {component}"));
        let targets = self
            .targets
            .iter()
            .filter(|target| !held.contains(&format!("rust-std-{target}").as_str()))
            .map(|target| format!("the target {target}"));
        components.chain(targets).collect()
    }
}

impl fmt::Display for Lacking {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Pinned {
            channel,
            components,
            targets,
        } = &self.pinned;
        match self.parts.as_slice() {
            [] => write!(f, "the Rust toolchain {channel} is not on this machine")?,
            parts => write!(
                f,
                "the Rust toolchain {channel} on this machine lacks {}",
                parts.join(", ")
            )?,
        }
        write!(
            f,
            ", and the lock keeps a member's run from installing it. Ask a team lead or the manager to run \
             `rustup toolchain install {channel} --no-self-update --profile minimal"
        )?;
        for (option, names) in [("--component", components), ("--target", targets)] {
            if !names.is_empty() {
                write!(f, " {option} {}", names.join(","))?;
            }
        }
        f.write_str("`, then add the run again")
    }
}

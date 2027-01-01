//! `build/harness.toml`: each harness member's work folder, the skills a member gets, each vendor's CLI, and the fact
//! store a summon's memories come from.

use std::{
    collections::BTreeMap,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
};

use co_core::{
    Build,
    ConfigError as BuildError,
    MemberName,
    SharedRecord,
};
use serde::Deserialize;
use thiserror::Error;

use crate::{
    Guarding,
    Install,
    Vendor,
    program::{
        Locks,
        Program,
    },
};

/// The harness config's file in the build folder.
pub const FILE: &str = "harness.toml";

/// `build/harness.toml`, the tables a launcher reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct HarnessToml {
    /// Each harness member's row, by name.
    #[serde(default)]
    member: BTreeMap<MemberName, MemberRow>,
    /// What every launcher shares.
    #[serde(default)]
    launcher: LauncherTable,
}

/// A harness member's row, `[member.<name>]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MemberRow {
    /// The member's work folder, under the home.
    pub work: PathBuf,
    /// What holds for this member alone: its card ends with it.
    #[serde(default)]
    note: Option<String>,
}

impl MemberRow {
    /// `text`, the card of its role, with the member's own note as its last line.
    pub fn card(&self, text: String) -> String {
        match &self.note {
            Some(note) => format!("{}\n{note}\n", text.trim_end()),
            None => text,
        }
    }
}

/// `[launcher]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
struct LauncherTable {
    /// The skills each member gets, by their folder under `~/.claude/skills`.
    #[serde(default)]
    skills: Vec<String>,
    /// Each vendor's CLI, `[launcher.adapter.<vendor>]`.
    #[serde(default)]
    adapter: BTreeMap<Vendor, AdapterRow>,
}

/// `[launcher.adapter.<vendor>]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct AdapterRow {
    /// The CLI's executable, under the home.
    executable: PathBuf,
    /// The model id it runs.
    model: String,
    /// How a CLI that serves on this machine is checked; absent for one that serves nowhere. A serving CLI whose table
    /// leaves it out does not start, by the adapter's own check.
    #[serde(default)]
    service: Option<ServiceRow>,
}

/// `[launcher.adapter.<vendor>.service]`: what the launcher asks the CLI's on-machine service, and the line that
/// clears the CLI's own variables from a command.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct ServiceRow {
    /// The line that clears the CLI's variables from each command's shell.
    clear: String,
    /// How many ports the service opens.
    ports: usize,
    /// The path a port is asked, without a token.
    ask: String,
    /// The body of that request.
    #[serde(default)]
    body: String,
    /// The extra headers the request carries, by name; none where the table leaves it out.
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

/// Why `build/harness.toml` gives a launcher no member or CLI.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// The file did not read or parse.
    #[error(transparent)]
    Build(#[from] BuildError),
    /// No row names the member.
    #[error("harness.toml has no [member.{0}] row")]
    NoMember(MemberName),
    /// No table names the vendor's CLI.
    #[error("harness.toml has no [launcher.adapter.{0}] table")]
    NoAdapter(Vendor),
}

impl HarnessToml {
    /// The config in `build`, as the build pinned it.
    pub fn of(build: &Build) -> Result<HarnessToml, ConfigError> {
        Ok(build.read(FILE)?)
    }

    /// The same; one that names no member where the file is not there.
    pub fn if_there(build: &Build) -> Result<HarnessToml, ConfigError> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }

    /// The member's row.
    pub fn member(&self, name: &MemberName) -> Result<&MemberRow, ConfigError> {
        self.member
            .get(name)
            .ok_or_else(|| ConfigError::NoMember(name.clone()))
    }

    /// Each member's work folder under `home`.
    pub fn works(&self, home: &Path) -> BTreeMap<MemberName, PathBuf> {
        let works = self.member.iter();
        works
            .map(|(name, row)| (name.clone(), home.join(&row.work)))
            .collect()
    }

    /// The CLI of each vendor under `home`.
    pub fn programs(&self, home: &Path) -> Vec<PathBuf> {
        let rows = self.launcher.adapter.values();
        rows.map(|row| home.join(&row.executable)).collect()
    }

    /// The vendor's CLI under `home` for the member of `row`: each start of it stands in the member's work folder, is led by
    /// `locks` and is noted in the launcher's `record`.
    pub fn install(
        &self,
        (vendor, member): (Vendor, &MemberRow),
        home: &Path,
        locks: Arc<dyn Locks>,
        record: Arc<SharedRecord>,
    ) -> Result<Install, ConfigError> {
        let row = self
            .launcher
            .adapter
            .get(&vendor)
            .ok_or(ConfigError::NoAdapter(vendor))?;
        Ok(Install {
            model: row.model.clone(),
            folder: record.folder().to_owned(),
            guard: row.service.as_ref().map(|service| Guarding {
                clear: service.clear.clone(),
                ports: service.ports,
                ask: service.ask.clone(),
                body: service.body.clone(),
                headers: service
                    .headers
                    .iter()
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect(),
            }),
            program: Program::new(
                home.join(&row.executable),
                home.join(&member.work),
                locks,
                record,
            ),
        })
    }

    /// The skills each member gets, by their folder name.
    pub fn skills(&self) -> &[String] {
        &self.launcher.skills
    }

    /// Each vendor that serves on this machine whose `service` table is missing or holds an empty value: the file
    /// parses, but that CLI does not start, and the launcher's only word of it is in its log, so `co settings check`
    /// names it here.
    pub fn services_wanted(&self) -> Vec<Vendor> {
        self.launcher
            .adapter
            .iter()
            .filter(|(vendor, _)| vendor.serves())
            .filter(|(_, row)| !row.service.as_ref().is_some_and(ServiceRow::stands))
            .map(|(vendor, _)| *vendor)
            .collect()
    }
}

impl ServiceRow {
    /// Whether every value the check needs stands; an empty one is as good as missing. Mirrors
    /// [`Guarding::stands`](crate::Guarding::stands), which the install maps this into.
    fn stands(&self) -> bool {
        self.ports > 0 && !self.clear.is_empty() && !self.ask.is_empty()
    }
}

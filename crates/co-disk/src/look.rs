//! What would go now, by kind, and what stays and why. A look deletes nothing.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

use co_core::{At, CommandRunner, DiskRules};
use rustix::fs::statvfs;
use serde::{Deserialize, Serialize};

use crate::builds::{BuildFolder, Found};
use crate::clone::Clone;
use crate::size::Size;
use crate::users::{Users, UsersError};

/// The build folder of a clone, at its top.
const TARGET: &str = "target";

/// A machine's disk under the rules of what may go.
pub struct Disk<'a> {
    /// The rules.
    pub rules: &'a DiskRules,
    /// The account's home, where each path of the rules starts.
    pub home: &'a Path,
    /// What runs git.
    pub runner: &'a dyn CommandRunner,
}

/// What a kind of things is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindName {
    /// Build folders.
    Builds,
    /// Folders of what was fetched.
    Caches,
}

/// What would go now, and what stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// When the look began.
    pub looked_at: At,
    /// The free bytes of the disk the home stands on.
    pub free: u64,
    /// Each kind.
    pub kinds: Vec<Kind>,
}

/// The things of one kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kind {
    /// The kind.
    pub kind: KindName,
    /// What would go, the largest first.
    pub goes: Vec<Thing>,
    /// What stays, by name.
    pub stays: Vec<Stay>,
}

/// A folder of which something would go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thing {
    /// Its path from the home on.
    pub name: String,
    /// The bytes that would go.
    pub bytes: u64,
}

/// Something that stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stay {
    /// Its path from the home on.
    pub name: String,
    /// Why, as the owner reads it.
    pub why: String,
}

/// What a folder's look came to.
enum Fate {
    Goes {
        bytes: u64,
        others: Vec<PathBuf>,
    },
    Stays(String),
    /// There is nothing to say about it.
    Nothing,
}

impl Kind {
    fn new(kind: KindName) -> Kind {
        Kind {
            kind,
            goes: Vec::new(),
            stays: Vec::new(),
        }
    }

    /// The bytes that would go.
    pub fn bytes(&self) -> u64 {
        self.goes.iter().map(|thing| thing.bytes).sum()
    }
}

impl Disk<'_> {
    /// The free bytes of the disk `folder` stands on.
    pub fn free(folder: &Path) -> io::Result<u64> {
        let space = statvfs(folder)?;
        Ok(space.f_bavail * space.f_frsize)
    }

    /// What would go now. Where nobody knows who uses what, everything stays.
    pub fn look(&self, now: At, users: &Result<Users, UsersError>) -> io::Result<Look> {
        let mut builds = Kind::new(KindName::Builds);
        for folder in self.build_folders() {
            self.sort(&mut builds, &folder, self.build(&folder, users));
        }
        let mut caches = Kind::new(KindName::Caches);
        for cache in &self.rules.caches {
            let folder = self.home.join(&cache.path);
            self.sort(&mut caches, &folder, self.cache(&folder, users));
        }
        let mut kinds = vec![builds, caches];
        for kind in &mut kinds {
            kind.goes
                .sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
            kind.stays.sort_by(|a, b| a.name.cmp(&b.name));
        }
        Ok(Look {
            looked_at: now,
            free: Disk::free(self.home)?,
            kinds,
        })
    }

    /// The build folders the rules name, and those of the clones side by side in the folders they name.
    fn build_folders(&self) -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = self.rules.builds.iter().map(|path| self.home.join(path)).collect();
        for beside in &self.rules.clones {
            // A folder that is not there holds no clone.
            let clones = fs::read_dir(self.home.join(beside)).into_iter().flatten().flatten();
            folders.extend(clones.map(|clone| clone.path().join(TARGET)));
        }
        folders.retain(|folder| fs::symlink_metadata(folder).is_ok());
        folders
    }

    fn sort(&self, kind: &mut Kind, folder: &Path, fate: io::Result<Fate>) {
        match fate {
            Ok(Fate::Nothing) => {}
            Ok(Fate::Goes { bytes, others }) => {
                kind.goes.push(Thing {
                    name: self.name(folder),
                    bytes,
                });
                kind.stays.extend(others.iter().map(|other| Stay {
                    name: self.name(other),
                    why: "cargo did not write it".to_owned(),
                }));
            }
            Ok(Fate::Stays(why)) => kind.stays.push(Stay {
                name: self.name(folder),
                why,
            }),
            Err(error) => kind.stays.push(Stay {
                name: self.name(folder),
                why: format!("it does not read: {error}"),
            }),
        }
    }

    fn name(&self, path: &Path) -> String {
        path.strip_prefix(self.home).unwrap_or(path).display().to_string()
    }

    fn build(&self, folder: &Path, users: &Result<Users, UsersError>) -> io::Result<Fate> {
        let build = BuildFolder(folder);
        if let Some(why) = self.fenced(folder)? {
            return Ok(Fate::Stays(why));
        }
        if !build.is_cargos() {
            return Ok(Fate::Stays("it is no build folder of cargo's".to_owned()));
        }
        let named = self.rules.builds.iter().any(|path| self.home.join(path) == folder);
        if !named && let Some(why) = self.clone_keeps(folder)? {
            return Ok(Fate::Stays(why));
        }
        let Found {
            cargos,
            others,
            building,
        } = build.found()?;
        if building {
            return Ok(Fate::Stays("a build runs in it".to_owned()));
        }
        if let Some(why) = Disk::used(folder, users) {
            return Ok(Fate::Stays(why));
        }
        let mut size = Size::default();
        for path in &cargos {
            size.add(path)?;
        }
        Ok(match cargos.is_empty() && others.is_empty() {
            true => Fate::Nothing,
            false => Fate::Goes {
                bytes: size.bytes,
                others,
            },
        })
    }

    fn cache(&self, folder: &Path, users: &Result<Users, UsersError>) -> io::Result<Fate> {
        if fs::symlink_metadata(folder).is_err_and(|error| error.kind() == io::ErrorKind::NotFound) {
            return Ok(Fate::Nothing);
        }
        if let Some(why) = self.fenced(folder)?.or_else(|| Disk::used(folder, users)) {
            return Ok(Fate::Stays(why));
        }
        let mut size = Size::default();
        size.add(folder)?;
        Ok(Fate::Goes {
            bytes: size.bytes,
            others: Vec::new(),
        })
    }

    /// Why nothing in `folder` may go, whatever it holds.
    fn fenced(&self, folder: &Path) -> io::Result<Option<String>> {
        let within = folder.strip_prefix(self.home).unwrap_or(Path::new(""));
        let plain = within.components().all(|part| matches!(part, Component::Normal(_)));
        if !plain
            || within.as_os_str().is_empty()
            || fs::canonicalize(folder)? != fs::canonicalize(self.home)?.join(within)
        {
            return Ok(Some("a link leads to it, or it stands outside the home".to_owned()));
        }
        let held = fs::symlink_metadata(folder)?;
        if !held.is_dir() || held.dev() != fs::metadata(self.home)?.dev() {
            return Ok(Some("it is no folder of this disk".to_owned()));
        }
        let kept = |keep: &PathBuf| {
            let keep = self.home.join(keep);
            folder.starts_with(&keep) || keep.starts_with(folder)
        };
        Ok(self
            .rules
            .keep
            .iter()
            .any(kept)
            .then(|| "the settings keep it".to_owned()))
    }

    /// Why the clone that `folder` stands in keeps it; none for a clone of ours that another place holds whole.
    fn clone_keeps(&self, folder: &Path) -> io::Result<Option<String>> {
        let Some(top) = folder.parent() else {
            return Ok(Some("it stands in no clone".to_owned()));
        };
        let clone = Clone {
            top: &fs::canonicalize(top)?,
            runner: self.runner,
        };
        let Some(origin) = clone.origin() else {
            return Ok(Some("it stands in no clone".to_owned()));
        };
        if !self.rules.repos.contains(&origin) {
            return Ok(Some(format!("the settings do not name {origin}")));
        }
        let unread = |error| io::Error::other(format!("git: {error}"));
        if clone.tracks(&clone.top.join(TARGET)).map_err(unread)? {
            return Ok(Some("git tracks a file in it".to_owned()));
        }
        if clone.unsaved().map_err(unread)? {
            return Ok(Some("its clone holds work that stands nowhere else".to_owned()));
        }
        Ok(None)
    }

    /// Who uses `folder` now, in words.
    fn used(folder: &Path, users: &Result<Users, UsersError>) -> Option<String> {
        let users = match users {
            Ok(users) => users,
            Err(error) => return Some(format!("nobody knows who uses it: {error}")),
        };
        // The system names an open file by its path without links.
        let folder = &fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
        if let Some(open) = users.process_in(folder) {
            return Some(format!("{} uses it (process {})", open.program, open.pid));
        }
        users.mounts_near(folder).then(|| "a container mounts it".to_owned())
    }
}

//! What would go now, by kind, and what stays and why. A look deletes nothing.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

use co_core::{At, Cache, CommandRunner, DiskRules};
use rustix::fs::statvfs;
use serde::{Deserialize, Serialize};

use crate::builds::{BuildFolder, Found, Held};
use crate::clone::Clone;
use crate::run::ASIDE;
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

/// What a folder is at one moment.
pub(crate) enum Examined {
    /// Some of it may go.
    Goes(Goods),
    /// It stays whole, and why.
    Stays(String),
    /// There is nothing to say about it.
    Nothing,
}

/// What may go of a folder.
pub(crate) struct Goods {
    pub(crate) paths: Vec<PathBuf>,
    /// What stays in it.
    pub(crate) others: Vec<PathBuf>,
    /// What keeps its program from working in it.
    pub(crate) held: Held,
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
            self.sort(&mut builds, &folder, users);
        }
        let mut caches = Kind::new(KindName::Caches);
        for cache in &self.rules.caches {
            let folder = self.home.join(&cache.path);
            self.sort(&mut caches, &folder, users);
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

    fn sort(&self, kind: &mut Kind, folder: &Path, users: &Result<Users, UsersError>) {
        let examined = self.examine(kind.kind, folder, &|folder| Disk::used(folder, users));
        let stays = |why| Stay {
            name: self.name(folder),
            why,
        };
        let goods = match examined {
            Ok(Examined::Nothing) => return,
            Ok(Examined::Stays(why)) => return kind.stays.push(stays(why)),
            Err(error) => return kind.stays.push(stays(format!("it does not read: {error}"))),
            Ok(Examined::Goes(goods)) => goods,
        };
        // Counting takes long, and no build waits for it.
        drop(goods.held);
        match Size::of(&goods.paths) {
            Ok(bytes) => kind.goes.push(Thing {
                name: self.name(folder),
                bytes,
            }),
            Err(error) => return kind.stays.push(stays(format!("it does not read: {error}"))),
        }
        kind.stays.extend(goods.others.iter().map(|other| Stay {
            name: self.name(other),
            why: "cargo did not write it".to_owned(),
        }));
    }

    fn name(&self, path: &Path) -> String {
        path.strip_prefix(self.home).unwrap_or(path).display().to_string()
    }

    /// What `folder` is now. `used` says who uses it, asked once its locks are held.
    pub(crate) fn examine(
        &self,
        kind: KindName,
        folder: &Path,
        used: &dyn Fn(&Path) -> Option<String>,
    ) -> io::Result<Examined> {
        if fs::symlink_metadata(folder).is_err_and(|error| error.kind() == io::ErrorKind::NotFound) {
            return Ok(Examined::Nothing);
        }
        if let Some(why) = self.fenced(folder)? {
            return Ok(Examined::Stays(why));
        }
        let goods = match kind {
            KindName::Builds => self.build(folder)?,
            KindName::Caches => self.cache(folder)?,
        };
        Ok(match goods {
            Examined::Goes(_) => used(folder).map_or(goods, Examined::Stays),
            stays => stays,
        })
    }

    fn build(&self, folder: &Path) -> io::Result<Examined> {
        let build = BuildFolder(folder);
        if !build.is_cargos() {
            return Ok(Examined::Stays("it is no build folder of cargo's".to_owned()));
        }
        let named = self.rules.builds.iter().any(|path| self.home.join(path) == folder);
        let beside =
            |clones: &PathBuf| folder.parent().and_then(Path::parent) == Some(self.home.join(clones).as_path());
        if !named && !self.rules.clones.iter().any(beside) {
            return Ok(Examined::Stays("the settings do not name it".to_owned()));
        }
        if !named && let Some(why) = self.clone_keeps(folder)? {
            return Ok(Examined::Stays(why));
        }
        let found = build.found()?;
        let Some(held) = found.hold()? else {
            return Ok(Examined::Stays("a build runs in it".to_owned()));
        };
        // Listed again: a build that ended before the locks were taken may have left more.
        let Found { cargos, others, .. } = build.found()?;
        Ok(match cargos.is_empty() && others.is_empty() {
            true => Examined::Nothing,
            false => Examined::Goes(Goods {
                paths: cargos,
                others,
                held,
            }),
        })
    }

    /// A folder that is no cache of the rules stays.
    fn cache(&self, folder: &Path) -> io::Result<Examined> {
        let named = |cache: &&Cache| self.home.join(&cache.path) == folder;
        let Some(cache) = self.rules.caches.iter().find(named) else {
            return Ok(Examined::Stays("the settings do not name it".to_owned()));
        };
        let Some(held) = Held::of(cache.locks.iter().map(|lock| self.home.join(lock)))? else {
            return Ok(Examined::Stays("a program fetches into it".to_owned()));
        };
        let mut paths = fs::read_dir(folder)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?;
        // A run's own folder, which one that died may have left.
        paths.retain(|path| path.file_name().is_none_or(|name| name != ASIDE));
        Ok(match paths.is_empty() {
            true => Examined::Nothing,
            false => Examined::Goes(Goods {
                paths,
                others: Vec::new(),
                held,
            }),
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
        let folder = fs::canonicalize(folder)?;
        let kept = |keep: &PathBuf| {
            let keep = self.home.join(keep);
            // One folder has more than one spelling on a disk that takes `Ada` for `ada`.
            let keep = fs::canonicalize(&keep).unwrap_or(keep);
            folder.starts_with(&keep) || keep.starts_with(&folder)
        };
        Ok(self
            .rules
            .keep
            .iter()
            .any(kept)
            .then(|| "the settings keep it".to_owned()))
    }

    /// A folder the settings keep that is not there: a word that holds nothing, such as a misspelt one.
    pub(crate) fn lost_keep(&self) -> Option<&PathBuf> {
        self.rules.keep.iter().find(|keep| !self.home.join(keep).exists())
    }

    /// Why the clone that `folder` stands in keeps it; none for a clone of a named repository.
    /// What its owner changed there does not count: only what cargo wrote goes.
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
        let tracks = clone.tracks(&clone.top.join(TARGET));
        if tracks.map_err(|error| io::Error::other(format!("git: {error}")))? {
            return Ok(Some("git tracks a file in it".to_owned()));
        }
        Ok(None)
    }

    /// Who uses `folder` now, in words.
    pub(crate) fn used(folder: &Path, users: &Result<Users, UsersError>) -> Option<String> {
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

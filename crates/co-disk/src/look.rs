//! What would go now, by kind, and what stays and why. A look deletes nothing.

use std::{
    fs,
    io,
    os::unix::fs::MetadataExt as _,
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    CommandRunner,
    IfThere as _,
};
use co_sys::{
    FreeSpace as _,
    Size,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    builds::{
        BuildFolder,
        Found,
        Held,
    },
    clone::{
        CloneError,
        Clones,
    },
    images::Images,
    rules::{
        Cache,
        DiskRules,
    },
    run::ASIDE,
    unpressed::Unpressed,
    users::{
        Users,
        UsersError,
    },
};

/// The build folder of a clone, at its top.
const TARGET: &str = "target";
/// The folder a package manager installs into, beside its lockfile.
pub(crate) const PACKAGES: &str = "node_modules";

/// A machine's disk under the rules of what may go.
pub struct Disk<'a> {
    /// The rules.
    pub rules: &'a DiskRules,
    /// The account's home, where each path of the rules starts.
    pub home: &'a Path,
    /// What runs git.
    pub runner: &'a dyn CommandRunner,
    /// What holds a thing back where no press asked for it; none for a press.
    pub unpressed: Option<Unpressed<'a>>,
}

/// What a kind of things is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindName {
    /// Build folders.
    Builds,
    /// Folders of what was fetched.
    Caches,
    /// Folders of packages that a lockfile installs again.
    Packages,
    /// Docker's images that their registry holds too.
    Images,
    /// Members' folders of work that is done.
    Folders,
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
    /// What would go now. Where nobody knows who uses what, everything stays.
    pub fn look(&self, now: At, users: &Result<Users, UsersError>) -> io::Result<Look> {
        let clones = Clones::of(self.runner);
        let mut builds = Kind::new(KindName::Builds);
        if self.takes(KindName::Builds) {
            for folder in self.build_folders() {
                self.sort(&mut builds, &folder, users, &clones);
            }
        }
        let mut caches = Kind::new(KindName::Caches);
        if self.takes(KindName::Caches) {
            for cache in &self.rules.caches {
                let folder = self.home.join(&cache.path);
                self.sort(&mut caches, &folder, users, &clones);
            }
        }
        let mut packages = Kind::new(KindName::Packages);
        if self.takes(KindName::Packages) {
            for folder in self.package_folders(&mut packages, &clones) {
                self.sort(&mut packages, &folder, users, &clones);
            }
        }
        let mut images = Kind::new(KindName::Images);
        if self.takes(KindName::Images) {
            self.images().sort(&mut images, users);
        }
        let mut kinds = vec![builds, caches, packages, images];
        for kind in &mut kinds {
            kind.goes
                .sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
            kind.stays.sort_by(|a, b| a.name.cmp(&b.name));
        }
        Ok(Look {
            looked_at: now,
            free: self.home.free_space()?,
            kinds,
        })
    }

    /// Whether things of `kind` go at all.
    fn takes(&self, kind: KindName) -> bool {
        self.unpressed
            .as_ref()
            .is_none_or(|unpressed| unpressed.takes(kind))
    }

    /// Docker's images under the rules.
    pub(crate) fn images(&self) -> Images<'_> {
        Images {
            runner: self.runner,
            named: &self.rules.images,
        }
    }

    /// The build folders the rules name, and those of the clones side by side in the folders they name.
    fn build_folders(&self) -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = self
            .rules
            .builds
            .iter()
            .map(|path| self.home.join(path))
            .collect();
        folders.extend(self.clones().map(|clone| clone.join(TARGET)));
        folders.retain(|folder| fs::symlink_metadata(folder).is_ok());
        folders
    }

    /// The folders that a lockfile of a clone installs into. A clone that did not read stays in `packages`, with why.
    fn package_folders(&self, packages: &mut Kind, clones: &Clones<'_>) -> Vec<PathBuf> {
        let mut folders = Vec::new();
        for top in self.clones() {
            // git names a clone by its path without links.
            let Ok(real) = fs::canonicalize(&top) else {
                continue
            };
            if !Clones::origin(&real)
                .is_some_and(|origin| self.rules.repos.contains(&origin))
            {
                continue;
            }
            match clones.kept(&real) {
                Ok(kept) => folders.extend(
                    kept.installs()
                        .iter()
                        .map(|folder| top.join(folder).join(PACKAGES)),
                ),
                Err(error) => packages.stays.push(Stay {
                    name: self.name(&top),
                    why: format!("it does not read: {error}"),
                }),
            }
        }
        folders.retain(|folder| fs::symlink_metadata(folder).is_ok());
        folders
    }

    /// What stands side by side in the folders of clones, by its path without links.
    fn clones(&self) -> impl Iterator<Item = PathBuf> {
        let beside = self
            .rules
            .clones
            .iter()
            .map(|beside| self.home.join(beside));
        // A folder that is not there holds no clone.
        beside.flat_map(|beside| {
            fs::read_dir(beside)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
        })
    }

    /// The clone that `folder` stands in, where the rules name the folder that holds it.
    fn clone_around<'f>(&self, folder: &'f Path) -> Option<&'f Path> {
        let beside = |top: &&Path| {
            self.rules
                .clones
                .iter()
                .any(|clones| top.parent() == Some(&self.home.join(clones)))
        };
        folder.ancestors().skip(1).find(beside)
    }

    fn sort(
        &self,
        kind: &mut Kind,
        folder: &Path,
        users: &Result<Users, UsersError>,
        clones: &Clones<'_>,
    ) {
        let examined = self.examine(
            kind.kind,
            folder,
            &|folder| Disk::used(folder, users),
            clones,
        );
        let stays = |why| Stay {
            name: self.name(folder),
            why,
        };
        let goods = match examined {
            Ok(Examined::Nothing) => return,
            Ok(Examined::Stays(why)) => return kind.stays.push(stays(why)),
            Err(error) => {
                return kind.stays.push(stays(format!("it does not read: {error}")))
            }
            Ok(Examined::Goes(goods)) => goods,
        };
        // Counting takes long, and no build waits for it.
        drop(goods.held);
        match Size::of(&goods.paths) {
            Ok(bytes) => kind.goes.push(Thing {
                name: self.name(folder),
                bytes,
            }),
            Err(error) => {
                return kind.stays.push(stays(format!("it does not read: {error}")))
            }
        }
        kind.stays.extend(goods.others.iter().map(|other| Stay {
            name: self.name(other),
            why: "cargo did not write it".to_owned(),
        }));
    }

    pub(crate) fn name(&self, path: &Path) -> String {
        path.strip_prefix(self.home)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    /// What `folder` is now, by what `clones` read. `used` says who uses it, asked once its locks are held.
    pub(crate) fn examine(
        &self,
        kind: KindName,
        folder: &Path,
        used: &dyn Fn(&Path) -> Option<String>,
        clones: &Clones<'_>,
    ) -> io::Result<Examined> {
        if let Ok(None) = fs::symlink_metadata(folder).if_there() {
            return Ok(Examined::Nothing);
        }
        if let Some(why) = self.fenced(folder)? {
            return Ok(Examined::Stays(why));
        }
        let goods = match kind {
            KindName::Builds => self.build(folder, clones)?,
            KindName::Caches => self.cache(folder)?,
            KindName::Packages => self.packages(folder, clones)?,
            KindName::Images => {
                return Ok(Examined::Stays("an image is no folder".to_owned()))
            }
            KindName::Folders => {
                return Ok(Examined::Stays("it goes once its work is done".to_owned()))
            }
        };
        // Who works in a clone reads its packages at any moment.
        let using = match kind {
            KindName::Builds
            | KindName::Caches
            | KindName::Images
            | KindName::Folders => folder,
            KindName::Packages => self.clone_around(folder).unwrap_or(folder),
        };
        let Examined::Goes(goods) = goods else {
            return Ok(goods);
        };
        let kept = match &self.unpressed {
            Some(unpressed) => {
                unpressed.keeps(&goods.paths, self.clone_around(folder))?
            }
            None => None,
        };
        // Asked last: no lock holds packages, and a program may start while each file's time is read.
        let kept = kept.or_else(|| used(using));
        Ok(kept.map_or(Examined::Goes(goods), Examined::Stays))
    }

    fn build(&self, folder: &Path, clones: &Clones<'_>) -> io::Result<Examined> {
        let build = BuildFolder(folder);
        if !build.is_cargos() {
            return Ok(Examined::Stays(
                "it is no build folder of cargo's".to_owned(),
            ));
        }
        let named = self
            .rules
            .builds
            .iter()
            .any(|path| self.home.join(path) == folder);
        if named && self.unpressed.is_some() {
            return Ok(Examined::Stays("it goes at a press alone".to_owned()));
        }
        if !named {
            let Some(top) = self
                .clone_around(folder)
                .filter(|top| folder.parent() == Some(top))
            else {
                return Ok(Examined::Stays(
                    "we don't know what it is, so it stays".to_owned(),
                ));
            };
            if let Some(why) = self.clone_keeps(top, folder, clones)? {
                return Ok(Examined::Stays(why));
            }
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
            return Ok(Examined::Stays(
                "we don't know what it is, so it stays".to_owned(),
            ));
        };
        if cache.by_press && self.unpressed.is_some() {
            return Ok(Examined::Stays("it goes at a press alone".to_owned()));
        }
        let Some(held) = Held::of(cache.locks.iter().map(|lock| self.home.join(lock)))?
        else {
            return Ok(Examined::Stays("a program fetches into it".to_owned()));
        };
        Disk::whole(folder, held)
    }

    /// Packages go only where the same ones are installed again.
    fn packages(&self, folder: &Path, clones: &Clones<'_>) -> io::Result<Examined> {
        let (Some(top), Some(beside)) = (self.clone_around(folder), folder.parent())
        else {
            return Ok(Examined::Stays(
                "we don't know what it is, so it stays".to_owned(),
            ));
        };
        if let Some(why) = self.clone_keeps(top, folder, clones)? {
            return Ok(Examined::Stays(why));
        }
        let (top, beside) = (fs::canonicalize(top)?, fs::canonicalize(beside)?);
        let again = clones
            .kept(&top)
            .and_then(|kept| kept.installs_again(&beside));
        match again.map_err(Disk::unanswered)? {
            true => Disk::whole(folder, Held::default()),
            false => Ok(Examined::Stays(
                "we couldn't install exactly the same again".to_owned(),
            )),
        }
    }

    /// All that stands in `folder`, but the folder of a run, which one that died may have left.
    fn whole(folder: &Path, held: Held) -> io::Result<Examined> {
        let mut paths = fs::read_dir(folder)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?;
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

    fn unanswered(error: CloneError) -> io::Error {
        match error {
            CloneError::Io(error) => error,
            error => io::Error::other(error),
        }
    }

    /// Why nothing in `folder` may go, whatever it holds.
    pub(crate) fn fenced(&self, folder: &Path) -> io::Result<Option<String>> {
        let within = folder.strip_prefix(self.home).unwrap_or(Path::new(""));
        let plain = within
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if !plain
            || within.as_os_str().is_empty()
            || fs::canonicalize(folder)? != fs::canonicalize(self.home)?.join(within)
        {
            return Ok(Some("it belongs to another place".to_owned()));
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
            .then(|| "it is marked to be kept".to_owned()))
    }

    /// Why the clone at `top` keeps `folder`; none for a clone of a named repository. What its owner changed there does
    /// not count: only what a program writes again goes.
    fn clone_keeps(
        &self,
        top: &Path,
        folder: &Path,
        clones: &Clones<'_>,
    ) -> io::Result<Option<String>> {
        let top = fs::canonicalize(top)?;
        let Some(origin) = Clones::origin(&top) else {
            return Ok(Some("it belongs to no repository".to_owned()));
        };
        if !self.rules.repos.contains(&origin) {
            return Ok(Some(format!(
                "we don't know its repository {origin}, so it stays"
            )));
        }
        let folder = fs::canonicalize(folder)?;
        let tracks = clones.kept(&top).and_then(|kept| kept.tracks(&folder));
        if tracks.map_err(Disk::unanswered)? {
            return Ok(Some("it has a file that is part of the code".to_owned()));
        }
        Ok(None)
    }

    /// Who uses `folder` now, in words.
    pub(crate) fn used(
        folder: &Path,
        users: &Result<Users, UsersError>,
    ) -> Option<String> {
        let users = match users {
            Ok(users) => users,
            Err(error) => return Some(format!("we can't tell who uses it: {error}")),
        };
        // The system names an open file by its path without links.
        let folder = &fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
        if let Some(open) = users.process_in(folder) {
            return Some(format!(
                "{} is using it (process {})",
                open.program, open.pid
            ));
        }
        users.container_near(folder)
    }
}

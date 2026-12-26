//! A Foundry project of a commit: which contracts it has, what they import, and which compiler they ask for. Nothing of it
//! is started, and nothing outside its repository is read.

use crate::{
    contracts::{
        NoContracts,
        is_contract,
        is_test,
    },
    texts::{
        Files,
        Texts,
    },
};
use co_core::{
    pattern,
    regex::Regex,
};
use co_solc::Solc;
use serde::Deserialize;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    path::{
        Component,
        Path,
        PathBuf,
    },
    sync::LazyLock,
};

/// The settings of a project.
pub(crate) const SETTINGS: &str = "foundry.toml";
/// The folders of what is no project of the repository's own.
const BESIDE: [&str; 4] = ["lib", "node_modules", "test", "tests"];
/// Which paths stand for which others, a line each.
pub(crate) const REMAPPINGS: &str = "remappings.txt";

/// What a file imports.
static IMPORT: LazyLock<Regex> = pattern!(r#"(?m)^\s*import\b[^;"']*["']([^"'\n]+)["']"#);
/// The versions that a file allows.
static PRAGMA: LazyLock<Regex> = pattern!(r"(?m)^\s*pragma\s+solidity\s+([^;]+);");
/// One bound of them.
static BOUND: LazyLock<Regex> =
    pattern!(r"(\^|~|>=|<=|>|<|=)?\s*v?(\d+)(?:\.(\d+))?(?:\.(\d+))?");

/// What `foundry.toml` says, as far as the contracts are read by it.
#[derive(Debug, Default, Deserialize)]
struct Foundry {
    #[serde(default)]
    profile: BTreeMap<String, Profile>,
}

#[derive(Debug, Default, Deserialize)]
struct Profile {
    src: Option<String>,
    libs: Option<Vec<String>>,
    remappings: Option<Vec<String>>,
    #[serde(alias = "solc_version", alias = "solc-version")]
    solc: Option<String>,
    #[serde(alias = "evm-version")]
    evm_version: Option<String>,
}

/// A project with the text of all that its contracts import.
pub(crate) struct Project {
    /// Its folder in the repository; empty or with a slash behind it.
    pub(crate) folder: String,
    /// Its own contracts, tests aside, by their paths below the folder.
    pub(crate) own: BTreeSet<String>,
    /// Those and all that they import, by the paths that they are imported by.
    pub(crate) texts: Texts,
    pub(crate) remappings: Vec<String>,
    pub(crate) evm_version: Option<String>,
    /// The version of the compiler that the settings name.
    solc: Option<String>,
}

impl Project {
    /// The folder of each project among `paths`, those of a commit: one among libraries or tests is none.
    pub(crate) fn folders(paths: &[String]) -> Vec<&str> {
        let folders = paths.iter().filter_map(|path| path.strip_suffix(SETTINGS));
        let folders = folders.filter(|folder| folder.is_empty() || folder.ends_with('/'));
        folders
            .filter(|folder| !folder.split('/').any(|part| BESIDE.contains(&part)))
            .collect()
    }

    /// The project in `folder` of `files`, whose commit holds `paths`.
    pub(crate) fn read(
        folder: &str,
        files: &Files<'_>,
        paths: &[String],
    ) -> Result<Project, NoContracts> {
        let below = paths.iter().filter_map(|path| path.strip_prefix(folder));
        let held: BTreeSet<&str> = below.collect();
        let settings = [SETTINGS, REMAPPINGS].map(|file| format!("{folder}{file}"));
        let texts = files.texts(settings.iter().map(String::as_str))?;
        let [settings, listed] =
            settings.map(|file| texts.get(&file).cloned().unwrap_or_default());
        let mut foundry: Foundry =
            toml::from_str(&settings).map_err(|_| NoContracts::Settings)?;
        let profile = foundry.profile.remove("default").unwrap_or_default();
        let src = profile.src.unwrap_or_else(|| {
            let has = held.iter().any(|path| path.starts_with("src/"));
            if has { "src" } else { "contracts" }.to_owned()
        });
        let src = Self::within(&src).ok_or(NoContracts::Outside)?;
        let libs = profile.libs.unwrap_or_else(|| vec!["lib".to_owned()]);
        let in_libs =
            |path: &str| libs.iter().any(|lib| Path::new(path).starts_with(lib));
        let own: BTreeSet<String> = held
            .iter()
            .filter(|path| path.ends_with(".sol") && Path::new(path).starts_with(&src))
            .filter(|path| !is_test(path) && !in_libs(path))
            .map(|path| (*path).to_owned())
            .collect();
        let mut remappings = profile.remappings.unwrap_or_default();
        let listed = listed
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty());
        remappings.extend(listed.map(str::to_owned));
        let mut project = Project {
            folder: folder.to_owned(),
            own,
            texts: Texts::new(),
            remappings,
            evm_version: profile.evm_version,
            solc: profile.solc,
        };
        let disk = Disk::of(files.clone, folder)?;
        project
            .remappings
            .extend(disk.remappings(&libs, &project.remappings));
        project.gather(&disk, files, &held)?;
        Ok(project)
    }

    /// `path` without its `.`; none where it leads out of the folder that it is below.
    fn within(path: &str) -> Option<PathBuf> {
        let mut within = PathBuf::new();
        for part in Path::new(path).components() {
            match part {
                Component::Normal(name) => within.push(name),
                Component::CurDir => {}
                Component::ParentDir => {
                    if !within.pop() {
                        return None;
                    }
                }
                Component::RootDir | Component::Prefix(_) => return None,
            }
        }
        Some(within)
    }

    /// Reads its contracts and, round by round, what those import that were read: from the commit, or from the folder where a
    /// library is a repository of its own. What is in neither is left to solc, which names it.
    fn gather(
        &mut self,
        disk: &Disk,
        files: &Files<'_>,
        held: &BTreeSet<&str>,
    ) -> Result<(), NoContracts> {
        let mut open: BTreeSet<String> = self.own.clone();
        let mut asked = BTreeSet::new();
        while !open.is_empty() {
            let (inside, beside): (Vec<String>, Vec<String>) = open
                .into_iter()
                .partition(|path| held.contains(path.as_str()));
            let named: Vec<String> = inside
                .iter()
                .map(|path| format!("{}{path}", self.folder))
                .collect();
            let mut read = Texts::new();
            for (path, text) in files.texts(named.iter().map(String::as_str))? {
                let below = path.strip_prefix(&self.folder).map(str::to_owned);
                read.extend(below.map(|below| (below, text)));
            }
            for path in beside {
                let text = disk.text(&path)?;
                read.extend(text.map(|text| (path, text)));
            }
            open = BTreeSet::new();
            for (path, text) in &read {
                let imports = IMPORT.captures_iter(text);
                let imports = imports.filter_map(|found| found.get(1));
                for import in imports {
                    let name = self.resolved(path, import.as_str());
                    open.extend(name.filter(|name| asked.insert(name.clone())));
                }
            }
            open.retain(|path| {
                !read.contains_key(path) && !self.texts.contains_key(path)
            });
            self.texts.extend(read);
        }
        Ok(())
    }

    /// The path that solc looks for where the file `from` imports `import`; none where it leads out of the project.
    fn resolved(&self, from: &str, import: &str) -> Option<String> {
        let relative = import.starts_with("./") || import.starts_with("../");
        let path = match (relative, from.rsplit_once('/')) {
            (true, Some((folder, _))) => format!("{folder}/{import}"),
            _ => import.to_owned(),
        };
        let path = match relative {
            true => Self::within(&path)?.to_str()?.to_owned(),
            false => path,
        };
        let remappings = self.remappings.iter().filter_map(|line| {
            let (prefix, target) = line.split_once('=')?;
            let (context, prefix) = prefix.split_once(':').unwrap_or(("", prefix));
            let rest = path.strip_prefix(prefix)?;
            let size = (context.len(), prefix.len());
            from.starts_with(context)
                .then(|| (size, format!("{target}{rest}")))
        });
        // The last of the longest counts, as solc has it.
        let best = remappings.max_by_key(|(size, _)| *size);
        let path = best.map_or(path, |(_, path)| path);
        Some(Self::within(&path)?.to_str()?.to_owned())
    }

    /// The compiler that its settings name, else the newest one kept here that all its files allow.
    pub(crate) fn compiler(
        &self,
        home: &Path,
        more: &[String],
    ) -> Result<Solc, NoContracts> {
        if let Some(version) = &self.solc {
            if !Solc::is_version(version) {
                return Err(NoContracts::NoVersion);
            }
            return Ok(Solc::kept(version, home, more)?);
        }
        let bounds = self
            .texts
            .values()
            .flat_map(|text| PRAGMA.captures_iter(text));
        let bounds: BTreeSet<&str> = bounds
            .filter_map(|found| Some(found.get(1)?.as_str()))
            .collect();
        let known: Vec<&str> = Solc::known().collect();
        let mut allowed = known
            .into_iter()
            .rev()
            .filter(|version| bounds.iter().all(|bounds| allows(bounds, version)));
        let newest = allowed.next().ok_or(NoContracts::NoVersion)?;
        let refused = match Solc::kept(newest, home, more) {
            Ok(solc) => return Ok(solc),
            Err(refused) => refused,
        };
        let older = allowed.find_map(|version| Solc::kept(version, home, more).ok());
        Ok(older.ok_or(refused)?)
    }
}

/// Whether `bounds`, what a `pragma solidity` says, hold `version`.
fn allows(bounds: &str, version: &str) -> bool {
    let numbers = |text: &str| -> Vec<u32> {
        text.split('.')
            .filter_map(|part| part.parse().ok())
            .collect()
    };
    let version = numbers(version);
    bounds.split("||").any(|either| {
        let bounds: Vec<_> = BOUND.captures_iter(either).collect();
        !bounds.is_empty()
            && bounds.iter().all(|bound| {
                let given: Vec<u32> = (2..5)
                    .filter_map(|part| bound.get(part)?.as_str().parse().ok())
                    .collect();
                let same = |count: usize| {
                    version
                        .iter()
                        .zip(&given)
                        .take(count)
                        .all(|(one, other)| one == other)
                };
                let order = version.cmp(&given);
                match bound.get(1).map(|sign| sign.as_str()) {
                    // Below version 1 the second number tells of what no longer fits.
                    Some("^" | "~") => order.is_ge() && same(2),
                    Some(">=") => order.is_ge(),
                    Some("<=") => order.is_le() || same(3),
                    Some(">") => order.is_gt() && !same(3),
                    Some("<") => order.is_lt(),
                    _ => same(3),
                }
            })
    })
}

/// The project's folder as it lies on the disk, for the libraries that are repositories of their own.
struct Disk {
    /// The clone, by its path without links.
    clone: PathBuf,
    /// The project's folder in it.
    folder: PathBuf,
}

impl Disk {
    fn of(clone: &Path, folder: &str) -> Result<Disk, NoContracts> {
        let clone = clone.canonicalize().map_err(|_| NoContracts::Folder)?;
        Ok(Disk {
            folder: clone.join(folder),
            clone,
        })
    }

    /// The text of the contracts in the file `path`, one of the project; none where there is none. A link out of the clone is
    /// refused.
    fn text(&self, path: &str) -> Result<Option<String>, NoContracts> {
        if !is_contract(path) {
            return Ok(None);
        }
        let Ok(file) = self.folder.join(path).canonicalize() else {
            return Ok(None);
        };
        if !file.starts_with(&self.clone) {
            return Err(NoContracts::Outside);
        }
        Ok(fs::read_to_string(file).ok())
    }

    /// What forge takes for each library in the folders `libs` that `given` says nothing of.
    fn remappings(&self, libs: &[String], given: &[String]) -> Vec<String> {
        let mut found = Vec::new();
        for lib in libs.iter().filter(|lib| Project::within(lib).is_some()) {
            let Ok(entries) = fs::read_dir(self.folder.join(lib)) else {
                continue;
            };
            let names =
                entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
            let mut names: Vec<String> = names.collect();
            names.sort();
            for name in names {
                let prefix = format!("{name}/=");
                if given.iter().any(|line| line.starts_with(&prefix)) {
                    continue;
                }
                let at = self.folder.join(lib).join(&name);
                let inner = ["src/", "contracts/"];
                let inner = inner.into_iter().find(|inner| at.join(inner).is_dir());
                let inner = inner.unwrap_or_default();
                let lib = lib.trim_end_matches('/');
                found.push(format!("{prefix}{lib}/{name}/{inner}"));
            }
        }
        found
    }
}

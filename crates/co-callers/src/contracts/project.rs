//! A Foundry project of a commit: which contracts it has, what they import, and which compiler they ask for. Nothing of it
//! is started.

use crate::{
    NoPart,
    contracts::{
        NoContracts,
        solc::{
            Installed,
            Solc,
            Version,
        },
    },
    libraries::Whole,
    texts::Texts,
};
use co_core::{
    SolidityPath as _,
    pattern,
    regex::Regex,
};
use serde::Deserialize;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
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

/// How many files deep one may import others: each step asks git once more.
const DEEPEST: usize = 100;
/// How many remappings a project may have: each import is compared with all.
const MOST_REMAPPINGS: usize = 1000;

/// What a file imports.
static IMPORT: LazyLock<Regex> = pattern!(r#"(?m)^\s*import\b[^;"']*["']([^"'\n]+)["']"#);
/// The versions that a file allows.
static PRAGMA: LazyLock<Regex> = pattern!(r"(?m)^\s*pragma\s+solidity\s+([^;]+);");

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

/// Which paths stand for which others, as forge has it.
#[derive(Debug)]
struct Remapped {
    /// The folders of the libraries, below the project's.
    libs: Vec<String>,
    /// In solc's words, a line each: what the project says, then what a library is found by.
    lines: Vec<String>,
    /// Whether what the libraries say of themselves is among them.
    learned: bool,
}

/// A project with the text of all that its contracts import.
pub(crate) struct Project {
    /// Its folder in the repository; empty or with a slash behind it.
    pub(crate) folder: String,
    /// Its own contracts, tests aside, by their paths below the folder.
    pub(crate) own: BTreeSet<String>,
    /// Those and all that they import, by the paths that they are imported by.
    pub(crate) texts: Texts,
    /// The contracts that are left out, and what they import that is not there.
    pub(crate) lacking: Option<Lacking>,
    pub(crate) evm_version: Option<String>,
    remapped: Remapped,
    /// The version of the compiler that the settings name.
    solc: Option<String>,
}

/// Contracts that import, themselves or through others, what is not there.
#[derive(Debug)]
pub(crate) struct Lacking {
    /// How many of the project's own files.
    pub(crate) files: usize,
    /// The first import, as it is written, and the file that writes it.
    pub(crate) import: String,
    pub(crate) by: String,
    /// The text of each of them.
    pub(crate) texts: Vec<String>,
}

/// `path` without its `.`; none where it leads out of the folder that it is below.
fn within(path: &str) -> Option<String> {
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
    within.to_str().map(str::to_owned)
}

impl Remapped {
    /// Whether a line says what `prefix` stands for.
    fn knows(&self, prefix: &str) -> bool {
        let mut said = self.lines.iter().filter_map(|line| line.split_once('='));
        said.any(|(said, _)| said == prefix)
    }

    /// Takes in `line` unless one says something of the same prefix.
    fn learn(&mut self, line: String) {
        if self.lines.len() < MOST_REMAPPINGS
            && line
                .split_once('=')
                .is_some_and(|(prefix, _)| !self.knows(prefix))
        {
            self.lines.push(cleaned(line));
        }
    }

    /// What `path` stands for where the file `from` imports it; none where no line is about it.
    fn target(&self, from: &str, path: &str) -> Option<String> {
        let lines = self.lines.iter().filter_map(|line| {
            let (prefix, target) = line.split_once('=')?;
            let (context, prefix) = prefix.split_once(':').unwrap_or(("", prefix));
            let rest = path.strip_prefix(prefix)?;
            let size = (context.len(), prefix.len());
            from.starts_with(context)
                .then(|| (size, format!("{target}{rest}")))
        });
        // The last of the longest counts, as solc has it.
        lines.max_by_key(|(size, _)| *size).map(|(_, path)| path)
    }

    /// Learns what forge takes for the library `name` in the folder `lib` of the project in `folder`.
    fn learn_library(
        &mut self,
        (folder, lib, name): (&str, &str, &str),
        whole: &mut Whole<'_>,
    ) -> Result<(), NoPart> {
        let names = whole.names(&format!("{folder}{lib}/{name}/"))?;
        let inner = ["src", "contracts"]
            .into_iter()
            .find(|inner| names.contains(*inner))
            .map_or(String::new(), |inner| format!("{inner}/"));
        if !names.is_empty() {
            self.learn(format!("{name}/={lib}/{name}/{inner}"));
        }
        Ok(())
    }

    /// Learns what `path`, which no line is about, may stand for: the library of its first folder's name, else what each
    /// library says of itself and what stands in it.
    fn learn_of(
        &mut self,
        path: &str,
        folder: &str,
        whole: &mut Whole<'_>,
    ) -> Result<(), NoPart> {
        let name = path.split('/').next().unwrap_or(path);
        let libs = self.libs.clone();
        for lib in &libs {
            if whole.names(&format!("{folder}{lib}/"))?.contains(name) {
                return self.learn_library((folder, lib, name), whole);
            }
        }
        if self.learned {
            return Ok(());
        }
        self.learned = true;
        for lib in &libs {
            for name in whole.names(&format!("{folder}{lib}/"))? {
                let at = format!("{lib}/{name}/");
                let listed = format!("{folder}{at}{REMAPPINGS}");
                let listed = whole.texts([listed.as_str()])?.into_values();
                for line in listed.flat_map(|text| listed_in(&text)) {
                    if let Some((prefix, target)) = line.split_once('=') {
                        self.learn(format!("{prefix}={at}{target}"));
                    }
                }
                let inner = format!("{lib}/{name}/lib");
                for name in whole.names(&format!("{folder}{inner}/"))? {
                    self.learn_library((folder, &inner, &name), whole)?;
                }
            }
        }
        Ok(())
    }
}

/// A line of remappings whose target is written as the paths of the commit are: solc puts what is imported right behind it,
/// and finds no `./lib/kit/Kit.sol`. One that leads out of the project stays, since no file is found by it.
fn cleaned(line: String) -> String {
    let Some((prefix, target)) = line.split_once('=') else {
        return line;
    };
    let Some(clean) = within(target) else {
        return line;
    };
    let ends = match target.ends_with('/') && !clean.is_empty() {
        true => "/",
        false => "",
    };
    format!("{prefix}={clean}{ends}")
}

/// The lines of a `remappings.txt`.
fn listed_in(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim);
    lines
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

impl Project {
    /// The folder of each project among `paths`, those of a commit: one among libraries or tests is none.
    pub(crate) fn folders<'p>(
        paths: impl IntoIterator<Item = &'p String>,
    ) -> Vec<&'p str> {
        let folders = paths.into_iter();
        let folders = folders.filter_map(|path| path.strip_suffix(SETTINGS));
        let folders = folders.filter(|folder| folder.is_empty() || folder.ends_with('/'));
        folders
            .filter(|folder| !folder.split('/').any(|part| BESIDE.contains(&part)))
            .collect()
    }

    /// The project in `folder` of `whole`, whose commit holds `paths`.
    pub(crate) fn read(
        folder: &str,
        paths: &[String],
        whole: &mut Whole<'_>,
    ) -> Result<Project, NoContracts> {
        let held = || paths.iter().filter_map(|path| path.strip_prefix(folder));
        let settings = [SETTINGS, REMAPPINGS].map(|file| format!("{folder}{file}"));
        let texts = whole.texts(settings.iter().map(String::as_str))?;
        let [settings, listed] =
            settings.map(|file| texts.get(&file).cloned().unwrap_or_default());
        let mut foundry: Foundry =
            toml::from_str(&settings).map_err(|_| NoContracts::Settings)?;
        let profile = foundry.profile.remove("default").unwrap_or_default();
        let src = profile.src.unwrap_or_else(|| {
            let has = held().any(|path| path.starts_with("src/"));
            if has { "src" } else { "contracts" }.to_owned()
        });
        let src = within(&src).ok_or(NoContracts::Outside)?;
        let libs = profile.libs.unwrap_or_else(|| vec!["lib".to_owned()]);
        // One out of the project holds nothing that is read.
        let libs: Vec<String> = libs.iter().filter_map(|lib| within(lib)).collect();
        let in_libs =
            |path: &str| libs.iter().any(|lib| Path::new(path).starts_with(lib));
        let own: BTreeSet<String> = held()
            .filter(|path| path.ends_with(".sol") && Path::new(path).starts_with(&src))
            .filter(|path| !path.is_beside_deployed() && !in_libs(path))
            .map(str::to_owned)
            .collect();
        let mut lines = profile.remappings.unwrap_or_default();
        lines.extend(listed_in(&listed));
        if lines.len() > MOST_REMAPPINGS {
            return Err(NoContracts::Remappings);
        }
        let mut project = Project {
            folder: folder.to_owned(),
            own,
            texts: Texts::new(),
            lacking: None,
            evm_version: profile.evm_version,
            remapped: Remapped {
                libs,
                lines: lines.into_iter().map(cleaned).collect(),
                learned: false,
            },
            solc: profile.solc,
        };
        project.gather(whole)?;
        Ok(project)
    }

    /// Which paths stand for which others, in solc's words.
    pub(crate) fn remappings(&self) -> &[String] {
        &self.remapped.lines
    }

    /// Reads its contracts and, round by round, what those import that were read. A contract that needs what is not there is
    /// left out with all that import it.
    fn gather(&mut self, whole: &mut Whole<'_>) -> Result<(), NoPart> {
        let mut open: BTreeSet<String> = self.own.clone();
        let mut importers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut absent: Vec<(String, String)> = Vec::new();
        for deep in 0.. {
            if open.is_empty() {
                break;
            }
            if deep > DEEPEST {
                return Err(NoPart::InCommit(format!(
                    "the contracts import one another more than {DEEPEST} files deep"
                )));
            }
            let named: Vec<String> = open
                .iter()
                .map(|path| format!("{}{path}", self.folder))
                .collect();
            let read = whole.texts(named.iter().map(String::as_str))?;
            open = BTreeSet::new();
            for (path, text) in read {
                let Some(from) = path.strip_prefix(&self.folder) else {
                    continue;
                };
                let imports = IMPORT.captures_iter(&text);
                for import in imports.filter_map(|found| Some(found.get(1)?.as_str())) {
                    match self.resolved(from, import, whole)? {
                        Some(name) => {
                            open.insert(name.clone());
                            importers.entry(name).or_default().insert(from.to_owned());
                        }
                        None => absent.push((import.to_owned(), from.to_owned())),
                    }
                }
                self.texts.insert(from.to_owned(), text);
            }
            open.retain(|path| !self.texts.contains_key(path));
        }
        let Some((import, by)) = absent.first().cloned() else {
            return Ok(());
        };
        let mut without: Vec<String> = absent.into_iter().map(|(_, by)| by).collect();
        let mut texts = Vec::new();
        while let Some(path) = without.pop() {
            if let Some(text) = self.texts.remove(&path) {
                if self.own.contains(&path) {
                    texts.push(text);
                }
                without.extend(importers.remove(&path).into_iter().flatten());
            }
        }
        let all = self.own.len();
        self.own.retain(|path| self.texts.contains_key(path));
        self.lacking = Some(Lacking {
            files: all - self.own.len(),
            import,
            by: format!("{}{by}", self.folder),
            texts,
        });
        Ok(())
    }

    /// The path of the file that `from` imports by `import`; none where it is not there.
    fn resolved(
        &mut self,
        from: &str,
        import: &str,
        whole: &mut Whole<'_>,
    ) -> Result<Option<String>, NoPart> {
        let path = match import.starts_with("./") || import.starts_with("../") {
            true => {
                let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
                match within(format!("{folder}/{import}").trim_start_matches('/')) {
                    Some(path) => path,
                    None => return Ok(None),
                }
            }
            false => import.to_owned(),
        };
        let mut target = self.remapped.target(from, &path);
        if target.is_none() && !whole.has(&format!("{}{path}", self.folder))? {
            self.remapped.learn_of(&path, &self.folder, whole)?;
            target = self.remapped.target(from, &path);
        }
        let Some(path) = within(&target.unwrap_or(path)) else {
            return Ok(None);
        };
        let there = whole.has(&format!("{}{path}", self.folder))?;
        Ok(there.then_some(path))
    }

    /// The compiler that its settings name, else the newest one of `installed` that all its files allow.
    pub(crate) fn compiler<'i>(
        &self,
        installed: &'i Installed,
    ) -> Result<&'i Solc, NoContracts> {
        let Installed(installed) = installed;
        if let Some(version) = &self.solc {
            let version: Version = version.parse().map_err(|_| NoContracts::NoVersion)?;
            return installed
                .get(&version)
                .ok_or_else(|| NoContracts::NotInstalled(version.to_string()));
        }
        let texts = self.texts.values();
        let bounds: BTreeSet<&str> = texts
            .flat_map(|text| PRAGMA.captures_iter(text))
            .filter_map(|found| Some(found.get(1)?.as_str()))
            .collect();
        let mut newest = installed.iter().rev();
        let fits = newest
            .find(|(version, _)| bounds.iter().all(|bounds| version.is_within(bounds)));
        if let Some((_, solc)) = fits {
            return Ok(solc);
        }
        let is_met = |bounds: &&str| installed.keys().any(|one| one.is_within(bounds));
        let (met, unmet): (Vec<&str>, Vec<&str>) = bounds.into_iter().partition(is_met);
        Err(match (unmet.is_empty(), met.is_empty()) {
            (true, true) => NoContracts::NotInstalled("of any version".to_owned()),
            (true, false) => NoContracts::Versions(met.join(" and ")),
            (false, _) => NoContracts::NotInstalled(unmet.join(" and ")),
        })
    }
}

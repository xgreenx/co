//! A project of contracts in a commit: which contracts it has, what they import, and which compiler they ask for. Nothing of it
//! is started.

use crate::{
    NoPart,
    contracts::{
        NoContracts,
        code::Limits,
        solc::{
            Installed,
            Solc,
            Version,
        },
    },
    libraries::Whole,
    missing::Missing,
    testcode::TestFiles,
    texts::{
        Files,
        Texts,
    },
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
    mem,
    path::{
        Component,
        Path,
        PathBuf,
    },
    sync::LazyLock,
};
use toml::de;

/// The settings of a project.
pub(crate) const SETTINGS: &str = "foundry.toml";
/// The folders of what is no project of the repository's own.
const BESIDE: [&str; 4] = [LIBRARIES, PACKAGES, "test", "tests"];
/// The folder of a project's libraries where its settings name none.
const LIBRARIES: &str = "lib";
/// The folder of the packages that npm lays.
const PACKAGES: &str = "node_modules";
/// Which paths stand for which others, a line each.
const REMAPPINGS: &str = "remappings.txt";
/// What stands in the folder of a project without settings of Foundry: its imports begin there.
pub(crate) const MARKS: [&str; 5] = [
    REMAPPINGS,
    "hardhat.config.cjs",
    "hardhat.config.js",
    "hardhat.config.mjs",
    "hardhat.config.ts",
];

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

impl Profile {
    /// The one that forge goes by, out of the text of `foundry.toml`.
    fn read(settings: &str) -> Result<Profile, de::Error> {
        let mut foundry: Foundry = toml::from_str(settings)?;
        Ok(foundry.profile.remove("default").unwrap_or_default())
    }

    /// The folder of the contracts in a project with the files `held`, as it is written.
    fn source<'h>(&self, mut held: impl Iterator<Item = &'h str>) -> String {
        self.src.clone().unwrap_or_else(|| {
            let has = held.any(|path| path.starts_with("src/"));
            if has { "src" } else { "contracts" }.to_owned()
        })
    }
}

/// Which paths stand for which others, as forge has it.
#[derive(Clone, Debug)]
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
    /// The contracts that its settings leave out though they are neither tests nor libraries.
    outside: Vec<String>,
    /// The folder that its settings name for the contracts.
    src: String,
    /// Whether it has settings of Foundry, so that forge runs its tests.
    pub(crate) has_settings: bool,
    /// Those and all that they import, by the paths that they are imported by.
    pub(crate) texts: Texts,
    /// The contracts that are left out, and what they import that is not there.
    pub(crate) lacking: Option<Lacking>,
    /// Each of its own contracts that is not among those: another compiler reads it, or none.
    pub(crate) beside: Texts,
    pub(crate) evm_version: Option<String>,
    /// Whether its contracts are only parsed.
    pub(crate) is_parsed: bool,
    remapped: Remapped,
    /// The version of the compiler that the settings name.
    solc: Option<String>,
    /// The files that import each of the texts.
    importers: BTreeMap<String, BTreeSet<String>>,
}

/// Contracts that import, themselves or through others, what is not there.
#[derive(Debug)]
pub(crate) struct Lacking {
    /// How many of the project's own files.
    pub(crate) files: usize,
    /// The first import, as it is written, and the file that writes it.
    pub(crate) import: String,
    pub(crate) by: String,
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
        let mut stand = Vec::new();
        for lib in &libs {
            let names = whole.names(&format!("{folder}{lib}/"))?;
            stand.extend(names.iter().map(|name| format!("{lib}/{name}/")));
        }
        let listed = stand.iter().map(|at| format!("{folder}{at}{REMAPPINGS}"));
        let listed: Vec<String> = listed.collect();
        let texts = whole.texts(listed.iter().map(String::as_str))?;
        for (at, listed) in stand.iter().zip(&listed) {
            let lines = texts.get(listed).map(|text| listed_in(text));
            for line in lines.unwrap_or_default() {
                if let Some((prefix, target)) = line.split_once('=') {
                    self.learn(format!("{prefix}={at}{target}"));
                }
            }
            let inner = format!("{at}lib");
            for name in whole.names(&format!("{folder}{inner}/"))? {
                self.learn_library((folder, &inner, &name), whole)?;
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

/// The folders of a repository in which the imports of contracts begin; one among libraries or tests is none.
pub(crate) struct Folders<'p> {
    /// Those with settings of Foundry, each with the folder below it that these name for the contracts; none where that is not
    /// known.
    settled: BTreeMap<&'p str, Option<String>>,
    /// Those with one of [`MARKS`].
    marked: BTreeSet<&'p str>,
    /// Which files are tests.
    tests: TestFiles,
}

impl<'p> Folders<'p> {
    pub(crate) fn of(paths: &'p [String]) -> Folders<'p> {
        let with = |files: &[&str]| -> BTreeSet<&'p str> {
            let folders = paths.iter().filter_map(|path| {
                let (folder, name) =
                    path.split_at(path.rfind('/').map_or(0, |at| at + 1));
                files.contains(&name).then_some(folder)
            });
            folders
                .filter(|folder| !folder.split('/').any(|part| BESIDE.contains(&part)))
                .collect()
        };
        Folders {
            settled: with(&[SETTINGS])
                .into_iter()
                .map(|folder| (folder, None))
                .collect(),
            marked: with(&MARKS),
            tests: TestFiles::default(),
        }
    }

    /// The same where `tests` are the project's.
    pub(crate) fn with_tests(self, tests: &TestFiles) -> Folders<'p> {
        Folders {
            tests: tests.clone(),
            ..self
        }
    }

    /// The settings of Foundry in them, for [`Folders::with_sources`].
    pub(crate) fn sources(&self) -> Vec<String> {
        let files = self.settled.keys();
        files.map(|folder| format!("{folder}{SETTINGS}")).collect()
    }

    /// The same with what the settings in `texts`, those of [`Folders::sources`] in a commit that holds `paths`, say of
    /// where the contracts lie.
    pub(crate) fn with_sources(mut self, paths: &[String], texts: &Texts) -> Folders<'p> {
        for (folder, source) in &mut self.settled {
            // Settings that do not read are told where the project is read.
            let settings = texts.get(&format!("{folder}{SETTINGS}"));
            let profile = settings.and_then(|text| Profile::read(text).ok());
            *source = profile.and_then(|profile| {
                within(&profile.source(Folders::below(paths, folder)))
            });
        }
        self
    }

    /// The folder of the project that holds `path`: the nearest with settings where these name a folder around it, else the
    /// nearest of all, else that of the repository.
    fn around(&self, path: &str) -> &'p str {
        // The nearest first. Each is looked up, since a commit may hold as many projects as contracts.
        let mut above = path
            .rmatch_indices('/')
            .filter_map(|(at, _)| path.get(..=at))
            .chain([""]);
        let settled = above
            .clone()
            .find_map(|folder| self.settled.get_key_value(folder));
        let is_named = settled.is_some_and(|(folder, source)| {
            let below = path.strip_prefix(folder).unwrap_or(path);
            source
                .as_ref()
                .is_some_and(|source| Path::new(below).starts_with(source))
        });
        let settled = settled.map(|(folder, _)| *folder);
        let marked = match is_named {
            true => None,
            false => above.find_map(|folder| self.marked.get(folder).copied()),
        };
        let around = settled.into_iter().chain(marked);
        around.max_by_key(|folder| folder.len()).unwrap_or_default()
    }

    /// What lies in `folder` of `paths`, those of a commit in their order, each as it is written from there.
    fn below<'a>(paths: &'a [String], folder: &str) -> impl Iterator<Item = &'a str> {
        let begins = paths.partition_point(|path| path.as_str() < folder);
        let paths = paths.iter().skip(begins);
        paths.map_while(move |path| path.strip_prefix(folder))
    }

    /// Whether `path` is that of contracts which are deployed, and no package of others.
    fn may_own(&self, path: &str) -> bool {
        path.is_solidity()
            && !self.tests.hold(path)
            && !path.split('/').any(|part| part == PACKAGES)
    }

    /// The folder of the project of each of `paths` that such a project may deploy.
    fn of_own(&self, paths: &[String]) -> impl Iterator<Item = &'p str> {
        let own = paths.iter().filter(|path| self.may_own(path));
        own.filter_map(|path| {
            let folder = self.around(path);
            let below = Path::new(path.strip_prefix(folder)?);
            (!below.starts_with(LIBRARIES)).then_some(folder)
        })
    }

    /// Whether [`Folders::projects`] finds one among `paths`.
    pub(crate) fn hold_projects(&self, paths: &[String]) -> bool {
        !self.settled.is_empty() || self.of_own(paths).next().is_some()
    }

    /// The folder of each project among `paths`, those of a commit. Contracts without settings of Foundry around them are one
    /// too.
    pub(crate) fn projects(&self, paths: &[String]) -> Vec<&'p str> {
        let mut found: BTreeSet<&str> = self.of_own(paths).collect();
        found.extend(self.settled.keys());
        found.into_iter().collect()
    }

    /// The files with the settings of each of `projects`.
    pub(crate) fn settings(projects: &[&str]) -> Vec<String> {
        let files = projects.iter().flat_map(|folder| Project::settings(folder));
        files.collect()
    }
}

impl Project {
    /// The folder of each project with settings of Foundry among `paths`, those of a commit: forge runs its tests.
    pub(crate) fn of_foundry(paths: &[String]) -> Vec<&str> {
        Folders::of(paths).settled.into_keys().collect()
    }

    /// The files that say how the project in `folder` is built.
    fn settings(folder: &str) -> [String; 2] {
        [SETTINGS, REMAPPINGS].map(|file| format!("{folder}{file}"))
    }

    /// The project in `folder`, one of `folders`, of `whole`, whose commit holds `paths` and `settings`, those of all its
    /// projects.
    pub(crate) fn read(
        folder: &str,
        (paths, folders, settings): (&[String], &Folders<'_>, &Texts),
        whole: &mut Whole<'_>,
    ) -> Result<Project, NoContracts> {
        let mut project = Project::laid(folder, (paths, folders, settings))?;
        project.gather(whole)?;
        Ok(project)
    }

    /// The same without the text of any contract.
    fn laid(
        folder: &str,
        (paths, folders, settings): (&[String], &Folders<'_>, &Texts),
    ) -> Result<Project, NoContracts> {
        let files = Project::settings(folder);
        let has_settings = settings.contains_key(&files[0]);
        let [settings, listed] =
            files.map(|file| settings.get(&file).cloned().unwrap_or_default());
        let profile = Profile::read(&settings).map_err(|_| NoContracts::Settings)?;
        // Without settings any folder may hold them.
        let src = match has_settings {
            true => profile.source(Folders::below(paths, folder)),
            false => String::new(),
        };
        let src = within(&src).ok_or(NoContracts::Outside)?;
        let libs = profile.libs.unwrap_or_else(|| vec![LIBRARIES.to_owned()]);
        // One out of the project holds nothing that is read.
        let libs: Vec<String> = libs.iter().filter_map(|lib| within(lib)).collect();
        let own = Folders::below(paths, folder).filter(|below| {
            let path = format!("{folder}{below}");
            folders.may_own(&path) && folders.around(&path) == folder
        });
        let own = own.filter(|path| {
            let path = Path::new(path);
            !libs.iter().any(|lib| path.starts_with(lib))
        });
        let (own, outside): (Vec<&str>, Vec<&str>) =
            own.partition(|path| Path::new(path).starts_with(&src));
        let mut lines = profile.remappings.unwrap_or_default();
        lines.extend(listed_in(&listed));
        if lines.len() > MOST_REMAPPINGS {
            return Err(NoContracts::Remappings);
        }
        Ok(Project {
            folder: folder.to_owned(),
            own: own.into_iter().map(str::to_owned).collect(),
            texts: Texts::new(),
            outside: outside.into_iter().map(str::to_owned).collect(),
            src,
            has_settings,
            lacking: None,
            beside: Texts::new(),
            evm_version: profile.evm_version,
            is_parsed: false,
            remapped: Remapped {
                libs,
                lines: lines.into_iter().map(cleaned).collect(),
                learned: false,
            },
            solc: profile.solc,
            importers: BTreeMap::new(),
        })
    }

    /// The same with the text of its own contracts in `files`, without what they import.
    pub(crate) fn own_alone(
        folder: &str,
        read: (&[String], &Folders<'_>, &Texts),
        files: &Files<'_>,
    ) -> Result<Project, NoContracts> {
        let mut project = Project::laid(folder, read)?;
        let own = project.own.iter().map(|file| format!("{folder}{file}"));
        let own: Vec<String> = own.collect();
        let texts = files
            .texts(own.iter().map(String::as_str))
            .map_err(NoPart::from)?;
        let below = texts.into_iter().filter_map(|(path, text)| {
            Some((path.strip_prefix(folder)?.to_owned(), text))
        });
        project.texts = below.collect();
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
                    let Some(name) = self.resolved(from, import, whole)? else {
                        absent.push((import.to_owned(), from.to_owned()));
                        continue;
                    };
                    open.insert(name.clone());
                    let importers = self.importers.entry(name).or_default();
                    importers.insert(from.to_owned());
                }
                self.texts.insert(from.to_owned(), text);
            }
            open.retain(|path| !self.texts.contains_key(path));
        }
        let Some((import, by)) = absent.first().cloned() else {
            return Ok(());
        };
        let left = self.leave(absent.into_iter().map(|(_, by)| by).collect());
        self.lacking = Some(Lacking {
            files: left.len(),
            import,
            by: format!("{}{by}", self.folder),
        });
        Ok(())
    }

    /// Whether what each of `files` asks for allows a compiler of an older line than `version`, where the settings name none.
    pub(crate) fn may_be_older(&self, files: &[String], version: Version) -> bool {
        let is_open = |file: &String| {
            let text = self.texts.get(file).map_or("", String::as_str);
            let bounds = PRAGMA.captures_iter(text);
            let mut bounds = bounds.filter_map(|found| Some(found.get(1)?.as_str()));
            bounds.any(|bounds| {
                Version::named(bounds).any(|named| named.is_older_line(version))
            })
        };
        self.solc.is_none() && !files.is_empty() && files.iter().all(is_open)
    }

    /// Takes out `files` and all that import them. Gives the project's own among those.
    pub(crate) fn leave(&mut self, mut files: Vec<String>) -> Vec<String> {
        let mut own = Vec::new();
        while let Some(path) = files.pop() {
            if let Some(text) = self.texts.remove(&path) {
                files.extend(self.importers.remove(&path).into_iter().flatten());
                if self.own.remove(&path) {
                    self.beside.insert(path.clone(), text);
                    own.push(path);
                }
            }
        }
        own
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

    /// Whether its settings name the one compiler for all of it.
    pub(crate) fn names_its_compiler(&self) -> bool {
        self.solc.is_some()
    }

    /// The project by what reads it: whole by the compiler that its settings name; else each of its own files, with all that it
    /// imports, by one of `installed` that these allow. The compiler that most files allow comes first, of several the newest,
    /// so one that all allow reads the whole. Then come those that none reads.
    ///
    /// What the files import, and how many versions they name, is held to the `limits`.
    pub(crate) fn passes<'p>(
        &'p self,
        installed: &'p Installed,
        limits: &Limits<'_>,
    ) -> Result<Vec<Pass<'p>>, NoContracts> {
        if let Some(version) = &self.solc {
            let version: Version = version.parse().map_err(|_| NoContracts::NoVersion)?;
            let solc = installed.0.get(&version);
            return Ok(vec![Pass {
                files: self.texts.keys().map(String::as_str).collect(),
                solc: solc.ok_or(NoContracts::NotInstalled(version)),
            }]);
        }
        let mut imports: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        // One that was left out is in no text.
        for (file, by) in &self.importers {
            for by in by.iter().filter(|_| self.texts.contains_key(file)) {
                imports.entry(by).or_default().push(file);
            }
        }
        let mut open: Vec<Asks<'_>> = Vec::new();
        for file in &self.own {
            let asks = Asks::of(file, &imports, &self.texts);
            limits.hold(asks.files.len())?;
            open.push(asks);
        }
        let mut passes = Vec::new();
        while let Some((version, read)) =
            Asks::most(&mut open, installed.0.keys(), limits)?
        {
            let solc = installed.0.get(&version);
            passes.push(Pass {
                files: Asks::files(&read),
                solc: solc.ok_or(NoContracts::NotInstalled(version)),
            });
        }
        let bounds = open.iter().flat_map(|one| &one.bounds);
        let named: BTreeSet<Version> =
            bounds.flat_map(|bounds| Version::named(bounds)).collect();
        while let Some((version, read)) = Asks::most(&mut open, &named, limits)? {
            passes.push(Pass {
                files: Asks::files(&read),
                solc: Err(NoContracts::NotInstalled(version)),
            });
        }
        // Those that ask for the same are told together.
        let mut unread: BTreeMap<BTreeSet<&str>, Vec<Asks<'_>>> = BTreeMap::new();
        for one in open {
            unread.entry(one.bounds.clone()).or_default().push(one);
        }
        passes.extend(unread.into_iter().map(|(bounds, files)| {
            let bounds: Vec<&str> = bounds.into_iter().collect();
            Pass {
                files: Asks::files(&files),
                solc: Err(match bounds.is_empty() {
                    true => NoContracts::NoSolc,
                    false => NoContracts::NoneFits(bounds.join(" and ")),
                }),
            }
        }));
        Ok(passes)
    }

    /// The project with `files` alone, those of one of its passes.
    pub(crate) fn part(&self, files: &BTreeSet<&str>) -> Project {
        let texts = files
            .iter()
            .filter_map(|file| self.texts.get_key_value(*file));
        let is_read = |file: &&String| files.contains(file.as_str());
        let own = self.own.iter().filter(is_read);
        let beside = self.own.iter().filter(|file| !is_read(file));
        let beside = beside.filter_map(|file| self.texts.get_key_value(file));
        Project {
            folder: self.folder.clone(),
            own: own.cloned().collect(),
            outside: Vec::new(),
            src: self.src.clone(),
            has_settings: self.has_settings,
            texts: texts
                .map(|(path, text)| (path.clone(), text.clone()))
                .collect(),
            lacking: None,
            beside: self
                .beside
                .iter()
                .chain(beside)
                .map(|(path, text)| (path.clone(), text.clone()))
                .collect(),
            evm_version: self.evm_version.clone(),
            is_parsed: self.is_parsed,
            remapped: self.remapped.clone(),
            solc: self.solc.clone(),
            importers: self.importers.clone(),
        }
    }

    /// All its own contracts, to be parsed alone: each stands for itself, without what it imports.
    pub(crate) fn parsed(&self) -> Project {
        let own = self.own.iter();
        let own = own.filter_map(|file| self.texts.get_key_value(file));
        let texts: Texts = own
            .chain(&self.beside)
            .map(|(path, text)| (path.clone(), text.clone()))
            .collect();
        Project {
            folder: self.folder.clone(),
            own: texts.keys().cloned().collect(),
            outside: Vec::new(),
            src: self.src.clone(),
            has_settings: self.has_settings,
            texts,
            lacking: None,
            beside: Texts::new(),
            evm_version: None,
            is_parsed: true,
            remapped: Remapped {
                libs: Vec::new(),
                lines: Vec::new(),
                learned: false,
            },
            solc: self.solc.clone(),
            importers: BTreeMap::new(),
        }
    }

    /// What is said of the contracts that its settings leave out, or of a project without any; none where neither is so.
    pub(crate) fn left_out(&self) -> Option<String> {
        if self.own.is_empty() && self.outside.is_empty() && self.lacking.is_none() {
            return Some(format!(
                "The project in `./{}` holds no contracts but tests, scripts and libraries.",
                self.folder
            ));
        }
        let unread = unread(&self.folder, &self.outside);
        let why = format!("they lie outside of `{}{}`", self.folder, self.src);
        (!self.outside.is_empty()).then(|| format!("{unread}: {why}."))
    }
}

/// What is said of `files`, those of the project in `folder` that were not read.
pub(crate) fn unread(folder: &str, files: &[String]) -> String {
    let first = files.first().map_or("", String::as_str);
    match files.len() {
        1 => Missing::Contracts(&format!("{folder}{first}")).to_string(),
        all => {
            format!("{all} files of contracts were not read, such as `{folder}{first}`")
        }
    }
}

/// One of a project's own files with all that it imports, itself or through others.
struct Asks<'p> {
    files: BTreeSet<&'p str>,
    /// What each `pragma solidity` of them says.
    bounds: BTreeSet<&'p str>,
}

impl<'p> Asks<'p> {
    /// That of `file`, where each file imports those that `imports` names.
    fn of(
        file: &'p str,
        imports: &BTreeMap<&'p str, Vec<&'p str>>,
        texts: &'p Texts,
    ) -> Asks<'p> {
        let mut files = BTreeSet::from([file]);
        let mut open = vec![file];
        while let Some(file) = open.pop() {
            let next = imports.get(file).into_iter().flatten().copied();
            open.extend(next.filter(|file| files.insert(file)));
        }
        let texts = files.iter().filter_map(|file| texts.get(*file));
        let found = texts.flat_map(|text| PRAGMA.captures_iter(text));
        let bounds = found.filter_map(|found| Some(found.get(1)?.as_str().trim()));
        Asks {
            bounds: bounds.collect(),
            files,
        }
    }

    fn allows(&self, version: Version) -> bool {
        self.bounds.iter().all(|bounds| version.is_within(bounds))
    }

    /// Takes those out of `open` that the one of `versions` reads which most of them allow, the newest of several; none
    /// where they allow none.
    fn most<'v>(
        open: &mut Vec<Asks<'p>>,
        versions: impl IntoIterator<Item = &'v Version>,
        limits: &Limits<'_>,
    ) -> Result<Option<(Version, Vec<Asks<'p>>)>, NoPart> {
        let mut most = None;
        for version in versions {
            limits.hold(0)?;
            let fitting = open.iter().filter(|one| one.allows(*version));
            most = most.max(Some((fitting.count(), *version)));
        }
        let Some((_, version)) = most.filter(|(count, _)| *count > 0) else {
            return Ok(None);
        };
        let (read, rest) = mem::take(open)
            .into_iter()
            .partition(|one| one.allows(version));
        *open = rest;
        Ok(Some((version, read)))
    }

    /// All files of `each`.
    fn files(each: &[Asks<'p>]) -> BTreeSet<&'p str> {
        each.iter().flat_map(|one| &one.files).copied().collect()
    }
}

/// Files of a project that one compiler reads. A file that several of them import is among those of each.
pub(crate) struct Pass<'p> {
    /// Their paths, and those of all that they import. Their texts are copied when their turn comes: together the passes may
    /// name each text many times.
    pub(crate) files: BTreeSet<&'p str>,
    /// The compiler; or why there is none.
    pub(crate) solc: Result<&'p Solc, NoContracts>,
}

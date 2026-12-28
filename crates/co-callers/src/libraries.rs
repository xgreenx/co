//! The files of a commit together with those of its libraries, the repositories that its submodules name. A library is
//! fetched by its commit into a store that has no working copy. Contracts are read there as the commit itself is: by git,
//! as text. For a build that compiles they are laid among the files.

use crate::{
    Files,
    NoPart,
    fence::{
        Fence,
        May,
    },
    submodules::Submodule,
    texts::{
        MOST_PATHS,
        MOST_TEXT,
        Texts,
    },
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    IfThere as _,
    RunError,
    Sha,
    pattern,
    regex::Regex,
};
use std::{
    cell::OnceCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    fs,
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    sync::LazyLock,
    time::Duration,
};

/// How long git may take for a step on this machine.
const GIT: Duration = Duration::from_secs(60);
/// How long it may take to fetch one library.
const FETCH: Duration = Duration::from_secs(5 * 60);
/// How many libraries deep one may stand in others.
const DEEPEST: usize = 4;
/// How many are fetched for one commit.
const MOST: usize = 48;
/// The file that names a repository's submodules.
pub(crate) const MODULES: &str = ".gitmodules";
/// What git says where another try gets no other answer: the repository is not there or asks for a sign-in, it lacks the
/// commit, or it leads elsewhere.
const FOR_GOOD: [&str; 4] = [
    "could not read Username",
    "not our ref",
    "not found",
    "returned error: 301",
];
/// How git lists a submodule: by its commit.
const LINK: &str = "160000 commit ";
/// Git's own form, which has the commit of each.
const LISTED: &str = "--full-tree";

/// A public repository on GitHub, in each form that git takes. No other machine is asked: the address is written by whoever
/// wrote the commit.
static ADDRESS: LazyLock<Regex> = pattern!(
    r"^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)([A-Za-z0-9][A-Za-z0-9-]*)/([A-Za-z0-9_][A-Za-z0-9_.-]*?)(?:\.git)?/?$"
);

/// Where a library is fetched from.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Address {
    owner: String,
    name: String,
}

/// An address that nothing is fetched from.
#[derive(Debug, thiserror::Error)]
#[error("its address is none of a public repository on GitHub")]
struct NoAddress;

impl FromStr for Address {
    type Err = NoAddress;

    fn from_str(address: &str) -> Result<Address, NoAddress> {
        let found = ADDRESS.captures(address).ok_or(NoAddress)?;
        let part = |group: usize| found.get(group).map(|part| part.as_str().to_owned());
        Ok(Address {
            owner: part(1).ok_or(NoAddress)?,
            name: part(2).ok_or(NoAddress)?,
        })
    }
}

/// As git is given it: by https, whatever the commit says.
impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "https://github.com/{}/{}", self.owner, self.name)
    }
}

/// A submodule.
#[derive(Clone, Debug)]
struct Module {
    commit: Sha,
    /// None where the commit names no address for it.
    address: Option<String>,
}

/// A repository, by the folder that it stands in.
struct Mount {
    commit: Sha,
    paths: BTreeSet<String>,
    modules: BTreeMap<String, Module>,
    /// How many libraries it stands in.
    deep: usize,
}

impl Mount {
    /// That of `files`, which stands in `deep` libraries.
    fn of(files: &Files<'_>, deep: usize) -> Result<Mount, RunError> {
        let paths: BTreeSet<String> = files.paths()?.into_iter().collect();
        let modules = match paths.contains(MODULES) {
            true => Module::all(files)?,
            false => BTreeMap::new(),
        };
        Ok(Mount {
            commit: files.commit.clone(),
            paths,
            modules,
            deep,
        })
    }
}

impl Module {
    /// Those of `files`, by their folders.
    fn all(files: &Files<'_>) -> Result<BTreeMap<String, Module>, RunError> {
        let commit = files.commit.to_string();
        let git = |words: &[&str]| {
            let command = Command::git(words, GIT)
                .cwd(files.clone)
                .env(Env::current().real().for_repo().own_git())
                .at_most("the names of its libraries", MOST_PATHS);
            files.runner.run(&command)
        };
        let blob = format!("{commit}:{MODULES}");
        // It ends with 1 where the file names nothing.
        let named = git(&[
            "config",
            "--no-includes",
            "--blob",
            &blob,
            "--null",
            "--get-regexp",
            r"^submodule\..*\.(path|url)$",
        ])?;
        let named = String::from_utf8_lossy(&named.stdout);
        let mut each: BTreeMap<&str, (Option<&str>, Option<&str>)> = BTreeMap::new();
        for entry in named.split('\0') {
            let Some((key, value)) = entry.split_once('\n') else {
                continue;
            };
            let Some((module, field)) = key.rsplit_once('.') else {
                continue;
            };
            let (path, url) = each.entry(module).or_default();
            match field {
                "path" => *path = Some(value),
                _ => *url = Some(value),
            }
        }
        let addresses: BTreeMap<&str, &str> = each
            .into_values()
            .filter_map(|(path, url)| Some((path?, url?)))
            .collect();
        let listed = files.listed(LISTED)?;
        let listed = String::from_utf8_lossy(&listed);
        let modules = listed.split('\0').filter_map(|line| {
            let (commit, path) = line.strip_prefix(LINK)?.split_once('\t')?;
            let module = Module {
                commit: commit.parse().ok()?,
                address: addresses.get(path).map(|address| (*address).to_owned()),
            };
            Some((path.to_owned(), module))
        });
        Ok(modules.collect())
    }
}

/// The submodules of a commit for a build that compiles it.
#[derive(Debug, Default)]
pub(crate) struct Brought {
    /// Those to lay among its files.
    pub(crate) held: Vec<Submodule>,
    /// Why another is not there, by its folder.
    pub(crate) missing: BTreeMap<String, String>,
}

impl Brought {
    /// What a build went without; none where all are there. The words of `others` are not told.
    pub(crate) fn without(&self, others: bool) -> Option<String> {
        if self.missing.is_empty() {
            return None;
        }
        if others {
            return Some("a submodule that is not to be had".to_owned());
        }
        let missing = self.missing.iter();
        let missing: Vec<String> = missing
            .map(|(at, why)| format!("the submodule `{at}`: {why}"))
            .collect();
        Some(missing.join("; "))
    }
}

/// The libraries that were fetched, each by its commit.
pub(crate) struct Store<'s> {
    /// Its folder, by its path without links.
    folder: PathBuf,
    /// What fetching goes on in; none where it needs no fence.
    fence: Option<&'s Fence>,
    runner: &'s dyn CommandRunner,
    /// The git that the fence starts, asked for once.
    git: OnceCell<PathBuf>,
}

impl<'s> Store<'s> {
    /// The store in the folder `at` of a build.
    pub(crate) fn in_folder(
        at: &Path,
        fence: Option<&'s Fence>,
        runner: &'s dyn CommandRunner,
    ) -> Result<Store<'s>, NoPart> {
        let folder = at.join("libraries.git");
        let failed = |error| NoPart::ForNow(format!("{}: {error}", folder.display()));
        if !folder.join("HEAD").exists() {
            fs::create_dir_all(&folder).map_err(failed)?;
            let made =
                Command::git(["init", "--quiet", "--bare", "--template=", "."], GIT)
                    .cwd(&folder)
                    .env(Env::current().real().for_repo().own_git());
            runner.run(&made)?.checked()?;
        }
        Ok(Store {
            folder,
            fence,
            runner,
            git: OnceCell::new(),
        })
    }

    fn files<'f>(&'f self, commit: &'f Sha) -> Files<'f> {
        Files {
            clone: &self.folder,
            commit,
            runner: self.runner,
        }
    }

    /// Whether it holds `commit`: a fetch keeps all of one or nothing.
    fn holds(&self, commit: &Sha) -> Result<bool, RunError> {
        let held = Command::git(["cat-file", "-e", &format!("{commit}^{{commit}}")], GIT)
            .cwd(&self.folder)
            .env(Env::current().real().for_repo().own_git());
        Ok(self.runner.run(&held)?.succeeded())
    }

    /// The git of Apple's tools: the one in `/usr/bin` looks for it at each start, and refuses to in a fence.
    fn git(&self) -> Result<&Path, RunError> {
        if let Some(git) = self.git.get() {
            return Ok(git);
        }
        let asked = ["/usr/bin/xcrun", "--find", "git"].map(str::to_owned);
        let asked = Command::new(asked, GIT).cwd(&self.folder);
        let told = self.runner.run(&asked)?.checked()?.stdout;
        let git = PathBuf::from(String::from_utf8_lossy(&told).trim());
        Ok(self.git.get_or_init(|| git))
    }

    /// Fetches `commit` from `address` by https: without a sign-in, a redirect, a hook, or a setting of anybody's.
    fn fetch(&self, commit: &Sha, address: &Address) -> Result<Done, RunError> {
        let fetch = [
            "-c",
            "http.followRedirects=false",
            "-c",
            "credential.helper=",
            "-c",
            "fetch.fsckObjects=true",
            // One pack, which is there whole or not at all.
            "-c",
            "fetch.unpackLimit=1",
            "fetch",
            "--quiet",
            "--depth=1",
            "--no-tags",
            "--no-recurse-submodules",
            "--no-write-fetch-head",
            "--",
            &address.to_string(),
            &commit.to_string(),
        ];
        // Xcode may bring a git from before 2.41, which refuses this one; a fetch lays no files, so it needs no attributes.
        let steady = Command::STEADY
            .iter()
            .filter(|word| !word.starts_with("--attr-source"));
        let words = steady.chain(&fetch).map(|word| (*word).to_owned());
        let own = |env: Env| {
            let mut env = env.own_git();
            env.0.insert("GIT_ALLOW_PROTOCOL".into(), "https".into());
            // Its sentences are read.
            env.0.insert("LC_ALL".into(), "C".into());
            env
        };
        let Some(fence) = self.fence else {
            let command = Command::git(words, FETCH)
                .cwd(&self.folder)
                .env(own(Env::current().real().for_repo()));
            return self.runner.run(&command);
        };
        let git = self.git()?;
        let programs = git.parent().unwrap_or(git);
        let may = May {
            starts: programs.parent().map(Path::to_owned).into_iter().collect(),
            writes: vec![self.folder.clone()],
            outside: true,
            ..May::default()
        };
        let argv = [git.to_string_lossy().into_owned()]
            .into_iter()
            .chain(words);
        let command = Command::new(argv, FETCH)
            .cwd(&self.folder)
            .env(own(fence.env(&[programs])));
        fence.lets(may, self.runner).run(&command)
    }

    /// Each submodule that `files` themselves name, to lay among them.
    pub(crate) fn brought(&self, files: &Files<'_>) -> Result<Brought, NoPart> {
        let mut brought = Brought::default();
        for (path, module) in Module::all(files)? {
            if let Some(fence) = self.fence {
                fence.has_time()?;
            }
            let at = Submodule::at(&path, module.commit.clone(), self.folder.clone());
            let held = match at {
                None => Err("its path leads out of the files".to_owned()),
                Some(_) if brought.held.len() >= MOST => {
                    Err("it is one of too many".to_owned())
                }
                Some(at) => self.bring(&module)?.map(|()| at),
            };
            match held {
                Ok(held) => brought.held.push(held),
                Err(why) => {
                    brought.missing.insert(path, why);
                }
            }
        }
        Ok(brought)
    }

    /// The repository of `module`, which stands in `deep` libraries; the reason where it is not to be had.
    fn mount(
        &self,
        module: &Module,
        deep: usize,
    ) -> Result<Result<Mount, String>, NoPart> {
        Ok(match self.bring(module)? {
            Ok(()) => Ok(Mount::of(&self.files(&module.commit), deep)?),
            Err(why) => Err(why),
        })
    }

    /// Has the commit of `module` in the store; the reason where it is not to be had.
    fn bring(&self, module: &Module) -> Result<Result<(), String>, NoPart> {
        if !self.holds(&module.commit)? {
            let address = module.address.as_deref().ok_or(NoAddress);
            let address = match address.and_then(str::parse::<Address>) {
                Ok(address) => address,
                Err(why) => return Ok(Err(why.to_string())),
            };
            // One that was cut off left it, and no other build uses this folder now.
            let lock = self.folder.join("shallow.lock");
            fs::remove_file(&lock).if_there().map_err(|error| {
                NoPart::ForNow(format!("{}: {error}", lock.display()))
            })?;
            let for_good = match self.fetch(&module.commit, &address) {
                Ok(done) if done.succeeded() => None,
                Ok(done) => {
                    let said = done.said();
                    Some(FOR_GOOD.iter().any(|sentence| said.contains(sentence)))
                }
                // It passed a bound of the fence, and would again.
                Err(RunError::Failed { .. }) => Some(true),
                Err(_) => Some(false),
            };
            match for_good {
                None => {}
                Some(true) => {
                    return Ok(Err(format!("{address} does not give it to everybody")));
                }
                Some(false) => {
                    return Err(NoPart::NoNetwork(format!(
                        "{address}, which the commit names, gave no answer now"
                    )));
                }
            }
        }
        Ok(Ok(()))
    }
}

/// The files of a commit, with its libraries where they stand in it. One is fetched when a file of it is first asked for.
pub(crate) struct Whole<'w> {
    files: &'w Files<'w>,
    store: Store<'w>,
    /// The commit itself in the folder without a name, and each library, by its folder with a slash behind it.
    mounts: BTreeMap<String, Mount>,
    /// Why a library is not there, by its folder. None is asked for twice.
    pub(crate) missing: BTreeMap<String, NoPart>,
    /// How many bytes of text were read.
    read: u64,
}

impl<'w> Whole<'w> {
    pub(crate) fn of(
        files: &'w Files<'w>,
        store: Store<'w>,
    ) -> Result<Whole<'w>, NoPart> {
        Ok(Whole {
            mounts: [(String::new(), Mount::of(files, 0)?)].into(),
            files,
            store,
            missing: BTreeMap::new(),
            read: 0,
        })
    }

    /// The repository that `path` stands in, by its folder.
    fn around(&self, path: &str) -> Option<(&str, &Mount)> {
        let holds = self
            .mounts
            .iter()
            .filter(|(at, _)| path.starts_with(at.as_str()));
        let innermost = holds.max_by_key(|(at, _)| at.len())?;
        Some((innermost.0, innermost.1))
    }

    /// Has each library there that `path` leads into. Each look at a path comes by here, so the time of the build ends them
    /// all.
    fn open(&mut self, path: &str) -> Result<(), NoPart> {
        if let Some(fence) = self.store.fence {
            fence.has_time()?;
        }
        loop {
            let Some((at, mount)) = self.around(path) else {
                return Ok(());
            };
            let below = path.get(at.len()..).unwrap_or_default();
            let mut modules = mount.modules.iter();
            let Some((folder, module)) = modules.find(|(folder, _)| {
                let rest = below.strip_prefix(folder.as_str());
                rest.is_some_and(|rest| rest.starts_with('/'))
            }) else {
                return Ok(());
            };
            let folder = format!("{at}{folder}");
            if self.missing.contains_key(&folder) {
                return Ok(());
            }
            let deep = mount.deep + 1;
            let mounted = match deep > DEEPEST || self.mounts.len() > MOST {
                true => {
                    Err("it stands too deep in others, or is one of too many".to_owned())
                }
                false => match self.store.mount(module, deep) {
                    Err(why @ NoPart::NoNetwork(_)) => {
                        self.missing.insert(folder, why);
                        continue;
                    }
                    mounted => mounted?,
                },
            };
            match mounted {
                Ok(mounted) => {
                    self.mounts.insert(format!("{folder}/"), mounted);
                }
                Err(why) => {
                    self.missing.insert(folder, NoPart::InCommit(why));
                }
            }
        }
    }

    /// Whether the file `path` is there.
    pub(crate) fn has(&mut self, path: &str) -> Result<bool, NoPart> {
        self.open(path)?;
        let around = self.around(path);
        Ok(around.is_some_and(|(at, mount)| {
            path.get(at.len()..)
                .is_some_and(|below| mount.paths.contains(below))
        }))
    }

    /// The name of all that stands in `folder`, which ends with a slash.
    pub(crate) fn names(&mut self, folder: &str) -> Result<BTreeSet<String>, NoPart> {
        self.open(folder)?;
        let Some((at, mount)) = self.around(folder) else {
            return Ok(BTreeSet::new());
        };
        let below = folder.get(at.len()..).unwrap_or_default();
        let paths = mount.paths.iter();
        let names = paths
            .filter_map(|path| path.strip_prefix(below)?.split('/').next())
            .map(str::to_owned);
        Ok(names.collect())
    }

    /// The text of each of `paths` that is there.
    pub(crate) fn texts<'p>(
        &mut self,
        paths: impl IntoIterator<Item = &'p str>,
    ) -> Result<Texts, NoPart> {
        let mut each: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for path in paths {
            self.open(path)?;
            if let Some((at, _)) = self.around(path) {
                let below = path.get(at.len()..).unwrap_or_default();
                each.entry(at.to_owned()).or_default().push(below);
            }
        }
        let mut texts = Texts::new();
        for (at, below) in each {
            let Some(mount) = self.mounts.get(&at) else {
                continue;
            };
            let stored = self.store.files(&mount.commit);
            let files = if at.is_empty() { self.files } else { &stored };
            let left = MOST_TEXT.saturating_sub(self.read);
            let read = files.texts_within(below, left)?.ok_or_else(|| {
                NoPart::InCommit(format!(
                    "the contracts take more than {} MB",
                    MOST_TEXT >> 20
                ))
            })?;
            for (below, text) in read {
                self.read += text.len() as u64;
                texts.insert(format!("{at}{below}"), text);
            }
        }
        Ok(texts)
    }
}

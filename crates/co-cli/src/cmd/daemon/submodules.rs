//! The submodules that a commit names, each commit of them kept in a git folder of its own, for the builds of indexes.

use std::{
    collections::BTreeMap,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    slice,
    time::Duration,
};

use crate::cmd::compiles::Given;
use co_callers::{
    MOST_PATHS,
    Submodule,
};
use co_core::{
    Command,
    CommandRunner as _,
    Env,
    IfThere as _,
    Repo,
    RunError,
    Sha,
    System,
};
use co_github::Source;
use co_sys::Size;
use co_watch::callersindex::{
    Place,
    Unmade,
};

/// How long git may take to read what a commit names.
const ASK: Duration = Duration::from_secs(60);
/// How many bytes one may take: whoever writes it says how large it is.
pub const LARGEST: u64 = 1_000_000_000;
/// After how long one that no build used goes.
const UNUSED: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The file in one that a build used, as old as that use.
const USED: &str = "used";
/// The file in one that a build of a main branch used.
const OF_MAIN: &str = "of-main";
/// How git's list of a commit's files begins the line of a submodule.
const GITLINK: &str = "160000 commit ";
/// What stands before a repository's name in the one form of address that is read.
const GITHUB: &str = "https://github.com/";

/// The folder of all, and where they come from.
#[derive(Clone, Debug)]
pub struct Submodules {
    /// `<owner>/<name>/<commit>` in it holds one.
    pub folder: PathBuf,
    /// Where they are fetched from, by nobody's login: the address of one is the word of whoever wrote the commit.
    pub source: Source,
    /// How many bytes one may take, [`LARGEST`] unless a test says less.
    pub largest: u64,
}

/// Those of one commit.
#[derive(Debug, Default)]
pub(crate) struct Brought {
    /// What the build lays among its files.
    pub(crate) held: Vec<Submodule>,
    /// Why others are not there.
    missing: Vec<String>,
    /// Whether another try may bring one of those.
    may_come: bool,
}

/// Why one is not there.
enum Missing {
    ByCommit(String),
    ForNow(String),
}

impl Submodules {
    /// Those that `commit` names, which the repository at `copy` holds. For a build of our own code each is fetched that is
    /// not there; a stranger's gets those alone that a build of a main branch used.
    pub(crate) fn of(
        &self,
        copy: &Path,
        commit: &Sha,
        place: Place,
    ) -> Result<Brought, Unmade> {
        let links = Gitlinks::of(copy, commit).map_err(|error| {
            let why = format!("the submodules: {error}");
            match error {
                // It is as large at the next try.
                RunError::TooMuch { .. } => Unmade::ByCommit(why),
                _ => Unmade::ForNow(why),
            }
        })?;
        let mut brought = Brought::default();
        for (path, link) in links.0 {
            match self.one(&path, &link, place) {
                Ok(held) => brought.held.push(held),
                // Nothing of a stranger's is told in their words.
                Err(_) if matches!(place, Place::Stranger(_)) => {
                    let why = "a submodule is not one that the main branch names";
                    brought.missing.push(why.to_owned());
                }
                Err(Missing::ByCommit(why)) => {
                    brought.missing.push(format!("the submodule {path}: {why}"));
                }
                Err(Missing::ForNow(why)) => {
                    brought.missing.push(format!("the submodule {path}: {why}"));
                    brought.may_come = true;
                }
            }
        }
        if place == Place::Main {
            self.let_go();
        }
        Ok(brought)
    }

    /// The one at `path`.
    fn one(
        &self,
        path: &str,
        link: &Gitlink,
        place: Place,
    ) -> Result<Submodule, Missing> {
        let repo = link.repo.as_ref().ok_or_else(|| {
            Missing::ByCommit(format!("its address is not {GITHUB}<owner>/<name>"))
        })?;
        let folder = self
            .folder
            .join(repo.to_string())
            .join(link.commit.as_str());
        let held =
            Submodule::at(path, link.commit.clone(), folder.clone()).map_err(|_| {
                Missing::ByCommit("its path leads out of the files".to_owned())
            })?;
        if matches!(place, Place::Stranger(_)) {
            if !folder.join(OF_MAIN).exists() {
                return Err(Missing::ByCommit(String::new()));
            }
        } else if !folder.exists() {
            self.fetch(repo, &link.commit, &folder)?;
        }
        let used = [Some(USED), (place == Place::Main).then_some(OF_MAIN)];
        for file in used.into_iter().flatten() {
            let file = folder.join(file);
            fs::write(&file, "").map_err(|error| {
                Missing::ForNow(format!("{}: {error}", file.display()))
            })?;
        }
        Ok(held)
    }

    /// Fetches `commit` of `repo`, without what it stands on, into `folder`, which stands there whole or not at all.
    fn fetch(&self, repo: &Repo, commit: &Sha, folder: &Path) -> Result<(), Missing> {
        let failed =
            |error: io::Error| Missing::ForNow(format!("{}: {error}", folder.display()));
        let beside = folder.parent().unwrap_or(folder);
        fs::create_dir_all(beside).map_err(failed)?;
        let new = tempfile::tempdir_in(beside).map_err(failed)?;
        self.source
            .bring_alone(repo, commit, new.path())
            .map_err(|error| Missing::ForNow(error.to_string()))?;
        let size =
            Size::of(slice::from_ref(&new.path().to_path_buf())).map_err(failed)?;
        if size > self.largest {
            return Err(Missing::ByCommit(format!(
                "it takes {} MB, more than the {} that one may",
                size / 1_000_000,
                self.largest / 1_000_000
            )));
        }
        match fs::rename(new.path(), folder) {
            // Another build brought the same one meanwhile.
            Err(_) if folder.exists() => Ok(()),
            moved => moved.map_err(failed),
        }
    }

    /// Removes those that no build used for long. One that does not go is told in the log.
    fn let_go(&self) {
        let below = |folder: &Path| -> io::Result<Vec<PathBuf>> {
            let Some(entries) = fs::read_dir(folder).if_there()? else {
                return Ok(Vec::new());
            };
            entries.map(|entry| Ok(entry?.path())).collect()
        };
        let unused = || -> io::Result<()> {
            for owner in below(&self.folder)? {
                for repo in below(&owner)? {
                    for one in below(&repo)? {
                        // One without the file is of a fetch that was cut.
                        let used = fs::metadata(one.join(USED)).if_there()?;
                        let at =
                            used.map_or_else(|| fs::metadata(&one), Ok)?.modified()?;
                        if at.elapsed().is_ok_and(|age| age > UNUSED) {
                            fs::remove_dir_all(&one)?;
                        }
                    }
                }
            }
            Ok(())
        };
        if let Err(error) = unused() {
            tracing::warn!(%error, "submodules that no build uses stay");
        }
    }
}

impl Brought {
    /// Adds folders of this machine that the build does not get. Once they are there, another try may succeed.
    pub(crate) fn lacks(&mut self, why: String) {
        self.missing.push(why);
        self.may_come = true;
    }

    /// Adds what a build never gets, however often it is tried.
    pub(crate) fn withheld(&mut self, why: &str) {
        self.missing.push(why.to_owned());
    }

    /// What the build gets of them and of `given`, as `co callers make` takes it.
    pub(crate) fn lent(&self, given: &Given) -> Vec<String> {
        let laid = self.held.iter().map(|one| format!("--submodule={one}"));
        let starts = given.starts.iter().map(|one| format!("--starts={one}"));
        let reads = given.reads.iter().map(|one| format!("--reads={one}"));
        laid.chain(starts).chain(reads).collect()
    }

    /// Why a build gave no index, with what it lacked.
    pub(crate) fn told(&self, why: Unmade) -> Unmade {
        let lacked = |why: String| match self.missing.is_empty() {
            true => why,
            false => format!("{why}\nIt was built without {}", self.missing.join("; ")),
        };
        match why {
            Unmade::Stopped => Unmade::Stopped,
            Unmade::ByCommit(why) if !self.may_come => Unmade::ByCommit(lacked(why)),
            Unmade::ByCommit(why) | Unmade::ForNow(why) => Unmade::ForNow(lacked(why)),
        }
    }
}

/// A submodule as a commit names it.
struct Gitlink {
    commit: Sha,
    /// Its repository; none where its address has another form.
    repo: Option<Repo>,
}

/// All of a commit, by their paths.
struct Gitlinks(BTreeMap<String, Gitlink>);

impl Gitlinks {
    fn of(copy: &Path, commit: &Sha) -> Result<Gitlinks, RunError> {
        let git = |args: &[&str], what| {
            let env = Env::current().real().own_git();
            let command = Command::git(args, ASK).cwd(copy).env(env);
            System::default().run(&command.at_most(what, MOST_PATHS))
        };
        let listed = ["ls-tree", "-r", "-z", commit.as_str()];
        let files = git(&listed, "the paths of the commit")?;
        if !files.succeeded() {
            // The build says it itself where the copy does not hold the commit.
            return Ok(Gitlinks(BTreeMap::new()));
        }
        let files = String::from_utf8_lossy(&files.stdout).into_owned();
        let named = files.split('\0').filter_map(|line| {
            let (commit, path) = line.strip_prefix(GITLINK)?.split_once('\t')?;
            Some((path.to_owned(), commit.parse::<Sha>().ok()?))
        });
        let named: Vec<_> = named.collect();
        if named.is_empty() {
            return Ok(Gitlinks(BTreeMap::new()));
        }
        // It ends with a failure where the commit has no such file, and then none has an address.
        let blob = format!("{commit}:.gitmodules");
        let asked = r"^submodule\..*\.(path|url)$";
        let named_as = ["config", "-z", "--blob", &blob, "--get-regexp", asked];
        let said = git(&named_as, "the names of its submodules")?;
        let said = String::from_utf8_lossy(&said.stdout).into_owned();
        let (mut paths, mut addresses) = (BTreeMap::new(), BTreeMap::new());
        for (key, value) in said.split('\0').filter_map(|one| one.split_once('\n')) {
            if let Some(name) = key.strip_suffix(".path") {
                paths.insert(value, name);
            } else if let Some(name) = key.strip_suffix(".url") {
                addresses.insert(name, value);
            }
        }
        let links = named.into_iter().map(|(path, commit)| {
            let address = paths
                .get(path.as_str())
                .and_then(|name| addresses.get(name));
            let repo = address.and_then(|address| Gitlink::repo(address));
            (path, Gitlink { commit, repo })
        });
        Ok(Gitlinks(links.collect()))
    }
}

impl Gitlink {
    /// The repository at `address`, where that has the one form that is read.
    fn repo(address: &str) -> Option<Repo> {
        let name = address.strip_prefix(GITHUB)?;
        let name = name.strip_suffix('/').unwrap_or(name);
        let name = name.strip_suffix(".git").unwrap_or(name);
        let is_word = |part: &str| !part.starts_with('-');
        name.split('/').all(is_word).then(|| name.parse().ok())?
    }
}

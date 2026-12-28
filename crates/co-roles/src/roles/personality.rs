//! The copies of the texts that the roles' cards are made from, and the folder that serves each task's pin.
//!
//! One read-only export per version of the texts in each checkout, at `personality/<name>/`, so agents read plain files at
//! their task's version. A company without a pin has its texts in its own repository, and nothing is fetched. A pinned
//! repository has one shallow cache per machine, in the checkout's common git directory, so every worktree shares it. A checkout serves its own pin and the company commits its tasks recorded
//! (`personality/.keep`), each with its prompts at `personality/<commit>.agents/`.

use std::{
    cell::{
        OnceCell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    ffi::OsString,
    fs::{
        self,
        Permissions,
    },
    io,
    os::unix::fs::PermissionsExt,
    path::{
        Path,
        PathBuf,
    },
    process,
    sync::LazyLock,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    GitDir,
    IfThere as _,
    Refusal,
    Refuses,
    Replace as _,
    RunError,
    Sha,
    ShortSha as _,
    StoreJson,
    System,
    pattern,
};
use co_github::{
    GitObject,
    GitObjects,
};
use co_store::{
    roster::{
        DirectoryError,
        RosterError,
    },
    store::StoreError,
    task::LoadError,
};
use co_sys::FileLock;
use indexmap::IndexMap;
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};
use sha1::{
    Digest,
    Sha1,
};
use thiserror::Error;

use super::{
    catalog::{
        Paths,
        Pin,
        Section,
        Texts,
    },
    pins::{
        PinStateError,
        TaskPin,
    },
};

/// The folder of a checkout that holds the exports and the task pins' prompts.
pub const EXPORT: &str = "personality";
/// The file in an export naming its commit and paths.
pub const STAMP: &str = ".pin";
/// The keep list: the company commits this checkout's tasks recorded.
pub const KEEP: &str = ".keep";
/// What a task pin's prompts folder adds to its commit.
pub const PROMPTS: &str = ".agents";
/// Under the SessionStart hook's 120 s, so a stuck fetch fails with a message instead of being killed.
const DEADLINE: Duration = Duration::from_secs(90);
static GITHUB_SSH: LazyLock<Regex> =
    pattern!(r"^(?:git@github\.com:|ssh://git@github\.com/)");

/// Why a personality export, a keep list or a task pin cannot be served.
#[derive(Debug, Error)]
pub enum PersonalityError {
    /// A git that failed or gave no answer.
    #[error("git {command}: {why}")]
    Git {
        /// Its arguments.
        command: String,
        /// What it said, trimmed, or that it did not answer.
        why: String,
    },
    /// The export folder is a link or a file.
    #[error("{} is a symlink or a file, not the export folder; remove it", .0.display())]
    NotAFolder(PathBuf),
    /// The keep list is a link.
    #[error("{} is a symlink, not the keep list; remove it", .0.display())]
    KeepLink(PathBuf),
    /// A start section the file lacks.
    #[error("{file} at {short} has no heading {heading:?}")]
    NoHeading {
        /// The file.
        file: String,
        /// The pin's short commit.
        short: String,
        /// The heading.
        heading: String,
    },
    /// A pattern of the working set that does not read as one.
    #[error("a path of the pin is not a pattern: {0}")]
    Pattern(#[from] globset::Error),
    /// A commit that holds none of the texts.
    #[error(
        "{short} holds nothing at the `paths` of [personality], {paths}: commit the texts first"
    )]
    NoTexts {
        /// The paths.
        paths: String,
        /// The short commit.
        short: String,
    },
    /// An entry of the commit that is no file: a link or a submodule.
    #[error("{path} at {short} is not a file, so it cannot be exported")]
    NotAFile {
        /// The path.
        path: String,
        /// The pin's short commit.
        short: String,
    },
    /// A file or folder that cannot be read or written.
    #[error("{}: {source}", .path.display())]
    Io {
        /// The path.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A pin this repository does not have, even after a fetch: a typo, or a personality commit.
    #[error(
        "{0} is not a commit of this repository; a task's pin is the company commit in its status.md"
    )]
    NotACommit(Sha),
    /// A commit of this repository that is not on origin's main: a branch head no review approved.
    #[error("{0} is not on origin's main; a task's pin is a merged commit")]
    NotMerged(Sha),
    /// A task pin that cannot be read or serves no prompt for a role.
    #[error("{0}")]
    Pin(String),
    /// GitHub cannot say whether a task pin is on origin's main.
    #[error(transparent)]
    PinState(#[from] PinStateError),
    /// The store's tasks cannot be read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// A task cannot be read.
    #[error(transparent)]
    Task(#[from] LoadError),
    /// The roster cannot be read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The members cannot be read.
    #[error(transparent)]
    Directory(#[from] DirectoryError),
    /// An address that names nobody.
    #[error(transparent)]
    Nobody(#[from] Refusal),
}

impl Refuses for PersonalityError {}

impl PersonalityError {
    /// The error for `path`.
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> PersonalityError + '_ {
        move |source| PersonalityError::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// How git runs on one repository.
#[derive(Clone, Copy, Default)]
pub(crate) struct Git<'a> {
    /// What stands before each command.
    pub(crate) options: &'a [&'a str],
    /// The folder it runs in; none for this process's own.
    pub(crate) cwd: Option<&'a Path>,
}

impl Git<'_> {
    /// git's standard output with `args`, fed `input`; git never waits for a credential, passphrase or host-key
    /// answer nobody is there to give, and it runs no hook of the repository.
    pub(crate) fn run(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
    ) -> Result<Vec<u8>, PersonalityError> {
        let args = [self.options, args].concat();
        let mut env = Env::current().real().for_repo();
        env.0
            .insert(OsString::from("GIT_TERMINAL_PROMPT"), OsString::from("0"));
        env.0
            .entry(OsString::from("GIT_SSH_COMMAND"))
            .or_insert_with(|| OsString::from("ssh -o BatchMode=yes"));
        let mut command = Command::steady_git(&args, DEADLINE).env(env);
        if let Some(cwd) = self.cwd {
            command = command.cwd(cwd);
        }
        if let Some(input) = input {
            command = command.input(input);
        }
        let failed = |why: String| PersonalityError::Git {
            command: args.join(" "),
            why,
        };
        match System::default().run(&command) {
            Ok(done) if done.succeeded() => Ok(done.stdout),
            Ok(done) => Err(failed(done.said())),
            Err(RunError::Timeout { .. }) => {
                Err(failed(format!("no answer in {} s", DEADLINE.as_secs())))
            }
            Err(e) => Err(failed(e.to_string())),
        }
    }

    /// The object each of `names` names (`<rev>:<path>` or an id), in order, read in one `git cat-file --batch` run;
    /// none for a name git has no object for.
    pub(crate) fn objects(
        &self,
        names: &[String],
    ) -> Result<Vec<Option<GitObject>>, PersonalityError> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let input: String = names.iter().map(|name| format!("{name}\n")).collect();
        let out = self.run(&["cat-file", "--batch"], Some(input.as_bytes()))?;
        let mut answers = GitObjects::of(&out);
        names
            .iter()
            .map(|name| {
                answers.read().map_err(|why| PersonalityError::Git {
                    command: "cat-file --batch".to_owned(),
                    why: format!("{name}: {why}"),
                })
            })
            .collect()
    }
}

/// What the exports and prompts folders do to the tree a path names.
pub(crate) trait Tree {
    /// Removes the file, folder or link, never what a link points at; nothing there is nothing to do.
    fn delete(&self) -> Result<(), PersonalityError>;

    /// Makes every file under the folder read-only: the owner's text is read-only to the company. Folders
    /// stay writable: `git worktree remove` cannot delete a file inside a read-only folder.
    fn read_only(&self) -> Result<(), PersonalityError>;
}

impl Tree for Path {
    fn delete(&self) -> Result<(), PersonalityError> {
        let removed = match fs::symlink_metadata(self).if_there() {
            Ok(Some(meta)) if meta.is_dir() => fs::remove_dir_all(self),
            Ok(Some(_)) => fs::remove_file(self),
            Ok(None) => Ok(()),
            Err(e) => Err(e),
        };
        removed.map_err(PersonalityError::io(self))
    }

    fn read_only(&self) -> Result<(), PersonalityError> {
        for entry in fs::read_dir(self).map_err(PersonalityError::io(self))? {
            let path = entry.map_err(PersonalityError::io(self))?.path();
            let meta =
                fs::symlink_metadata(&path).map_err(PersonalityError::io(&path))?;
            if meta.is_dir() {
                path.read_only()?;
            } else if meta.is_file() {
                fs::set_permissions(&path, Permissions::from_mode(0o444))
                    .map_err(PersonalityError::io(&path))?;
            }
        }
        Ok(())
    }
}

/// git's blob id of `data`.
pub(crate) fn blob_id(data: &[u8]) -> String {
    let mut hash = Sha1::new();
    hash.update(format!("blob {}\0", data.len()).as_bytes());
    hash.update(data);
    hex::encode(hash.finalize())
}

/// The files of one version of the texts, by path: each one's mode and blob.
struct Listed(BTreeMap<String, (String, String)>);

impl Listed {
    /// Those that `paths` hold of what `git ls-tree -r -z` printed.
    fn of(printed: &str, paths: &Paths) -> Listed {
        let entries = printed.split('\0').filter_map(|line| {
            let (meta, path) = line.split_once('\t')?;
            let mut fields = meta.split_whitespace();
            let (mode, blob) = (fields.next()?, fields.nth(1)?);
            paths
                .hold(path)
                .then(|| (path.to_owned(), (mode.to_owned(), blob.to_owned())))
        });
        Listed(entries.collect())
    }

    /// What names them: one hash over the mode, the blob and the path of each, in the order of the paths.
    fn name(&self) -> Result<Sha, PersonalityError> {
        let mut hash = Sha1::new();
        for (path, (mode, blob)) in &self.0 {
            hash.update(format!("{mode} {blob}\t{path}\0").as_bytes());
        }
        let name = hex::encode(hash.finalize());
        name.parse().map_err(|_| {
            PersonalityError::Pin(format!("the hash of the texts reads {name}"))
        })
    }
}

/// A company checkout: where its exports, keep list and the machine's personality cache are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout(pub PathBuf);

impl Checkout {
    /// git's standard output with `args`, run in this checkout, as text.
    fn git(&self, args: &[&str]) -> Result<String, PersonalityError> {
        let git = Git {
            cwd: Some(&self.0),
            ..Git::default()
        };
        git.run(args, None)
            .map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    /// `personality/` as a real folder: a link there would let pruning and exports delete or write through it.
    pub fn folder(&self) -> Result<PathBuf, PersonalityError> {
        let path = self.0.join(EXPORT);
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.is_dir() => Err(PersonalityError::NotAFolder(path)),
            _ => Ok(path),
        }
    }

    /// The machine's personality cache, in the repository's common git directory.
    pub fn cache(&self) -> Result<PathBuf, PersonalityError> {
        Ok(self.shared()?.join("personality.git"))
    }

    /// The repository's common git directory.
    fn shared(&self) -> Result<PathBuf, PersonalityError> {
        GitDir::shared(&self.0, &System::default()).map_err(|e| PersonalityError::Git {
            command: "rev-parse --git-common-dir".to_owned(),
            why: e.to_string(),
        })
    }

    /// The checkout's own texts at `commit`, by what `texts` takes of them.
    pub(crate) fn version(
        &self,
        texts: &Texts,
        commit: Sha,
    ) -> Result<Version, PersonalityError> {
        let listed = self.git(&["ls-tree", "-r", "-z", commit.as_str()])?;
        let listed = Listed::of(&listed, &Paths::of(&texts.paths)?);
        if listed.0.is_empty() {
            return Err(PersonalityError::NoTexts {
                paths: texts.paths.join(", "),
                short: commit.short_sha().to_owned(),
            });
        }
        Ok(Version {
            name: listed.name()?,
            commit,
        })
    }

    /// The machine's writer lock over the cache and every checkout's exports, once no other writer has it.
    pub fn lock(&self) -> Result<FileLock, PersonalityError> {
        let cache = self.cache()?;
        if let Some(parent) = cache.parent() {
            fs::create_dir_all(parent).map_err(PersonalityError::io(parent))?;
        }
        let mut path = cache.into_os_string();
        path.push(".lock");
        let path = PathBuf::from(path);
        FileLock::open(&path).map_err(PersonalityError::io(&path))
    }

    /// The pins this checkout's tasks recorded, each with the tasks that keep it, in the list's order.
    pub fn kept(&self) -> Result<IndexMap<Sha, Vec<String>>, PersonalityError> {
        let path = self.folder()?.join(KEEP);
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_symlink()) {
            return Err(PersonalityError::KeepLink(path));
        }
        let Some(text) = fs::read_to_string(&path)
            .if_there()
            .map_err(PersonalityError::io(&path))?
        else {
            return Ok(IndexMap::new());
        };
        let mut pins: IndexMap<Sha, Vec<String>> = IndexMap::new();
        for line in text.lines() {
            let (commit, task) = line.split_once(' ').unwrap_or((line, ""));
            if let Ok(commit) = commit.parse() {
                pins.entry(commit).or_default().push(task.to_owned());
            }
        }
        Ok(pins)
    }

    /// Records that `task` reads `commit` here from now: its lines for earlier pins go,
    /// so an earlier pin's export stays
    /// only while another task or member keeps it, and the export of `commit` until the task is released.
    pub fn keep(&self, commit: &Sha, task: &str) -> Result<(), PersonalityError> {
        if self.keeps_only(commit, task)? {
            return Ok(());
        }
        let lock = self.lock()?;
        let mut lines = self.keep_lines(|_, t| t != task)?;
        lines.push(format!("{commit} {task}"));
        let written = self.write_keep(&lines);
        drop(lock);
        written
    }

    /// Whether `commit` is the one pin `task` keeps here.
    pub fn keeps_only(&self, commit: &Sha, task: &str) -> Result<bool, PersonalityError> {
        let kept = self.kept()?;
        let mut pins = kept
            .iter()
            .filter(|(_, tasks)| tasks.iter().any(|t| t == task))
            .map(|(pin, _)| pin);
        Ok(pins.next() == Some(commit) && pins.next().is_none())
    }

    /// Drops every pin `task` recorded here; the next sync removes exports nobody keeps.
    pub fn release(&self, task: &str) -> Result<(), PersonalityError> {
        let lock = self.lock()?;
        let lines = self.keep_lines(|_, t| t != task)?;
        let written = self.write_keep(&lines);
        drop(lock);
        written
    }

    /// Drops every keep line naming `commit`, whichever task recorded it.
    pub fn forget(&self, commit: &str) -> Result<(), PersonalityError> {
        let lock = self.lock()?;
        let lines = self.keep_lines(|c, _| c != commit)?;
        let written = self.write_keep(&lines);
        drop(lock);
        written
    }

    /// Removes every entry of `personality/` but the keep list, the personality `exports` and the `prompts` folders of
    /// the company commits kept; a link is removed like any stray entry. Returns the names removed.
    pub fn prune(
        &self,
        exports: &BTreeSet<Sha>,
        prompts: &BTreeSet<Sha>,
    ) -> Result<Vec<String>, PersonalityError> {
        let path = self.folder()?;
        if !path.is_dir() {
            return Ok(Vec::new());
        }
        let mut wanted: BTreeSet<OsString> =
            exports.iter().map(|c| OsString::from(c.as_str())).collect();
        wanted.insert(OsString::from(KEEP));
        wanted.extend(
            prompts
                .iter()
                .map(|c| OsString::from(format!("{c}{PROMPTS}"))),
        );
        let mut entries: Vec<(OsString, bool)> = Vec::new();
        for entry in fs::read_dir(&path).map_err(PersonalityError::io(&path))? {
            let entry = entry.map_err(PersonalityError::io(&path))?;
            let link = entry
                .file_type()
                .map_err(PersonalityError::io(&entry.path()))?
                .is_symlink();
            entries.push((entry.file_name(), link));
        }
        entries.sort();
        entries.retain(|(name, link)| *link || !wanted.contains(name));
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let lock = self.lock()?;
        let mut removed = Vec::new();
        for (name, _) in entries {
            path.join(&name).delete()?;
            removed.push(name.to_string_lossy().into_owned());
        }
        drop(lock);
        Ok(removed)
    }

    /// Drops every keep line whose task or session `alive` does not hold; returns the lines dropped, writing the list
    /// only when there are some.
    pub fn retain(
        &self,
        alive: impl Fn(&str) -> bool,
    ) -> Result<Vec<String>, PersonalityError> {
        let dropped = self.keep_lines(|_, task| !alive(task))?;
        if dropped.is_empty() {
            return Ok(dropped);
        }
        let lock = self.lock()?;
        let lines = self.keep_lines(|_, task| alive(task))?;
        let written = self.write_keep(&lines);
        drop(lock);
        written.map(|()| dropped)
    }

    /// The keep list's lines `keep` holds, as `<commit> <task>`.
    fn keep_lines(
        &self,
        keep: impl Fn(&str, &str) -> bool,
    ) -> Result<Vec<String>, PersonalityError> {
        let kept = self.kept()?;
        let lines = kept
            .iter()
            .flat_map(|(commit, tasks)| tasks.iter().map(move |task| (commit, task)))
            .filter(|(commit, task)| keep(commit.as_str(), task))
            .map(|(commit, task)| format!("{commit} {task}"));
        Ok(lines.collect())
    }

    /// Lays `export`, a folder of `personality/`, anew: what `fill` writes and `stamp`, read-only, under another name
    /// first, then swapped in, so a reader sees the whole folder or none, never a link's target. Under [`Checkout::lock`].
    pub(crate) fn lay(
        &self,
        export: &Path,
        stamp: &str,
        fill: impl FnOnce(&Path) -> Result<(), PersonalityError>,
    ) -> Result<(), PersonalityError> {
        let name = export.file_name().unwrap_or_default().display();
        let aside = |what: &str| {
            self.0
                .join(format!(".{EXPORT}.{what}.{name}.{}", process::id()))
        };
        let (new, old) = (aside("new"), aside("old"));
        new.delete()?;
        old.delete()?;
        fs::create_dir_all(&new).map_err(PersonalityError::io(&new))?;
        let written = fill(&new).and_then(|()| {
            let path = new.join(STAMP);
            fs::write(&path, stamp).map_err(PersonalityError::io(&path))
        });
        if let Err(e) = written {
            new.delete()?;
            return Err(e);
        }
        new.read_only()?;
        let folder = self.folder()?;
        fs::create_dir_all(&folder).map_err(PersonalityError::io(&folder))?;
        match fs::symlink_metadata(export) {
            Ok(meta) if meta.is_dir() => fs::rename(export, &old),
            Ok(_) => fs::remove_file(export),
            Err(_) => Ok(()),
        }
        .map_err(PersonalityError::io(export))?;
        fs::rename(&new, export).map_err(PersonalityError::io(&new))?;
        old.delete()
    }

    /// Replaces the keep list through a temporary file, so a link there is replaced, never written through.
    fn write_keep(&self, lines: &[String]) -> Result<(), PersonalityError> {
        let path = self.folder()?;
        fs::create_dir_all(&path).map_err(PersonalityError::io(&path))?;
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let keep = path.join(KEEP);
        keep.replace_with(text.as_bytes())
            .map_err(PersonalityError::io(&keep))
    }
}

/// What an export's stamp holds.
#[derive(Serialize, Deserialize)]
struct Stamp {
    commit: Sha,
    paths: Vec<String>,
}

impl Stamp {
    /// That of `export`; none for a folder without one.
    fn of(export: &Path) -> Option<Stamp> {
        serde_json::from_str(&fs::read_to_string(export.join(STAMP)).ok()?).ok()
    }
}

/// One version of the texts: the commit that git reads them at, and what prompts and the export's folder call it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// The pinned commit, or the texts' own hash where they are the repository's: a prompt in a commit can't name that
    /// commit.
    pub name: Sha,
    /// A commit that holds them.
    pub commit: Sha,
}

impl Version {
    /// A pinned one, which its commit names.
    pub fn pinned(commit: Sha) -> Version {
        Version {
            name: commit.clone(),
            commit,
        }
    }

    /// What the prompts made from it are stamped with: the commit of a pinned one; of another its name, then the commit.
    pub(crate) fn stamp(&self) -> String {
        match self.is_pinned() {
            true => format!("{}\n", self.commit),
            false => format!("{} {}\n", self.name, self.commit),
        }
    }

    /// The version that the line `stamp` names; none for another line.
    pub(crate) fn stamped(stamp: &str) -> Option<Version> {
        match stamp.split_once(' ') {
            None => Some(Version::pinned(stamp.parse().ok()?)),
            Some((name, commit)) => Some(Version {
                name: name.parse().ok()?,
                commit: commit.parse().ok()?,
            }),
        }
    }

    /// Whether its commit names it.
    fn is_pinned(&self) -> bool {
        self.name == self.commit
    }

    /// The first seven characters of its name.
    pub fn short(&self) -> &str {
        self.name.short_sha()
    }
}

/// One version of the texts: its objects and its export. Of pinned texts nothing runs git until a read needs a file the
/// export does not hold, or a sync finds the export missing.
#[derive(Debug)]
pub struct Personality {
    checkout: Checkout,
    /// Which texts, and where they stand.
    pub texts: Texts,
    /// The version it serves.
    pub version: Version,
    /// The git folder that holds the texts: the cache of pinned ones, else the checkout's.
    git_dir: OnceCell<PathBuf>,
    /// Its export, `personality/<name>/`.
    pub export: PathBuf,
    url: Option<String>,
    /// Whether a read may take the export's copy of a file; a check reads the commit alone.
    reads_export: bool,
    blobs: RefCell<HashMap<String, String>>,
    paths: OnceCell<BTreeSet<String>>,
    held: OnceCell<Paths>,
}

impl Personality {
    /// The texts that `texts` names, served in the checkout at `root`: pinned ones are fetched from `url`, else from GitHub
    /// over the protocol of the checkout's origin, and the repository's own are those of the checkout's commit.
    pub fn new(
        root: &Path,
        texts: Texts,
        url: Option<String>,
    ) -> Result<Personality, PersonalityError> {
        let checkout = Checkout(root.to_path_buf());
        let version = match &texts.pin {
            Some(pin) => Version::pinned(pin.commit.clone()),
            None => {
                let head = checkout.git(&["rev-parse", "--verify", "HEAD^{commit}"])?;
                let head =
                    head.trim_end().parse().map_err(|_| PersonalityError::Git {
                        command: "rev-parse HEAD".to_owned(),
                        why: format!("{head:?} is no commit"),
                    })?;
                checkout.version(&texts, head)?
            }
        };
        Ok(Personality::of(
            checkout,
            texts,
            version,
            OnceCell::new(),
            url,
        ))
    }

    fn of(
        checkout: Checkout,
        texts: Texts,
        version: Version,
        git_dir: OnceCell<PathBuf>,
        url: Option<String>,
    ) -> Personality {
        Personality {
            export: checkout.0.join(EXPORT).join(version.name.as_str()),
            checkout,
            texts,
            version,
            git_dir,
            url,
            reads_export: true,
            blobs: RefCell::default(),
            paths: OnceCell::new(),
            held: OnceCell::new(),
        }
    }

    /// The version `named` of the texts of the task pin `pin`. Pinned ones are laid by these texts' paths, as every other
    /// export here is. In a `quick` pass the export's own stamp says which files the repository's texts are.
    pub(crate) fn of_pin(
        &self,
        pin: &TaskPin,
        named: Version,
        quick: bool,
    ) -> Result<Personality, PersonalityError> {
        let export = self.checkout.0.join(EXPORT).join(named.name.as_str());
        let stamp = quick.then(|| Stamp::of(&export)).flatten();
        let texts = match (named.is_pinned(), &self.texts.pin, stamp) {
            (true, Some(here), _) => Texts {
                pin: Some(Pin {
                    commit: named.commit.clone(),
                    ..here.clone()
                }),
                ..self.texts.clone()
            },
            (false, _, Some(Stamp { paths, .. })) => Texts {
                pin: None,
                paths,
                start: Vec::new(),
            },
            _ => pin.texts()?,
        };
        Ok(self.at(texts, named))
    }

    /// The version `named` of `texts`, which may stand elsewhere than these.
    fn at(&self, texts: Texts, named: Version) -> Personality {
        let same_place = texts.pin.is_some() == self.texts.pin.is_some();
        let git_dir = match same_place {
            true => self.git_dir.clone(),
            false => OnceCell::new(),
        };
        Personality::of(
            self.checkout.clone(),
            texts,
            named,
            git_dir,
            self.url.clone(),
        )
    }

    /// The same texts as `commit` has them: a commit of the repository that they stand in, or the name of an export.
    pub fn of_commit(&self, commit: Sha) -> Result<Personality, PersonalityError> {
        let version = match &self.texts.pin {
            Some(_) => Version::pinned(commit),
            None => {
                match Stamp::of(&self.checkout.0.join(EXPORT).join(commit.as_str())) {
                    Some(stamp) => Version {
                        name: commit,
                        commit: stamp.commit,
                    },
                    None => self.checkout.version(&self.texts, commit)?,
                }
            }
        };
        Ok(self.at(self.texts.clone(), version))
    }

    /// The same personality read from its commit alone: what a check composes the agents from, so an edited export
    /// is reported as itself and not again as every agent file that quotes it.
    pub fn committed(&self) -> Personality {
        Personality {
            reads_export: false,
            ..self.at(self.texts.clone(), self.version.clone())
        }
    }

    /// Where the personality is fetched from: the url given, else the personality repo over the same protocol as the
    /// checkout's origin, which is known to authenticate.
    fn url(&self, repo: &str) -> String {
        if let Some(url) = &self.url {
            return url.clone();
        }
        let origin = self
            .checkout
            .git(&["remote", "get-url", "origin"])
            .unwrap_or_default();
        match GITHUB_SSH.is_match(origin.trim()) {
            true => format!("git@github.com:{repo}.git"),
            false => format!("https://github.com/{repo}.git"),
        }
    }

    /// The git folder that holds the texts, found on first use.
    fn git_dir(&self) -> Result<&PathBuf, PersonalityError> {
        if let Some(found) = self.git_dir.get() {
            return Ok(found);
        }
        let found = match self.texts.pin {
            Some(_) => self.checkout.cache()?,
            None => self.checkout.shared()?,
        };
        Ok(self.git_dir.get_or_init(|| found))
    }

    fn git(&self, args: &[&str]) -> Result<Vec<u8>, PersonalityError> {
        let dir = format!("--git-dir={}", self.git_dir()?.display());
        let git = Git {
            options: &[&dir],
            ..Git::default()
        };
        git.run(args, None)
    }

    /// The export's copy of `path`, when the export is stamped with the pin and its working set holds the path.
    fn exported_file(&self, path: &str) -> Result<Option<PathBuf>, PersonalityError> {
        let inside = !path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
        Ok(
            (self.reads_export && inside && self.exported(path)? && self.in_sync()?)
                .then(|| self.export.join(path)),
        )
    }

    /// Whether the commit holds `path`.
    pub fn has(&self, path: &str) -> Result<bool, PersonalityError> {
        if let Some(file) = self.exported_file(path)?
            && fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file())
        {
            return Ok(true);
        }
        if self.paths.get().is_none() {
            let out = self.git(&[
                "ls-tree",
                "-r",
                "-z",
                "--name-only",
                self.version.commit.as_str(),
            ])?;
            let paths = out
                .split(|b| *b == 0)
                .filter(|p| !p.is_empty())
                .map(|p| String::from_utf8_lossy(p).into_owned());
            let _ = self.paths.set(paths.collect());
        }
        Ok(self.paths.get().is_some_and(|paths| paths.contains(path)))
    }

    /// The text of `path` at the commit.
    pub fn read(&self, path: &str) -> Result<String, PersonalityError> {
        if let Some(text) = self.blobs.borrow().get(path) {
            return Ok(text.clone());
        }
        if let Some(file) = self.exported_file(path)?
            && let Ok(text) = fs::read_to_string(file)
        {
            return Ok(text);
        }
        let out = self.git(&["show", &format!("{}:{path}", self.version.commit)])?;
        let text = String::from_utf8_lossy(&out).into_owned();
        self.blobs
            .borrow_mut()
            .insert(path.to_owned(), text.clone());
        Ok(text)
    }

    /// The heading's text up to the next heading of the same or a higher level, or a `---` rule.
    pub fn section(&self, section: &Section) -> Result<String, PersonalityError> {
        let text = self.read(&section.file)?;
        let lines: Vec<&str> = text.lines().collect();
        let Some(start) = lines.iter().position(|line| *line == section.heading) else {
            return Err(PersonalityError::NoHeading {
                file: section.file.clone(),
                short: self.version.short().to_owned(),
                heading: section.heading.clone(),
            });
        };
        let level = section.heading.len() - section.heading.trim_start_matches('#').len();
        let ends = |line: &str| {
            let hashes = line.len() - line.trim_start_matches('#').len();
            line.trim() == "---"
                || (1..=level).contains(&hashes) && line[hashes..].starts_with(' ')
        };
        let end = (start + 1..lines.len())
            .find(|&i| ends(lines[i]))
            .unwrap_or(lines.len());
        Ok(format!("{}\n", lines[start..end].join("\n").trim()))
    }

    /// The stamp of the export, in the layout of Python's `json.dumps`.
    fn stamp(&self) -> Result<String, PersonalityError> {
        let stamp = Stamp {
            commit: self.version.commit.clone(),
            paths: self.texts.paths.clone(),
        };
        StoreJson { ascii: true }
            .write(&stamp)
            .map(|json| json + "\n")
            .map_err(|e| {
                PersonalityError::Pin(format!(
                    "the stamp of {}: {e}",
                    self.version.short()
                ))
            })
    }

    /// Whether the export is a folder stamped with this version. Many commits hold the repository's own texts of one name,
    /// and any of them may stand there.
    pub(crate) fn in_sync(&self) -> Result<bool, PersonalityError> {
        if fs::symlink_metadata(&self.export).is_ok_and(|meta| meta.is_symlink()) {
            return Ok(false);
        }
        if self.texts.pin.is_none() {
            return Ok(Stamp::of(&self.export)
                .is_some_and(|stamp| stamp.paths == self.texts.paths));
        }
        let stamp = self.stamp()?;
        Ok(fs::read_to_string(self.export.join(STAMP)).is_ok_and(|have| have == stamp))
    }

    /// Brings the commit into the machine's cache, so that each of its files reads without an export.
    pub fn fetch(&self) -> Result<(), PersonalityError> {
        if self.texts.pin.is_none() || self.has_commit() {
            return Ok(());
        }
        let lock = self.checkout.lock()?;
        let fetched = self.fetch_locked();
        drop(lock);
        fetched.map(|_| ())
    }

    /// Writes the export once: one stamped with the pin is left as it is, with no git run; true when it wrote one.
    pub fn sync(&self) -> Result<bool, PersonalityError> {
        if self.in_sync()? {
            return Ok(false);
        }
        let lock = self.checkout.lock()?;
        self.fetch_locked()?;
        let laid = match self.in_sync()? {
            true => false,
            false => {
                self.lay_down()?;
                true
            }
        };
        drop(lock);
        Ok(laid)
    }

    /// Brings the cache and the export to the pin, replacing an export with any file that differs from it; true when
    /// it changed anything.
    pub fn repair(&self) -> Result<bool, PersonalityError> {
        if self.has_commit() && self.in_sync()? && self.differing()?.is_empty() {
            return Ok(false);
        }
        let lock = self.checkout.lock()?;
        let fetched = self.fetch_locked()?;
        let changed = match self.in_sync()? && self.differing()?.is_empty() {
            true => fetched,
            false => {
                self.lay_down()?;
                true
            }
        };
        drop(lock);
        Ok(changed)
    }

    /// Files of the export that differ from the pinned commit, or why the export cannot be checked.
    pub fn drift(&self) -> Result<Vec<String>, PersonalityError> {
        let name = &self.version.name;
        if !self.in_sync()? {
            return Ok(vec![format!(
                "{EXPORT}/{name}/ is missing or not at the pinned paths"
            )]);
        }
        let differing = self.differing()?;
        Ok(differing
            .iter()
            .map(|p| format!("{EXPORT}/{name}/{p} differs from the pin"))
            .collect())
    }

    /// Deletes the export, so an agent's read fails instead of returning other text.
    pub fn remove(&self) -> Result<(), PersonalityError> {
        self.checkout.folder()?;
        self.export.delete()
    }

    /// The paths whose blob in the export differs from the commit's, sorted; a link in the export differs whatever it
    /// points at, so a sync replaces it instead of reading through it.
    fn differing(&self) -> Result<Vec<String>, PersonalityError> {
        let want = self.tree()?;
        let mut have = BTreeMap::new();
        Personality::walk(&self.export, &self.export, &mut have)?;
        let paths: BTreeSet<&String> = want.keys().chain(have.keys()).collect();
        Ok(paths
            .into_iter()
            .filter(|p| want.get(*p).map(|(_, id)| id) != have.get(*p))
            .cloned()
            .collect())
    }

    /// Each file and link under `folder`, by its path under `top`, with its blob id or `symlink`; no link is followed.
    fn walk(
        top: &Path,
        folder: &Path,
        into: &mut BTreeMap<String, String>,
    ) -> Result<(), PersonalityError> {
        let Some(entries) = fs::read_dir(folder)
            .if_there()
            .map_err(PersonalityError::io(folder))?
        else {
            return Ok(());
        };
        for entry in entries {
            let path = entry.map_err(PersonalityError::io(folder))?.path();
            let meta =
                fs::symlink_metadata(&path).map_err(PersonalityError::io(&path))?;
            let name = path
                .strip_prefix(top)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            if meta.is_symlink() {
                into.insert(name, "symlink".to_owned());
            } else if meta.is_dir() {
                Personality::walk(top, &path, into)?;
            } else if meta.is_file() && path.file_name().is_none_or(|n| n != STAMP) {
                let data = fs::read(&path).map_err(PersonalityError::io(&path))?;
                into.insert(name, blob_id(&data));
            }
        }
        Ok(())
    }

    fn has_commit(&self) -> bool {
        self.git(&[
            "cat-file",
            "-e",
            &format!("{}^{{commit}}", self.version.commit),
        ])
        .is_ok()
    }

    /// Brings a pinned commit into the cache; true when it fetched. The repository's own texts need none, and nor does a
    /// commit that is there. The caller holds the lock.
    fn fetch_locked(&self) -> Result<bool, PersonalityError> {
        let Some(pin) = &self.texts.pin else {
            return Ok(false);
        };
        if !self.git_dir()?.exists() {
            let cache = self.git_dir()?.to_string_lossy();
            Git::default().run(&["init", "--quiet", "--bare", &cache], None)?;
        }
        if self.has_commit() {
            return Ok(false);
        }
        self.git(&[
            "fetch",
            "--quiet",
            "--depth",
            "1",
            "--no-tags",
            &self.url(&pin.repo),
            self.version.commit.as_str(),
        ])?;
        Ok(true)
    }

    /// Whether the working set holds `path`.
    fn exported(&self, path: &str) -> Result<bool, PersonalityError> {
        Ok(self.held()?.hold(path))
    }

    /// The working set's paths.
    fn held(&self) -> Result<&Paths, PersonalityError> {
        if let Some(held) = self.held.get() {
            return Ok(held);
        }
        let held = Paths::of(&self.texts.paths)?;
        Ok(self.held.get_or_init(|| held))
    }

    /// Mode and blob id per path of the working set at the pin.
    fn tree(&self) -> Result<BTreeMap<String, (String, String)>, PersonalityError> {
        let out = self.git(&["ls-tree", "-r", "-z", self.version.commit.as_str()])?;
        Ok(Listed::of(&String::from_utf8_lossy(&out), self.held()?).0)
    }

    /// Writes the working set to a new folder, read-only and stamped, then swaps it in for the export.
    fn lay_down(&self) -> Result<(), PersonalityError> {
        self.checkout.lay(&self.export, &self.stamp()?, |folder| {
            self.write_files(folder)
        })
    }

    /// Writes each file of the working set at the pin under `folder`, read in one `git cat-file --batch`.
    fn write_files(&self, folder: &Path) -> Result<(), PersonalityError> {
        let tree = self.tree()?;
        if let Some((path, _)) =
            tree.iter().find(|(_, (mode, _))| !mode.starts_with("100"))
        {
            return Err(PersonalityError::NotAFile {
                path: path.clone(),
                short: self.version.short().to_owned(),
            });
        }
        let ids: Vec<String> = tree.values().map(|(_, id)| id.clone()).collect();
        let dir = format!("--git-dir={}", self.git_dir()?.display());
        let git = Git {
            options: &[&dir],
            ..Git::default()
        };
        let objects = git.objects(&ids)?;
        for ((path, (mode, id)), object) in tree.iter().zip(objects) {
            let Some(GitObject { data, .. }) =
                object.filter(|o| o.kind == "blob" && o.id == *id)
            else {
                return Err(PersonalityError::Git {
                    command: "cat-file --batch".to_owned(),
                    why: format!("no blob {id} for {path}"),
                });
            };
            let target = folder.join(path);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(PersonalityError::io(parent))?;
            }
            fs::write(&target, data).map_err(PersonalityError::io(&target))?;
            if mode == "100755" {
                fs::set_permissions(&target, Permissions::from_mode(0o755))
                    .map_err(PersonalityError::io(&target))?;
            }
        }
        Ok(())
    }
}

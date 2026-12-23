//! The pinned copies of the owner's personality, and the folder that serves each task's pin.
//!
//! One shallow cache per machine, in the repository's common git directory, so every worktree shares it; and one
//! read-only export per personality commit in each checkout, at `personality/<commit>/`, so agents read plain files at
//! their task's version. A checkout serves its own pin and the company commits its tasks recorded
//! (`personality/.keep`), each with its prompts at `personality/<commit>.agents/`.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::LazyLock;
use std::time::Duration;

use co_core::{Command, CommandRunner, Env, PyLines, PythonJson, Replace as _, RunError, System};
use globset::{Glob, GlobBuilder, GlobMatcher};
use indexmap::IndexMap;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use thiserror::Error;

use super::catalog::{Pin, Section};
use super::pins::PinStateError;
use crate::knowledge::KnowledgeError;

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
    LazyLock::new(|| Regex::new(r"^(?:git@github\.com:|ssh://git@github\.com/)").expect("a valid pattern"));
static SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{40}$").expect("a valid pattern"));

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
    /// `gh` comparing the pin with the personality repository's main.
    #[error("gh api compare: {0}")]
    Compare(String),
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
    #[error("{0} is not a commit of this repository; a task's pin is the company commit in its status.md")]
    NotACommit(String),
    /// A commit of this repository that is not on origin's main: a branch head no review approved.
    #[error("{0} is not on origin's main; a task's pin is a merged commit")]
    NotMerged(String),
    /// A task pin that cannot be read or serves no prompt for a role.
    #[error("{0}")]
    Pin(String),
    /// GitHub cannot say whether a task pin is on origin's main.
    #[error(transparent)]
    PinState(#[from] PinStateError),
    /// The owner's rules in the export cannot be read.
    #[error(transparent)]
    Knowledge(#[from] KnowledgeError),
}

impl PersonalityError {
    /// The error for `path`.
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> PersonalityError + '_ {
        move |source| PersonalityError::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// git's standard output with `args`, in `cwd`, fed `input`; git never waits for a credential, passphrase or host-key
/// answer nobody is there to give.
pub(crate) fn git(args: &[&str], cwd: Option<&Path>, input: Option<&[u8]>) -> Result<Vec<u8>, PersonalityError> {
    let mut env = Env::current().for_repo();
    env.0.insert(OsString::from("GIT_TERMINAL_PROMPT"), OsString::from("0"));
    env.0
        .entry(OsString::from("GIT_SSH_COMMAND"))
        .or_insert_with(|| OsString::from("ssh -o BatchMode=yes"));
    let argv = std::iter::once("git").chain(args.iter().copied()).map(str::to_owned);
    let mut command = Command::new(argv, DEADLINE).env(env);
    if let Some(cwd) = cwd {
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
        Ok(done) => Err(failed(String::from_utf8_lossy(&done.stderr).trim().to_owned())),
        Err(RunError::Timeout { .. }) => Err(failed(format!("no answer in {} s", DEADLINE.as_secs()))),
        Err(e) => Err(failed(e.to_string())),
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
        let removed = match fs::symlink_metadata(self) {
            Ok(meta) if meta.is_dir() => fs::remove_dir_all(self),
            Ok(_) => fs::remove_file(self),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
        removed.map_err(PersonalityError::io(self))
    }

    fn read_only(&self) -> Result<(), PersonalityError> {
        for entry in fs::read_dir(self).map_err(PersonalityError::io(self))? {
            let path = entry.map_err(PersonalityError::io(self))?.path();
            let meta = fs::symlink_metadata(&path).map_err(PersonalityError::io(&path))?;
            if meta.is_dir() {
                path.read_only()?;
            } else if meta.is_file() {
                fs::set_permissions(&path, Permissions::from_mode(0o444)).map_err(PersonalityError::io(&path))?;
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

/// Bytes of a SHA-1 object id inside a tree object; the company's repositories use git's default SHA-1 format.
const OID_BYTES: usize = 20;

/// One object `git cat-file --batch` printed.
pub(crate) struct Object {
    /// Its id.
    pub id: String,
    /// `blob`, `tree`, `commit` or `tag`.
    pub kind: String,
    /// Its bytes.
    pub data: Vec<u8>,
}

/// One entry of a tree object.
pub(crate) struct Entry {
    /// The file name.
    pub name: String,
    /// Its blob or tree id.
    pub id: String,
}

impl Object {
    /// The object each of `names` names (`<rev>:<path>` or an id), in order, read in one `git cat-file --batch` run
    /// with `args` before `cat-file`; none for a name git has no object for.
    pub(crate) fn batch(
        args: &[&str],
        cwd: Option<&Path>,
        names: &[String],
    ) -> Result<Vec<Option<Object>>, PersonalityError> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let input: String = names.iter().map(|name| format!("{name}\n")).collect();
        let argv: Vec<&str> = args.iter().copied().chain(["cat-file", "--batch"]).collect();
        let out = git(&argv, cwd, Some(input.as_bytes()))?;
        let cut = |name: &str, why: &str| PersonalityError::Git {
            command: "cat-file --batch".to_owned(),
            why: format!("{name}: {why}"),
        };
        let mut rest = out.as_slice();
        let mut objects = Vec::with_capacity(names.len());
        for name in names {
            let end = rest
                .iter()
                .position(|b| *b == b'\n')
                .ok_or_else(|| cut(name, "no header"))?;
            let header = String::from_utf8_lossy(&rest[..end]).into_owned();
            rest = &rest[end + 1..];
            match header.split(' ').collect::<Vec<_>>().as_slice() {
                [_, "missing" | "ambiguous"] => objects.push(None),
                [id, kind, size] => {
                    let size: usize = size.parse().map_err(|_| cut(name, &header))?;
                    let data = rest.get(..size).ok_or_else(|| cut(name, "cut short"))?.to_vec();
                    rest = rest.get(size + 1..).unwrap_or_default();
                    objects.push(Some(Object {
                        id: (*id).to_owned(),
                        kind: (*kind).to_owned(),
                        data,
                    }));
                }
                _ => return Err(cut(name, &header)),
            }
        }
        Ok(objects)
    }

    /// The entries of a tree object, in git's order; none when its bytes are not a whole tree.
    pub(crate) fn entries(&self) -> Option<Vec<Entry>> {
        if self.kind != "tree" {
            return None;
        }
        let mut rest = self.data.as_slice();
        let mut entries = Vec::new();
        while !rest.is_empty() {
            let space = rest.iter().position(|b| *b == b' ')?;
            let nul = rest.iter().position(|b| *b == 0)?;
            let name = rest.get(space + 1..nul)?;
            let id = rest.get(nul + 1..nul + 1 + OID_BYTES)?;
            entries.push(Entry {
                name: String::from_utf8_lossy(name).into_owned(),
                id: hex::encode(id),
            });
            rest = &rest[nul + 1 + OID_BYTES..];
        }
        Some(entries)
    }
}

/// A company checkout: where its exports, keep list and the machine's personality cache are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout(pub PathBuf);

/// The machine's writer lock over the cache and every checkout's exports, held until dropped.
pub struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            tracing::warn!(
                %error,
                "co_roles::roles::personality::Lock::drop: the personality lock stays until its file closes"
            );
        }
    }
}

impl Checkout {
    /// git's standard output with `args`, run in this checkout, as text.
    fn git(&self, args: &[&str]) -> Result<String, PersonalityError> {
        git(args, Some(&self.0), None).map(|out| String::from_utf8_lossy(&out).into_owned())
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
        let common = self.git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
        Ok(PathBuf::from(common.trim()).join("personality.git"))
    }

    /// One writer at a time for the machine's cache and every checkout's exports.
    pub fn lock(&self) -> Result<Lock, PersonalityError> {
        let cache = self.cache()?;
        if let Some(parent) = cache.parent() {
            fs::create_dir_all(parent).map_err(PersonalityError::io(parent))?;
        }
        let mut path = cache.into_os_string();
        path.push(".lock");
        let path = PathBuf::from(path);
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .map_err(PersonalityError::io(&path))?;
        file.lock().map_err(PersonalityError::io(&path))?;
        Ok(Lock(file))
    }

    /// The pins this checkout's tasks recorded, each with the tasks that keep it, in the list's order.
    pub fn kept(&self) -> Result<IndexMap<String, Vec<String>>, PersonalityError> {
        let path = self.folder()?.join(KEEP);
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_symlink()) {
            return Err(PersonalityError::KeepLink(path));
        }
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(IndexMap::new()),
            Err(e) => return Err(PersonalityError::io(&path)(e)),
        };
        let mut pins: IndexMap<String, Vec<String>> = IndexMap::new();
        for line in text.py_lines() {
            let (commit, task) = line.split_once(' ').unwrap_or((line, ""));
            if SHA.is_match(commit) {
                pins.entry(commit.to_owned()).or_default().push(task.to_owned());
            }
        }
        Ok(pins)
    }

    /// Records that `task` reads `commit` here from now: its lines for earlier pins go,
    /// so an earlier pin's export stays
    /// only while another task or member keeps it, and the export of `commit` until the task is released.
    pub fn keep(&self, commit: &str, task: &str) -> Result<(), PersonalityError> {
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
    pub fn keeps_only(&self, commit: &str, task: &str) -> Result<bool, PersonalityError> {
        let kept = self.kept()?;
        let mut pins = kept
            .iter()
            .filter(|(_, tasks)| tasks.iter().any(|t| t == task))
            .map(|(pin, _)| pin.as_str());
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
        exports: &BTreeSet<String>,
        prompts: &BTreeSet<String>,
    ) -> Result<Vec<String>, PersonalityError> {
        let path = self.folder()?;
        if !path.is_dir() {
            return Ok(Vec::new());
        }
        let mut wanted: BTreeSet<OsString> = exports.iter().map(OsString::from).collect();
        wanted.insert(OsString::from(KEEP));
        wanted.extend(prompts.iter().map(|c| OsString::from(format!("{c}{PROMPTS}"))));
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
    pub fn retain(&self, alive: impl Fn(&str) -> bool) -> Result<Vec<String>, PersonalityError> {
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
    fn keep_lines(&self, keep: impl Fn(&str, &str) -> bool) -> Result<Vec<String>, PersonalityError> {
        let kept = self.kept()?;
        let lines = kept
            .iter()
            .flat_map(|(commit, tasks)| tasks.iter().map(move |task| (commit, task)))
            .filter(|(commit, task)| keep(commit, task))
            .map(|(commit, task)| format!("{commit} {task}"));
        Ok(lines.collect())
    }

    /// Replaces the keep list through a temporary file, so a link there is replaced, never written through.
    fn write_keep(&self, lines: &[String]) -> Result<(), PersonalityError> {
        let path = self.folder()?;
        fs::create_dir_all(&path).map_err(PersonalityError::io(&path))?;
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let keep = path.join(KEEP);
        keep.replace_with(text.as_bytes()).map_err(PersonalityError::io(&keep))
    }
}

/// What an export's stamp holds.
#[derive(Serialize)]
struct Stamp<'p> {
    commit: &'p str,
    paths: &'p [String],
}

/// How `gh api compare` answers, the fields read.
#[derive(Deserialize)]
struct Compare {
    ahead_by: u64,
    files: Vec<Changed>,
}

/// One file a comparison changes.
#[derive(Deserialize)]
struct Changed {
    filename: String,
}

/// One personality commit: its cache objects and its export. Nothing runs git until a read needs a file the export
/// does not hold, or a sync finds the export missing.
#[derive(Debug)]
pub struct Personality {
    checkout: Checkout,
    /// The pin it serves.
    pub pin: Pin,
    cache: OnceCell<PathBuf>,
    /// Its export, `personality/<commit>/`.
    pub export: PathBuf,
    url: Option<String>,
    /// Whether a read may take the export's copy of a file; a check reads the commit alone.
    reads_export: bool,
    blobs: RefCell<HashMap<String, String>>,
    paths: OnceCell<BTreeSet<String>>,
    globs: OnceCell<Vec<GlobMatcher>>,
}

impl Personality {
    /// The personality `pin` names, served in the checkout at `root`, fetched from `url`, else from GitHub over the
    /// protocol of the checkout's origin.
    pub fn new(root: &Path, pin: Pin, url: Option<String>) -> Personality {
        Personality::of(Checkout(root.to_path_buf()), pin, OnceCell::new(), url)
    }

    fn of(checkout: Checkout, pin: Pin, cache: OnceCell<PathBuf>, url: Option<String>) -> Personality {
        Personality {
            export: checkout.0.join(EXPORT).join(&pin.commit),
            checkout,
            pin,
            cache,
            url,
            reads_export: true,
            blobs: RefCell::default(),
            paths: OnceCell::new(),
            globs: OnceCell::new(),
        }
    }

    /// The same personality at another commit.
    pub fn at(&self, commit: &str) -> Personality {
        let pin = Pin {
            commit: commit.to_owned(),
            ..self.pin.clone()
        };
        Personality::of(self.checkout.clone(), pin, self.cache.clone(), self.url.clone())
    }

    /// The same personality read from its commit alone: what a check composes the agents from, so an edited export
    /// is reported as itself and not again as every agent file that quotes it.
    pub fn committed(&self) -> Personality {
        Personality {
            reads_export: false,
            ..self.at(&self.pin.commit)
        }
    }

    /// Where the personality is fetched from: the url given, else the personality repo over the same protocol as the
    /// checkout's origin, which is known to authenticate.
    fn url(&self) -> String {
        if let Some(url) = &self.url {
            return url.clone();
        }
        let origin = self.checkout.git(&["remote", "get-url", "origin"]).unwrap_or_default();
        let repo = &self.pin.repo;
        match GITHUB_SSH.is_match(origin.trim()) {
            true => format!("git@github.com:{repo}.git"),
            false => format!("https://github.com/{repo}.git"),
        }
    }

    /// The machine's cache, found on first use.
    fn cache(&self) -> Result<&PathBuf, PersonalityError> {
        if let Some(cache) = self.cache.get() {
            return Ok(cache);
        }
        let cache = self.checkout.cache()?;
        Ok(self.cache.get_or_init(|| cache))
    }

    fn cache_git(&self, args: &[&str]) -> Result<Vec<u8>, PersonalityError> {
        let dir = format!("--git-dir={}", self.cache()?.display());
        let all: Vec<&str> = std::iter::once(dir.as_str()).chain(args.iter().copied()).collect();
        git(&all, None, None)
    }

    /// The export's copy of `path`, when the export is stamped with the pin and its working set holds the path.
    fn exported_file(&self, path: &str) -> Result<Option<PathBuf>, PersonalityError> {
        let inside = !path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
        Ok((self.reads_export && inside && self.exported(path) && self.in_sync()?).then(|| self.export.join(path)))
    }

    /// Whether the commit holds `path`.
    pub fn has(&self, path: &str) -> Result<bool, PersonalityError> {
        if let Some(file) = self.exported_file(path)? {
            return Ok(fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file()));
        }
        if self.paths.get().is_none() {
            let out = self.cache_git(&["ls-tree", "-r", "-z", "--name-only", &self.pin.commit])?;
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
        let out = self.cache_git(&["show", &format!("{}:{path}", self.pin.commit)])?;
        let text = String::from_utf8_lossy(&out).into_owned();
        self.blobs.borrow_mut().insert(path.to_owned(), text.clone());
        Ok(text)
    }

    /// The heading's text up to the next heading of the same or a higher level, or a `---` rule.
    pub fn section(&self, section: &Section) -> Result<String, PersonalityError> {
        let text = self.read(&section.file)?;
        let lines = text.py_lines();
        let Some(start) = lines.iter().position(|line| *line == section.heading) else {
            return Err(PersonalityError::NoHeading {
                file: section.file.clone(),
                short: self.pin.short().to_owned(),
                heading: section.heading.clone(),
            });
        };
        let level = section.heading.len() - section.heading.trim_start_matches('#').len();
        let ends = |line: &str| {
            let hashes = line.len() - line.trim_start_matches('#').len();
            line.trim() == "---" || (1..=level).contains(&hashes) && line[hashes..].starts_with(' ')
        };
        let end = (start + 1..lines.len())
            .find(|&i| ends(lines[i]))
            .unwrap_or(lines.len());
        Ok(format!("{}\n", lines[start..end].join("\n").trim()))
    }

    /// Commits by which the personality repo's main is ahead of the pin, and the files they change.
    pub fn behind(&self) -> Result<(u64, Vec<String>), PersonalityError> {
        let api = format!("repos/{}/compare/{}...main", self.pin.repo, self.pin.commit);
        let argv = ["gh", "api", &api].map(str::to_owned);
        let done = System::default()
            .run(&Command::new(argv, DEADLINE))
            .map_err(|e| match e {
                RunError::Timeout { .. } => PersonalityError::Compare(format!("no answer in {} s", DEADLINE.as_secs())),
                e => PersonalityError::Compare(e.to_string()),
            })?;
        if !done.succeeded() {
            return Err(PersonalityError::Compare(
                String::from_utf8_lossy(&done.stderr).trim().to_owned(),
            ));
        }
        let compare: Compare =
            serde_json::from_slice(&done.stdout).map_err(|e| PersonalityError::Compare(e.to_string()))?;
        Ok((
            compare.ahead_by,
            compare.files.into_iter().map(|f| f.filename).collect(),
        ))
    }

    /// The stamp an export at the pin holds, in the layout of Python's `json.dumps`.
    fn stamp(&self) -> Result<String, PersonalityError> {
        let stamp = Stamp {
            commit: &self.pin.commit,
            paths: &self.pin.paths,
        };
        PythonJson { ascii: true }
            .write(&stamp)
            .map(|json| json + "\n")
            .map_err(|e| PersonalityError::Pin(format!("the stamp of {}: {e}", self.pin.short())))
    }

    /// Whether the export is a folder stamped with the pin.
    fn in_sync(&self) -> Result<bool, PersonalityError> {
        if fs::symlink_metadata(&self.export).is_ok_and(|meta| meta.is_symlink()) {
            return Ok(false);
        }
        let stamp = self.stamp()?;
        Ok(fs::read_to_string(self.export.join(STAMP)).is_ok_and(|have| have == stamp))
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
        let commit = &self.pin.commit;
        if !self.in_sync()? {
            return Ok(vec![format!(
                "{EXPORT}/{commit}/ is missing or not at the pinned paths"
            )]);
        }
        let differing = self.differing()?;
        Ok(differing
            .iter()
            .map(|p| format!("{EXPORT}/{commit}/{p} differs from the pin"))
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
    fn walk(top: &Path, folder: &Path, into: &mut BTreeMap<String, String>) -> Result<(), PersonalityError> {
        let entries = match fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(PersonalityError::io(folder)(e)),
        };
        for entry in entries {
            let path = entry.map_err(PersonalityError::io(folder))?.path();
            let meta = fs::symlink_metadata(&path).map_err(PersonalityError::io(&path))?;
            let name = path.strip_prefix(top).unwrap_or(&path).to_string_lossy().into_owned();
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
        self.cache_git(&["cat-file", "-e", &format!("{}^{{commit}}", self.pin.commit)])
            .is_ok()
    }

    /// Brings the pinned commit into the cache; true when it fetched. The caller holds the lock.
    fn fetch_locked(&self) -> Result<bool, PersonalityError> {
        if !self.cache()?.exists() {
            let cache = self.cache()?.to_string_lossy();
            git(&["init", "--quiet", "--bare", &cache], None, None)?;
        }
        if self.has_commit() {
            return Ok(false);
        }
        self.cache_git(&[
            "fetch",
            "--quiet",
            "--depth",
            "1",
            "--no-tags",
            &self.url(),
            &self.pin.commit,
        ])?;
        Ok(true)
    }

    /// The working set's patterns: a glob matches a whole path, its `*` within one folder.
    fn globs(&self) -> &[GlobMatcher] {
        self.globs.get_or_init(|| {
            self.pin
                .paths
                .iter()
                .filter(|p| p.contains('*'))
                .filter_map(|p| GlobBuilder::new(p).literal_separator(true).build().ok())
                .map(|glob: Glob| glob.compile_matcher())
                .collect()
        })
    }

    /// Whether the working set holds `path`: a glob that matches it whole, or a path it is or lies under.
    fn exported(&self, path: &str) -> bool {
        self.globs().iter().any(|g| g.is_match(path))
            || self
                .pin
                .paths
                .iter()
                .filter(|p| !p.contains('*'))
                .any(|p| path == p || path.strip_prefix(p.as_str()).is_some_and(|rest| rest.starts_with('/')))
    }

    /// Mode and blob id per path of the working set at the pin.
    fn tree(&self) -> Result<BTreeMap<String, (String, String)>, PersonalityError> {
        let out = self.cache_git(&["ls-tree", "-r", "-z", &self.pin.commit])?;
        let mut tree = BTreeMap::new();
        for line in out.split(|b| *b == 0).filter(|l| !l.is_empty()) {
            let line = String::from_utf8_lossy(line);
            let Some((meta, path)) = line.split_once('\t') else {
                continue;
            };
            let fields: Vec<&str> = meta.split_whitespace().collect();
            if let [mode, _, id] = fields.as_slice()
                && self.exported(path)
            {
                tree.insert(path.to_owned(), ((*mode).to_owned(), (*id).to_owned()));
            }
        }
        Ok(tree)
    }

    /// Writes the working set to a new folder, read-only and stamped, then swaps it in for the export.
    fn lay_down(&self) -> Result<(), PersonalityError> {
        let tmp = self
            .checkout
            .0
            .join(format!(".{EXPORT}.{}.{}", self.pin.short(), process::id()));
        let old = self.checkout.0.join(format!(".{EXPORT}.old.{}", process::id()));
        tmp.delete()?;
        old.delete()?;
        let written = self.write_files(&tmp);
        if let Err(e) = written {
            tmp.delete()?;
            return Err(e);
        }
        let stamp = tmp.join(STAMP);
        fs::write(&stamp, self.stamp()?).map_err(PersonalityError::io(&stamp))?;
        tmp.read_only()?;
        let folder = self.checkout.folder()?;
        match fs::create_dir(&folder) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(PersonalityError::io(&folder)(e)),
            _ => {}
        }
        match fs::symlink_metadata(&self.export) {
            Ok(meta) if meta.is_symlink() => fs::remove_file(&self.export),
            Ok(_) => fs::rename(&self.export, &old),
            Err(_) => Ok(()),
        }
        .map_err(PersonalityError::io(&self.export))?;
        fs::rename(&tmp, &self.export).map_err(PersonalityError::io(&tmp))?;
        old.delete()
    }

    /// Writes each file of the working set at the pin under `folder`, read in one `git cat-file --batch`.
    fn write_files(&self, folder: &Path) -> Result<(), PersonalityError> {
        let tree = self.tree()?;
        if let Some((path, _)) = tree.iter().find(|(_, (mode, _))| !mode.starts_with("100")) {
            return Err(PersonalityError::NotAFile {
                path: path.clone(),
                short: self.pin.short().to_owned(),
            });
        }
        let ids: Vec<String> = tree.values().map(|(_, id)| id.clone()).collect();
        let dir = format!("--git-dir={}", self.cache()?.display());
        let objects = Object::batch(&[&dir], None, &ids)?;
        fs::create_dir_all(folder).map_err(PersonalityError::io(folder))?;
        for ((path, (mode, id)), object) in tree.iter().zip(objects) {
            let Some(Object { data, .. }) = object.filter(|o| o.kind == "blob" && o.id == *id) else {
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
                fs::set_permissions(&target, Permissions::from_mode(0o755)).map_err(PersonalityError::io(&target))?;
            }
        }
        Ok(())
    }
}

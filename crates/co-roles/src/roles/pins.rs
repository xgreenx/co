//! A task's pin: one commit of the company's checkout.
//!
//! The commit fixes everything a member's prompt holds: the owner's text through `build/roles.toml` there and the
//! company context, both inside the `.claude/agents/<role>.md` committed at it on main, which `co roles check`
//! verified before it merged. Members read those files from git through `personality/<commit>.agents/`, so every
//! member of a task reads the same bytes whatever commit its own checkout is at. A pin is a commit, so its folder is
//! written once, stamped with the personality commit it names, and served from the stamp after.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::{process, slice};

use co_core::{At, Refusal, pattern};
use co_github::{GitHubError, PinState};
use jiff::Timestamp;
use regex::Regex;
use serde::Deserialize;
use thiserror::Error;

use super::catalog::Catalog;
use super::compose::AGENTS;
use super::personality::{Checkout, EXPORT, Object, PROMPTS, PersonalityError, STAMP, Tree, blob_id, git};

/// Starts each commit in [`LOG`]'s output.
const ENTRY: char = '\u{1}';
/// Ends each of a commit's fields there.
const FIELD: char = '\u{2}';
/// `git log`'s format: a commit's time in seconds, subject and body, then the files it changed.
const LOG: &str = "--format=%x01%ct%x02%s%x02%b%x02";

/// `browser: close the tabs of an ended session (#1232)`
static SQUASH: LazyLock<Regex> = pattern!(r"^(?P<title>.+) \(#(?P<number>[0-9]+)\)$");
/// `Merge pull request #546 from ada/shop`
static MERGE: LazyLock<Regex> = pattern!(r"^Merge pull request #(?P<number>[0-9]+) from ");
static SHA: LazyLock<Regex> = pattern!(r"^[0-9a-f]{40}$");

/// Whether a company commit is on origin's main, asked of GitHub's checkout only for a pin not served yet.
pub type PinStates<'p> = &'p dyn Fn(&Path, &str) -> Result<PinState, PinStateError>;

/// Why GitHub's checkout cannot say whether a pin is on origin's main.
#[derive(Debug, Error)]
pub enum PinStateError {
    /// No GitHub client to ask.
    #[error("{0}")]
    NoClient(Refusal),
    /// The client's read failed.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
}

/// `build/roles.toml` at the pin, the field read.
#[derive(Deserialize)]
struct Roles {
    personality: Personality,
}

/// The personality pin `build/roles.toml` names.
#[derive(Deserialize)]
struct Personality {
    commit: String,
}

/// What a pin commits for its prompts folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    /// The blob id of each `.claude/agents/*.md`, by file name.
    pub prompts: BTreeMap<String, String>,
    /// The personality commit `build/roles.toml` pins.
    pub personality: String,
}

/// What changed a prompt on main.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// When.
    pub at: At,
    /// What the change does: its pull request's title where it came with one.
    pub subject: String,
    /// The number of the pull request it came with.
    pub number: Option<u64>,
}

impl Change {
    /// The change a commit with this subject and body made. GitHub ends a squash's subject with the pull request's
    /// number; a merge's names it, and the title starts the body.
    fn of(at: At, subject: &str, body: &str) -> Change {
        let (found, title) = match (SQUASH.captures(subject), MERGE.captures(subject)) {
            (Some(squash), _) => (squash.name("number"), squash.name("title").map(|title| title.as_str())),
            (None, Some(merge)) => (merge.name("number"), body.lines().next()),
            (None, None) => (None, None),
        };
        Change {
            at,
            subject: title.unwrap_or(subject).to_owned(),
            number: found.and_then(|number| number.as_str().parse().ok()),
        }
    }
}

/// A task's pin in a checkout: the company commit and the folder that serves its prompts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskPin {
    root: PathBuf,
    /// The company commit.
    pub commit: String,
    /// `personality/<commit>.agents/`.
    pub prompts: PathBuf,
}

impl TaskPin {
    /// The pin `commit` in the checkout at `root`, unchecked: one the keep list or a test names.
    pub fn new(root: &Path, commit: &str) -> TaskPin {
        TaskPin {
            root: root.to_path_buf(),
            commit: commit.to_owned(),
            prompts: root.join(EXPORT).join(format!("{commit}{PROMPTS}")),
        }
    }

    /// The pin of a company commit on origin's main, fetched when this clone does not have it yet. Only main's
    /// commits passed review, so a branch head, even one in this clone, is refused.
    pub fn resolve(root: &Path, commit: &str, pin_state: PinStates<'_>) -> Result<TaskPin, PersonalityError> {
        if !SHA.is_match(commit) {
            return Err(PersonalityError::Pin(format!(
                "a pin is a full 40-character company commit, not {commit:?}"
            )));
        }
        match pin_state(root, commit) {
            Ok(PinState::Merged) => Ok(TaskPin::new(root, commit)),
            Ok(PinState::Unknown) => Err(PersonalityError::NotACommit(commit.to_owned())),
            Ok(PinState::Unmerged) => Err(PersonalityError::NotMerged(commit.to_owned())),
            Err(e) => Err(e.into()),
        }
    }

    /// The commit's first seven characters.
    pub fn short(&self) -> &str {
        self.commit.get(..7).unwrap_or(&self.commit)
    }

    /// The text of `path` at the pin.
    fn show(&self, path: &str) -> Result<String, PersonalityError> {
        let out = git(&["show", &format!("{}:{path}", self.commit)], Some(&self.root), None)?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// Why a file the pin should hold cannot be read there.
    fn missing(&self, path: &str) -> PersonalityError {
        PersonalityError::Pin(format!("{path} is missing at {}", self.short()))
    }

    /// The pin holds no role prompts.
    fn no_agents(&self) -> PersonalityError {
        PersonalityError::Pin(format!(
            "{AGENTS} is missing at {}: `co roles gen` writes it, and it belongs in a commit on main",
            self.short()
        ))
    }

    /// The personality commit `build/roles.toml` pins at this commit.
    pub fn personality(&self) -> Result<String, PersonalityError> {
        self.personality_in(&self.show("build/roles.toml")?)
    }

    /// The personality commit a `build/roles.toml` of this pin names.
    fn personality_in(&self, text: &str) -> Result<String, PersonalityError> {
        let roles: Roles = toml::from_str(text)
            .map_err(|e| PersonalityError::Pin(format!("build/roles.toml at {}: {e}", self.short())))?;
        Ok(roles.personality.commit)
    }

    /// The blob id of each role prompt in the pin's `.claude/agents` tree, by file name.
    fn prompt_ids(&self, tree: Option<Object>) -> Result<BTreeMap<String, String>, PersonalityError> {
        let entries = tree.and_then(|tree| tree.entries()).ok_or_else(|| self.no_agents())?;
        Ok(entries
            .into_iter()
            .filter(|entry| entry.name.ends_with(".md"))
            .map(|entry| (entry.name, entry.id))
            .collect())
    }

    /// What each of `pins` commits, read in one `git cat-file --batch` in `root` whatever their number: each pin's
    /// `.claude/agents` tree and `build/roles.toml`. A pin that lacks either gets its own error.
    pub fn committed(
        root: &Path,
        pins: &[TaskPin],
    ) -> Result<Vec<Result<Committed, PersonalityError>>, PersonalityError> {
        let names: Vec<String> = pins
            .iter()
            .flat_map(|pin| {
                [
                    format!("{}:{AGENTS}", pin.commit),
                    format!("{}:build/roles.toml", pin.commit),
                ]
            })
            .collect();
        let mut objects = Object::batch(&[], Some(root), &names)?.into_iter();
        Ok(pins
            .iter()
            .map(|pin| {
                let (tree, toml) = (objects.next().flatten(), objects.next().flatten());
                let prompts = pin.prompt_ids(tree)?;
                let toml = toml
                    .filter(|toml| toml.kind == "blob")
                    .ok_or_else(|| pin.missing("build/roles.toml"))?;
                let personality = pin.personality_in(&String::from_utf8_lossy(&toml.data))?;
                Ok(Committed { prompts, personality })
            })
            .collect())
    }

    /// What this pin commits, in one git process.
    fn committed_here(&self) -> Result<Committed, PersonalityError> {
        TaskPin::committed(&self.root, slice::from_ref(self))?
            .into_iter()
            .next()
            .unwrap_or_else(|| Err(self.no_agents()))
    }

    /// Each role prompt committed at the pin, by file name, read in two git processes.
    pub fn roles(&self) -> Result<BTreeMap<String, String>, PersonalityError> {
        let tree = Object::batch(&[], Some(&self.root), &[format!("{}:{AGENTS}", self.commit)])?;
        let ids = self.prompt_ids(tree.into_iter().next().flatten())?;
        let blobs = Object::batch(&[], Some(&self.root), &ids.values().cloned().collect::<Vec<_>>())?;
        ids.into_iter()
            .zip(blobs)
            .map(|((name, _), blob)| {
                let blob = blob
                    .filter(|blob| blob.kind == "blob")
                    .ok_or_else(|| self.missing(&format!("{AGENTS}/{name}")))?;
                Ok((name, String::from_utf8_lossy(&blob.data).into_owned()))
            })
            .collect()
    }

    /// The catalog of roles committed at the pin.
    pub fn catalog(&self) -> Result<Catalog, PersonalityError> {
        let (roles, org) = (self.show("build/roles.toml")?, self.show("docs/org.md")?);
        Catalog::of(&roles, &org).map_err(|e| PersonalityError::Pin(format!("the roles at {}: {e}", self.short())))
    }

    /// The last change of each role prompt on the pin's first-parent history, by file name, read in one git process.
    pub fn changes(&self) -> Result<BTreeMap<String, Change>, PersonalityError> {
        let out = git(
            &[
                "log",
                "--first-parent",
                "-m",
                "--name-only",
                LOG,
                &self.commit,
                "--",
                AGENTS,
            ],
            Some(&self.root),
            None,
        )?;
        let unread = |entry: &str| PersonalityError::Git {
            command: "log".to_owned(),
            why: format!("{:?} is no commit", entry.lines().next().unwrap_or_default()),
        };
        let mut changes = BTreeMap::new();
        for entry in String::from_utf8_lossy(&out).split(ENTRY).skip(1) {
            let [at, subject, body, files] = entry.splitn(4, FIELD).collect::<Vec<_>>()[..] else {
                return Err(unread(entry));
            };
            let at = at.parse().ok().and_then(|at| Timestamp::from_second(at).ok());
            let at = at.ok_or_else(|| unread(entry))?;
            let change = Change::of(at.into(), subject, body);
            let folder = files
                .lines()
                .filter_map(|file| file.strip_prefix(AGENTS)?.strip_prefix('/'));
            for file in folder {
                changes.entry(file.to_owned()).or_insert_with(|| change.clone());
            }
        }
        Ok(changes)
    }

    /// Refuses a brief for a role the pin has no prompt for, before anyone is started.
    pub fn require(&self, keys: &[&str]) -> Result<(), PersonalityError> {
        let tree = Object::batch(&[], Some(&self.root), &[format!("{}:{AGENTS}", self.commit)])?;
        let roles = self.prompt_ids(tree.into_iter().next().flatten())?;
        let missing: Vec<String> = keys
            .iter()
            .filter(|key| !roles.contains_key(&format!("{key}.md")))
            .map(|key| format!("{AGENTS}/{key}.md"))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        Err(PersonalityError::Pin(format!(
            "the task's pin {} has no {}, so this role cannot load there; brief a role it has, or start a task on a \
             newer pin",
            self.short(),
            missing.join(", ")
        )))
    }

    /// The personality commit the prompts folder is stamped with, when it is a folder written whole: none for one
    /// never written, a link, or one an older co wrote without a stamp.
    pub fn served(&self) -> Option<String> {
        if !fs::symlink_metadata(&self.prompts).is_ok_and(|meta| meta.is_dir()) {
            return None;
        }
        let stamp = fs::read_to_string(self.prompts.join(STAMP)).ok()?;
        let commit = stamp.strip_suffix('\n')?;
        SHA.is_match(commit).then(|| commit.to_owned())
    }

    /// Whether the prompts folder is a folder: written, stamped or not.
    pub fn written(&self) -> bool {
        fs::symlink_metadata(&self.prompts).is_ok_and(|meta| meta.is_dir())
    }

    /// Stamps a folder an older co wrote whole with the personality commit the pin names.
    pub fn stamp(&self, personality: &str) -> Result<(), PersonalityError> {
        let stamp = self.prompts.join(STAMP);
        stamp.delete()?;
        fs::write(&stamp, format!("{personality}\n")).map_err(PersonalityError::io(&stamp))?;
        self.prompts.read_only()
    }

    /// Writes the pin's role prompts, stamped with `personality`, to a new folder, then swaps it in for
    /// `personality/<commit>.agents/`: a reader sees the whole folder or none, never a link's target.
    pub fn write(&self, personality: &str) -> Result<(), PersonalityError> {
        let want = self.roles()?;
        let checkout = Checkout(self.root.clone());
        let folder = checkout.folder()?;
        let lock = checkout.lock()?;
        let tmp = self
            .root
            .join(format!(".{EXPORT}.{}{PROMPTS}.{}", self.commit, process::id()));
        let old = self.root.join(format!(".{EXPORT}.old{PROMPTS}.{}", process::id()));
        tmp.delete()?;
        old.delete()?;
        fs::create_dir_all(&tmp).map_err(PersonalityError::io(&tmp))?;
        let written = want
            .iter()
            .map(|(name, text)| (tmp.join(name), text.clone()))
            .chain(std::iter::once((tmp.join(STAMP), format!("{personality}\n"))))
            .try_for_each(|(path, text)| fs::write(&path, text).map_err(PersonalityError::io(&path)));
        if let Err(e) = written {
            tmp.delete()?;
            return Err(e);
        }
        tmp.read_only()?;
        fs::create_dir_all(&folder).map_err(PersonalityError::io(&folder))?;
        match fs::symlink_metadata(&self.prompts) {
            Ok(meta) if meta.is_dir() => fs::rename(&self.prompts, &old),
            Ok(_) => fs::remove_file(&self.prompts),
            Err(_) => Ok(()),
        }
        .map_err(PersonalityError::io(&self.prompts))?;
        fs::rename(&tmp, &self.prompts).map_err(PersonalityError::io(&tmp))?;
        let cleared = old.delete();
        drop(lock);
        cleared
    }

    /// Prompts that are missing, extra or different from the files committed at the pin.
    pub fn drift(&self) -> Result<Vec<String>, PersonalityError> {
        self.drift_from(&self.committed_here()?)
    }

    /// Prompts that are missing, extra or different from `committed`, what [`TaskPin::committed`] read for this pin.
    pub fn drift_from(&self, committed: &Committed) -> Result<Vec<String>, PersonalityError> {
        let at = format!("{EXPORT}/{}{PROMPTS}", self.commit);
        if !fs::symlink_metadata(&self.prompts).is_ok_and(|meta| meta.is_dir()) {
            return Ok(vec![format!("{at}/ is missing or not a folder")]);
        }
        let want = &committed.prompts;
        let mut entries: Vec<(String, bool)> = Vec::new();
        for entry in fs::read_dir(&self.prompts).map_err(PersonalityError::io(&self.prompts))? {
            let entry = entry.map_err(PersonalityError::io(&self.prompts))?;
            let plain = entry.file_type().is_ok_and(|kind| kind.is_file());
            entries.push((entry.file_name().to_string_lossy().into_owned(), plain));
        }
        entries.sort();
        let stray = entries
            .iter()
            .filter(|(name, plain)| !plain || (name != STAMP && !want.contains_key(name)))
            .map(|(name, _)| format!("{at}/{name} is not a role prompt at {}", self.short()));
        let differing = want.iter().filter_map(|(name, id)| {
            let target = self.prompts.join(name);
            let plain = fs::symlink_metadata(&target).is_ok_and(|meta| meta.is_file());
            let same = plain && fs::read(&target).is_ok_and(|data| blob_id(&data) == *id);
            (!same).then(|| format!("{at}/{name} is missing or differs from {}", self.short()))
        });
        let personality = &committed.personality;
        let stamped = (self.served().as_ref() != Some(personality)).then(|| {
            format!(
                "{at}/{STAMP} does not name {}, the personality of {}",
                personality,
                self.short()
            )
        });
        Ok(stray.chain(differing).chain(stamped).collect())
    }
}

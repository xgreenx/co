//! A task's pin: one commit of the company's checkout.
//!
//! The commit fixes everything a member's prompt holds: the owner's text through `build/roles.toml` there and the
//! company context, both inside the `.claude/agents/<role>.md` committed at it on main, which `co roles check`
//! verified before it merged. Members read those files from git through `personality/<commit>.agents/`, so every
//! member of a task reads the same bytes whatever commit its own checkout is at. A pin is a commit, so its folder is
//! written once, stamped with the personality commit it names, and served from the stamp after.

use std::{
    collections::BTreeMap,
    fs,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::LazyLock,
};

use co_core::{
    At,
    Refusal,
    Sha,
    ShortSha as _,
    pattern,
};
use co_github::{
    GitHubError,
    GitObject,
    PinState,
};
use jiff::Timestamp;
use regex::Regex;
use serde::Deserialize;
use thiserror::Error;

use super::{
    catalog::{
        Catalog,
        Texts,
    },
    compose::AGENTS,
    personality::{
        Checkout,
        EXPORT,
        Git,
        PROMPTS,
        PersonalityError,
        STAMP,
        Tree,
        Version,
        blob_id,
    },
};

/// `roles.toml` and `docs/org.md` as a commit names them.
const ROLES: &str = "build/roles.toml";
const ORG: &str = "docs/org.md";
/// Starts each commit in [`LOG`]'s output.
const ENTRY: char = '\u{1}';
/// Ends each of a commit's fields there.
const FIELD: char = '\u{2}';
/// `git log`'s format: a commit's time in seconds, subject and body, then the files it changed.
const LOG: &str = "--format=%x01%ct%x02%s%x02%b%x02";

/// `browser: close the tabs of an ended session (#1232)`
static SQUASH: LazyLock<Regex> = pattern!(r"^(?P<title>.+) \(#(?P<number>[0-9]+)\)$");
/// `Merge pull request #546 from ada/shop`
static MERGE: LazyLock<Regex> =
    pattern!(r"^Merge pull request #(?P<number>[0-9]+) from ");

/// Whether a company commit is on origin's main, asked of GitHub's checkout only for a pin not served yet.
pub type PinStates<'p> = &'p dyn Fn(&Path, &Sha) -> Result<PinState, PinStateError>;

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
    personality: Texts,
}

/// What a pin commits for its prompts folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    /// The blob id of each `.claude/agents/*.md`, by file name.
    pub prompts: BTreeMap<String, String>,
    /// The version of the texts that `build/roles.toml` names.
    pub personality: Version,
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

/// A commit as [`LOG`] prints it.
struct Logged<'e> {
    at: At,
    subject: &'e str,
    body: &'e str,
    /// The files it changed, a line each.
    files: &'e str,
}

impl<'e> Logged<'e> {
    /// The commit `entry` prints; none for a text that is none.
    fn of(entry: &'e str) -> Option<Logged<'e>> {
        let mut fields = entry.splitn(4, FIELD);
        let at = Timestamp::from_second(fields.next()?.parse().ok()?).ok()?;
        Some(Logged {
            at: at.into(),
            subject: fields.next()?,
            body: fields.next()?,
            files: fields.next()?,
        })
    }
}

impl From<&Logged<'_>> for Change {
    /// The change the commit made. GitHub ends a squash's subject with the pull request's number; a merge's names it,
    /// and the title starts the body.
    fn from(commit: &Logged<'_>) -> Change {
        let Logged { subject, body, .. } = *commit;
        let (found, title) = match (SQUASH.captures(subject), MERGE.captures(subject)) {
            (Some(squash), _) => (
                squash.name("number"),
                squash.name("title").map(|title| title.as_str()),
            ),
            (None, Some(merge)) => (merge.name("number"), body.lines().next()),
            (None, None) => (None, None),
        };
        Change {
            at: commit.at,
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
    pub commit: Sha,
    /// `personality/<commit>.agents/`.
    pub prompts: PathBuf,
}

impl TaskPin {
    /// The pin `commit` in the checkout at `root`, unchecked: one the keep list or a test names.
    pub fn new(root: &Path, commit: &Sha) -> TaskPin {
        TaskPin {
            root: root.to_path_buf(),
            commit: commit.clone(),
            prompts: root.join(EXPORT).join(format!("{commit}{PROMPTS}")),
        }
    }

    /// The pin of a company commit on origin's main, fetched when this clone does not have it yet. Only main's
    /// commits passed review, so a branch head, even one in this clone, is refused.
    pub fn resolve(
        root: &Path,
        commit: &Sha,
        pin_state: PinStates<'_>,
    ) -> Result<TaskPin, PersonalityError> {
        match pin_state(root, commit) {
            Ok(PinState::Merged) => Ok(TaskPin::new(root, commit)),
            Ok(PinState::Unknown) => Err(PersonalityError::NotACommit(commit.clone())),
            Ok(PinState::Unmerged) => Err(PersonalityError::NotMerged(commit.clone())),
            Err(e) => Err(e.into()),
        }
    }

    /// The commit's first seven characters.
    pub fn short(&self) -> &str {
        self.commit.short_sha()
    }

    /// git in the pin's repository.
    fn git(&self) -> Git<'_> {
        Git {
            cwd: Some(&self.root),
            ..Git::default()
        }
    }

    /// The text of `path` at the pin.
    fn show(&self, path: &str) -> Result<String, PersonalityError> {
        let out = self
            .git()
            .run(&["show", &format!("{}:{path}", self.commit)], None)?;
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

    /// The version of the texts that `build/roles.toml` names at this commit.
    pub fn personality(&self) -> Result<Version, PersonalityError> {
        self.version(&self.texts()?)
    }

    /// The texts that `build/roles.toml` names at this commit.
    pub(crate) fn texts(&self) -> Result<Texts, PersonalityError> {
        self.texts_in(&self.show(ROLES)?)
    }

    /// The texts a `build/roles.toml` of this pin names.
    fn texts_in(&self, text: &str) -> Result<Texts, PersonalityError> {
        let roles: Roles = toml::from_str(text).map_err(|e| {
            PersonalityError::Pin(format!("{ROLES} at {}: {e}", self.short()))
        })?;
        Ok(roles.personality)
    }

    /// The version of `texts` at this commit: the repository's own are those of the company commit.
    fn version(&self, texts: &Texts) -> Result<Version, PersonalityError> {
        match &texts.pin {
            Some(pin) => Ok(Version::pinned(pin.commit.clone())),
            None => Checkout(self.root.clone()).version(texts, self.commit.clone()),
        }
    }

    /// The blob id of each role prompt in the pin's `.claude/agents` tree, by file name.
    fn prompt_ids(
        &self,
        tree: Option<GitObject>,
    ) -> Result<BTreeMap<String, String>, PersonalityError> {
        let entries = tree
            .and_then(|tree| tree.entries())
            .ok_or_else(|| self.no_agents())?;
        Ok(entries
            .into_iter()
            .filter(|entry| entry.name.ends_with(".md"))
            .map(|entry| (entry.name, entry.id))
            .collect())
    }

    /// What each of `pins` commits, read in one `git cat-file --batch` in `root` whatever their number: each pin's
    /// `.claude/agents` tree and `build/roles.toml`. One whose texts are the repository's own has them listed too. A pin
    /// that lacks either gets its own error.
    pub fn committed(
        root: &Path,
        pins: &[TaskPin],
    ) -> Result<Vec<Result<Committed, PersonalityError>>, PersonalityError> {
        let names: Vec<String> = pins
            .iter()
            .flat_map(|pin| {
                [
                    format!("{}:{AGENTS}", pin.commit),
                    format!("{}:{ROLES}", pin.commit),
                ]
            })
            .collect();
        let git = Git {
            cwd: Some(root),
            ..Git::default()
        };
        let mut objects = git.objects(&names)?.into_iter();
        Ok(pins
            .iter()
            .map(|pin| {
                let (tree, toml) = (objects.next().flatten(), objects.next().flatten());
                let prompts = pin.prompt_ids(tree)?;
                let toml = toml
                    .filter(|toml| toml.kind == "blob")
                    .ok_or_else(|| pin.missing(ROLES))?;
                let texts = pin.texts_in(&String::from_utf8_lossy(&toml.data))?;
                let personality = pin.version(&texts)?;
                Ok(Committed {
                    prompts,
                    personality,
                })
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
        let tree = self.git().objects(&[format!("{}:{AGENTS}", self.commit)])?;
        let ids = self.prompt_ids(tree.into_iter().next().flatten())?;
        let blobs = self
            .git()
            .objects(&ids.values().cloned().collect::<Vec<_>>())?;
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
        let (roles, org) = (self.show(ROLES)?, self.show(ORG)?);
        Catalog::of(&roles, &org).map_err(|e| {
            PersonalityError::Pin(format!("the roles at {}: {e}", self.short()))
        })
    }

    /// The last change of each role prompt on the pin's first-parent history, by file name, read in one git process.
    pub fn changes(&self) -> Result<BTreeMap<String, Change>, PersonalityError> {
        let out = self.git().run(
            &[
                "log",
                "--first-parent",
                "-m",
                "--name-only",
                "-z",
                LOG,
                self.commit.as_str(),
                "--",
                AGENTS,
            ],
            None,
        )?;
        let unread = |entry: &str| PersonalityError::Git {
            command: "log".to_owned(),
            why: format!(
                "{:?} is no commit",
                entry.lines().next().unwrap_or_default()
            ),
        };
        let mut changes = BTreeMap::new();
        for entry in String::from_utf8_lossy(&out).split(ENTRY).skip(1) {
            let commit = Logged::of(entry).ok_or_else(|| unread(entry))?;
            let change = Change::from(&commit);
            let folder = commit
                .files
                .split('\0')
                .map(|file| file.strip_prefix('\n').unwrap_or(file))
                .filter_map(|file| file.strip_prefix(AGENTS)?.strip_prefix('/'));
            for file in folder {
                changes
                    .entry(file.to_owned())
                    .or_insert_with(|| change.clone());
            }
        }
        Ok(changes)
    }

    /// Refuses a brief for a role the pin has no prompt for, before anyone is started.
    pub fn require(&self, keys: &[&str]) -> Result<(), PersonalityError> {
        let tree = self.git().objects(&[format!("{}:{AGENTS}", self.commit)])?;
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

    /// The version of the texts the prompts folder is stamped with, when it is a folder written whole: none for one
    /// never written, a link, or one an older co wrote without a stamp.
    pub fn served(&self) -> Option<Version> {
        if !fs::symlink_metadata(&self.prompts).is_ok_and(|meta| meta.is_dir()) {
            return None;
        }
        let stamp = fs::read_to_string(self.prompts.join(STAMP)).ok()?;
        Version::stamped(stamp.strip_suffix('\n')?)
    }

    /// Whether the prompts folder is a folder: written, stamped or not.
    pub fn written(&self) -> bool {
        fs::symlink_metadata(&self.prompts).is_ok_and(|meta| meta.is_dir())
    }

    /// The prompt of the role `key`, once the folder is written.
    pub fn card(&self, key: &str) -> PathBuf {
        self.prompts.join(format!("{key}.md"))
    }

    /// That the prompts folder, once written, holds no prompt for the role `key`; none where it does.
    pub fn lacks(&self, key: &str) -> Option<String> {
        (self.written() && !self.card(key).is_file()).then(|| {
            format!(
                "task pin {} has no {AGENTS}/{key}.md, so this role cannot load there; ask who named the pin for a newer one",
                self.short()
            )
        })
    }

    /// Stamps a folder an older co wrote whole with the version of the texts the pin names.
    pub fn stamp(&self, personality: &Version) -> Result<(), PersonalityError> {
        let stamp = self.prompts.join(STAMP);
        stamp.delete()?;
        fs::write(&stamp, personality.stamp()).map_err(PersonalityError::io(&stamp))?;
        self.prompts.read_only()
    }

    /// Writes the pin's role prompts, stamped with `personality`, to a new folder, then swaps it in for
    /// `personality/<commit>.agents/`: a reader sees the whole folder or none, never a link's target.
    pub fn write(&self, personality: &Version) -> Result<(), PersonalityError> {
        let want = self.roles()?;
        let checkout = Checkout(self.root.clone());
        let lock = checkout.lock()?;
        let laid = checkout.lay(&self.prompts, &personality.stamp(), |folder| {
            want.iter().try_for_each(|(name, text)| {
                let path = folder.join(name);
                fs::write(&path, text).map_err(PersonalityError::io(&path))
            })
        });
        drop(lock);
        laid
    }

    /// Prompts that are missing, extra or different from the files committed at the pin.
    pub fn drift(&self) -> Result<Vec<String>, PersonalityError> {
        self.drift_from(&self.committed_here()?)
    }

    /// Prompts that are missing, extra or different from `committed`, what [`TaskPin::committed`] read for this pin.
    pub fn drift_from(
        &self,
        committed: &Committed,
    ) -> Result<Vec<String>, PersonalityError> {
        let at = format!("{EXPORT}/{}{PROMPTS}", self.commit);
        if !fs::symlink_metadata(&self.prompts).is_ok_and(|meta| meta.is_dir()) {
            return Ok(vec![format!("{at}/ is missing or not a folder")]);
        }
        let want = &committed.prompts;
        let mut entries: Vec<(String, bool)> = Vec::new();
        for entry in
            fs::read_dir(&self.prompts).map_err(PersonalityError::io(&self.prompts))?
        {
            let entry = entry.map_err(PersonalityError::io(&self.prompts))?;
            let plain = entry.file_type().is_ok_and(|kind| kind.is_file());
            entries.push((entry.file_name().to_string_lossy().into_owned(), plain));
        }
        entries.sort();
        let stray = entries
            .iter()
            .filter(|(name, plain)| !plain || (name != STAMP && !want.contains_key(name)))
            .map(|(name, _)| {
                format!("{at}/{name} is not a role prompt at {}", self.short())
            });
        let differing = want.iter().filter_map(|(name, id)| {
            let target = self.prompts.join(name);
            let plain = fs::symlink_metadata(&target).is_ok_and(|meta| meta.is_file());
            let same = plain && fs::read(&target).is_ok_and(|data| blob_id(&data) == *id);
            (!same).then(|| {
                format!("{at}/{name} is missing or differs from {}", self.short())
            })
        });
        let personality = &committed.personality;
        let stamped = (self.served().as_ref() != Some(personality)).then(|| {
            format!(
                "{at}/{STAMP} does not name {}, the personality of {}",
                personality.name,
                self.short()
            )
        });
        Ok(stray.chain(differing).chain(stamped).collect())
    }
}

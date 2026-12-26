//! A write as data: a command decides it from what it reads, and the daemon lands it where that still stands.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    Body,
    Event,
    FileStamp,
    MANAGER,
    TEAM_LEAD,
    WATCHER,
    daemon::Route,
};
use co_sys::PlainFolder;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::{
    CURRENT,
    Store,
    StoreError,
    Write,
};
use crate::{
    roster::Roster,
    task::{
        Task,
        TaskFile,
        Tasks as _,
    },
};

/// `store.write`: the daemon lands the caller's write.
pub struct WriteRoute;

impl Route for WriteRoute {
    const NAME: &'static str = "store.write";
    type Ask = Handed;
    type Answer = Wrote;
    const WRITES: bool = true;
}

/// A write that was decided outside the store lock.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handed {
    /// How each file and folder that it was decided from stood right before it was read; none for a missing one.
    pub read: BTreeMap<String, Option<FileStamp>>,
    /// What it adds to the end of each file, in the order it first added to it.
    pub added: Vec<(String, String)>,
    /// Each hand file written whole, which stands in `read` too.
    pub replaced: Vec<(String, String)>,
    /// What each part of it did, for its commit's subject.
    pub kinds: Vec<String>,
}

/// What became of a write that was handed in. Only `Landed` wrote anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wrote {
    /// It is in the store.
    Landed,
    /// A file or a folder that it was decided from is another since: it has to be decided again.
    Stale(String),
    /// The daemon takes no such file or line yet.
    Untaken(String),
    /// It may not be written by this member.
    Refused(String),
    /// It may be in the store: git failed, and does not tell.
    MayStand(String),
}

/// What hands a write to the daemon.
pub trait Hands: Send + Sync {
    /// What the daemon did with `handed`.
    fn hand(&self, handed: &Handed) -> Result<Wrote, Unhanded>;
}

/// Why a write got no answer.
#[derive(Debug, Error)]
pub enum Unhanded {
    /// No daemon took it, so nothing is written.
    #[error("no daemon takes writes")]
    NotTaken,
    /// The daemon may have landed it.
    #[error("{0}")]
    MayStand(String),
}

/// The member that hands a write in.
#[derive(Clone, Copy, Debug)]
pub struct By<'m> {
    /// Its id on the roster.
    pub member: &'m str,
    /// The session it asks in.
    pub session: &'m str,
}

/// Why the daemon does not land a write.
#[derive(Debug, Error)]
pub enum Unlanded {
    /// What it answers its caller.
    #[error("the write is not taken: {0:?}")]
    Answered(Wrote),
    /// The store.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Who may hand in a kind of event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hand {
    /// Any member.
    Member,
    /// The task's team lead and its manager.
    Lead,
    /// Its manager.
    Manager,
    /// Nobody: the daemon writes it by itself, or no command hands it in yet.
    Nobody,
}

impl Hand {
    fn of(body: &Body) -> Hand {
        match body {
            Body::Verdict(_)
            | Body::Message(_)
            | Body::PrLinked(_)
            | Body::PrRow(_)
            | Body::PrRowLeft(_)
            | Body::PrMends(_)
            | Body::PrOutside(_)
            | Body::Taken(_)
            | Body::Left(_)
            | Body::Finished(_)
            | Body::StepTaken(_)
            | Body::Learned(_)
            | Body::LearnedOwed(_)
            | Body::ReviewsJudged(_)
            | Body::LastRows(_)
            | Body::PieceNamed(_)
            | Body::NewsNamed(_)
            | Body::FeatureSaid(_)
            | Body::Told(_) => Hand::Member,
            Body::PrTagged(_)
            | Body::PrUntagged(_)
            | Body::PlanSplit(_)
            | Body::Titled(_)
            | Body::Needed(_) => Hand::Lead,
            Body::Assigned(_)
            | Body::Unassigned(_)
            | Body::Pinned(_)
            | Body::Standing(_)
            | Body::ReposAdded(_)
            | Body::ReposRemoved(_) => Hand::Manager,
            Body::Created(_)
            | Body::Joined(_)
            | Body::Routed(_)
            | Body::PrSettled(_)
            | Body::Published(_)
            | Body::RunOver(_)
            | Body::PrHeld(_)
            | Body::Blocker(_)
            | Body::Resolved(_)
            | Body::Granted(_)
            | Body::Dispatched(_)
            | Body::Merged(_)
            | Body::RunGranted(_)
            | Body::Ran(_)
            | Body::WindowGranted(_)
            | Body::DispatchStarted(_)
            | Body::Deployed(_)
            | Body::ActGranted(_)
            | Body::Moved(_)
            | Body::Paused(_)
            | Body::Resumed(_)
            | Body::Unplaced(_)
            | Body::RowMoved(_)
            | Body::RowCancelled(_)
            | Body::MergesWithoutOwner(_)
            | Body::Released(_)
            | Body::KeptBack(_)
            | Body::Chatted(_) => Hand::Nobody,
        }
    }

    /// Whether who holds `role` may; none for somebody without one.
    fn holds(self, role: Option<&str>) -> bool {
        match self {
            Hand::Member => role.is_some(),
            Hand::Lead => matches!(role, Some(TEAM_LEAD | MANAGER)),
            Hand::Manager => role == Some(MANAGER),
            Hand::Nobody => false,
        }
    }
}

/// The part of a task's folder that a path names.
enum Part<'p> {
    /// Its log.
    Log,
    /// A log whose lines name their writer's session.
    Signed,
    /// The thread of a pull request.
    Thread,
    /// A file that members also edit by hand.
    Hand(&'p str),
}

impl Part<'_> {
    /// The task that `path` lies in, and which part of it `path` is; none for what no command hands in. A path is the
    /// names of folders and a file, each of ASCII letters, digits, `.`, `_` and `-`, none of which begins with a dot.
    fn of(path: &str) -> Option<(&str, Part<'_>)> {
        let plain = |name: &str| {
            let first = name.bytes().next();
            first.is_some_and(|byte| byte != b'.')
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        };
        if !path.split('/').all(plain) {
            return None;
        }
        let (task, file) = path.split_once('/')?;
        if !Task::is_id(task) {
            return None;
        }
        let part = match file.split_once('/') {
            Some(("threads", name)) if !name.contains('/') => Part::Thread,
            Some(("answers", name)) if !name.contains('/') => Part::Signed,
            Some(_) => return None,
            None if file == CURRENT => Part::Log,
            None if [TaskFile::Answers.name(), TaskFile::Steps.name()]
                .contains(&file) =>
            {
                Part::Signed
            }
            None if file.ends_with(".md") && !Store::owned(path) => Part::Hand(file),
            None => return None,
        };
        Some((task, part))
    }
}

/// A line that names the session of who wrote it, as each does in a file of a task.
#[derive(Deserialize)]
struct Signed {
    session: String,
}

impl Handed {
    /// How many bytes of text it carries at most; a larger one is written by its command.
    pub const MOST: usize = 2 << 20;

    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.replaced.is_empty()
    }

    /// How many bytes of text it carries.
    pub fn size(&self) -> usize {
        let texts = self.added.iter().chain(&self.replaced);
        texts.map(|(path, text)| path.len() + text.len()).sum()
    }
}

impl Write<'_> {
    /// Takes `handed` in for `by`, where each file it was decided from still stands and `by` may write each of its lines.
    /// Files that it only adds to are not compared, so two writes to one log do not refuse each other.
    pub fn take_in(&mut self, handed: &Handed, by: By<'_>) -> Result<(), Unlanded> {
        self.still_stands(&handed.read)?;
        self.may_hand(handed, by)?;
        for (path, text) in &handed.added {
            self.add(path, text)?;
        }
        for (path, text) in &handed.replaced {
            if !handed.read.contains_key(path) {
                let unread = format!("{path} is written whole and was not read");
                return Err(Unlanded::Answered(Wrote::Refused(unread)));
            }
            self.put(path, text)?;
        }
        self.kinds.extend(handed.kinds.iter().cloned());
        Ok(())
    }

    /// Whether each of `read` stands as it stood.
    fn still_stands(
        &self,
        read: &BTreeMap<String, Option<FileStamp>>,
    ) -> Result<(), Unlanded> {
        for (path, stood) in read {
            if self.store.stands(path)? != *stood {
                return Err(Unlanded::Answered(Wrote::Stale(path.clone())));
            }
        }
        Ok(())
    }

    /// Whether `by` may write all of `handed`.
    fn may_hand(&self, handed: &Handed, by: By<'_>) -> Result<(), Unlanded> {
        let untaken = |what: String| Err(Unlanded::Answered(Wrote::Untaken(what)));
        let refused = |why: String| Err(Unlanded::Answered(Wrote::Refused(why)));
        let mut threads = BTreeSet::new();
        let mut judged = BTreeSet::new();
        for (path, text) in &handed.added {
            let Some((task, part)) = Part::of(path) else {
                return untaken(path.clone());
            };
            self.unlinked(path)?;
            if !matches!(part, Part::Hand(_)) && !text.ends_with('\n') {
                return refused(format!("a line of {path} has no end"));
            }
            match part {
                Part::Log => {
                    let role = self.role(task, by)?;
                    for line in text.lines() {
                        let event = match Event::from_json(line) {
                            Ok(Some(event)) => event,
                            Ok(None) => return untaken(format!("a line of {path}")),
                            Err(error) => {
                                return refused(format!("a line of {path}: {error}"))
                            }
                        };
                        let kind = event.body.kind();
                        let hand = Hand::of(&event.body);
                        if hand == Hand::Nobody || event.session == WATCHER {
                            return untaken(format!("a `{kind}` line"));
                        }
                        if ![by.member, by.session].contains(&event.session.as_str()) {
                            return refused(format!(
                                "a `{kind}` line names {} as its writer",
                                event.session
                            ));
                        }
                        if !hand.holds(role.as_deref()) {
                            return refused(format!(
                                "a `{kind}` line of {task} is not for {}",
                                role.as_deref().unwrap_or("somebody without a role")
                            ));
                        }
                        if matches!(event.body, Body::Verdict(_) | Body::Message(_)) {
                            judged.insert(task);
                        }
                    }
                }
                Part::Signed => {
                    for line in text.lines() {
                        let Ok(Signed { session }) = serde_json::from_str(line) else {
                            return refused(format!("a line of {path} names no writer"));
                        };
                        if ![by.member, by.session].contains(&session.as_str()) {
                            return refused(format!(
                                "a line of {path} names {session} as its writer"
                            ));
                        }
                    }
                }
                Part::Thread => {
                    threads.insert(task);
                }
                Part::Hand(file) => self.may_edit(task, file, by)?,
            }
        }
        if let Some(task) = threads.difference(&judged).next() {
            return refused(format!(
                "a thread of {task} grows by a verdict or a message alone"
            ));
        }
        for (path, _) in &handed.replaced {
            match Part::of(path) {
                Some((task, Part::Hand(file))) => {
                    self.unlinked(path)?;
                    self.may_edit(task, file, by)?;
                }
                _ => return untaken(path.clone()),
            }
        }
        Ok(())
    }

    /// Whether `by` may write `file` of `task`: the owner's words are the manager's alone.
    fn may_edit(&self, task: &str, file: &str, by: By<'_>) -> Result<(), Unlanded> {
        let hand = match file == TaskFile::Intake.name() {
            true => Hand::Manager,
            false => Hand::Member,
        };
        if hand.holds(self.role(task, by)?.as_deref()) {
            return Ok(());
        }
        let why = format!("{file} of {task} is not theirs to write");
        Err(Unlanded::Answered(Wrote::Refused(why)))
    }

    /// What `by` is in `task`, else on the staff.
    fn role(&self, task: &str, by: By<'_>) -> Result<Option<String>, Unlanded> {
        let unread = |error: String| Unlanded::Answered(Wrote::Untaken(error));
        let known = self
            .shared(task)
            .map_err(|error| unread(error.to_string()))?;
        if let Some(role) = known.members.get(by.member) {
            return Ok(Some(role.clone()));
        }
        let roster = Roster::of(self).map_err(|error| unread(error.to_string()))?;
        Ok(roster
            .by_session(by.member)
            .map(|member| member.role.clone()))
    }

    /// Refuses `path` where a folder on the way to it, or itself, is a link.
    fn unlinked(&self, path: &str) -> Result<(), Unlanded> {
        let root = self.store.root();
        let linked =
            || Unlanded::Answered(Wrote::Refused(format!("{path} leads through a link")));
        let mut folder = std::path::PathBuf::new();
        for name in path.split('/') {
            let entry = root.join(&folder).join(name);
            match entry.symlink_metadata() {
                Ok(found) if found.is_symlink() => return Err(linked()),
                Ok(_) => folder.push(name),
                Err(_) => break,
            }
        }
        let above = folder.parent().filter(|_| root.join(&folder).is_file());
        PlainFolder::below(root, above.unwrap_or(&folder))
            .map(drop)
            .map_err(|_| linked())
    }
}

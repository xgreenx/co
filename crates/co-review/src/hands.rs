//! Who may hand in what: the daemon applies the writes of the members' commands, and reads each line before it does.
//!
//! A line names the member who hands it in, and one table says which roles may hand in its kind. The rules that go by
//! the state of a task, such as whose row it is, stand in the commands.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    Body,
    Event,
    MANAGER,
    RoleKey,
    TEAM_LEAD,
    WATCHER,
    company::OWNER_WORD,
    daemon::Route,
};
use co_messages::answer::Asking;
use co_store::{
    roster::{
        Directory,
        Session,
    },
    steps::StepRow,
    store::{
        CURRENT,
        Hand,
        Handed,
        ReadStore,
    },
    task::{
        Task,
        TaskFile,
    },
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    answers::{
        AnswerLog,
        AnswerRow,
        OWN_FILES,
    },
    plan::HandFile,
    step::AUTO,
};

/// `store.write`: a write that a command decided, for the daemon to apply. An ask that a restart cut is told as lost.
pub struct WriteRoute;

impl Route for WriteRoute {
    const NAME: &'static str = "store.write";
    type Ask = Handed;
    type Answer = Applied;
}

/// What the daemon did with a write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Applied {
    /// It looked at it under the store's lock.
    Took(Hand),
    /// It takes none from this caller, whom it can name as no member.
    Nobody(String),
    /// It refuses it.
    Refused(String),
}

/// Which roles may hand in a kind of line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hands {
    /// Every member.
    Any,
    /// A manager or a team lead.
    Leads,
    /// A manager.
    Manager,
    /// Nobody: the daemon alone writes it.
    Daemon,
}

/// Why a line is not taken.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NotHanded {
    /// It names another writer than the member who hands it in.
    #[error("a line of {path} is by {by}, and {member} hands it in")]
    Another {
        /// The file.
        path: String,
        /// Whom the line names.
        by: String,
        /// Who hands it in.
        member: String,
    },
    /// The member's roles may not hand in the kind.
    #[error("{member} may not hand in a line `{kind}` of {path}")]
    Kind {
        /// The file.
        path: String,
        /// The kind.
        kind: String,
        /// Who hands it in.
        member: String,
    },
    /// A verdict in a role that the member does not hold.
    #[error("{member} gives a verdict as {role}, and does not hold that role")]
    Role {
        /// The role.
        role: String,
        /// Who hands it in.
        member: String,
    },
    /// A line that does not read.
    #[error("a line of {path} does not read: {why}")]
    Unread {
        /// The file.
        path: String,
        /// Why.
        why: String,
    },
}

impl NotHanded {
    fn unread(path: &str, why: impl fmt::Display) -> NotHanded {
        NotHanded::Unread {
            path: path.to_owned(),
            why: why.to_string(),
        }
    }

    fn unknown(path: &str) -> NotHanded {
        NotHanded::unread(path, "no kind that co knows")
    }
}

/// What a line outside a task's log says of itself.
#[derive(Deserialize)]
struct Said {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    by: Option<String>,
    #[serde(default)]
    session: Option<String>,
}

impl Hands {
    /// The roles that may hand in an event. A new kind stands here before it compiles.
    pub fn of(body: &Body) -> Hands {
        match body {
            // co itself writes one for a request that is linked before triage.
            Body::Routed(routed) if routed.note.starts_with(AUTO) => Hands::Any,
            // The word that sets it is the owner's own, which the daemon hears; whoever has the owner asked again takes
            // nothing.
            Body::MergesWithoutOwner(set) if set.word.is_some() => Hands::Daemon,
            Body::MergesWithoutOwner(set) if !set.on => Hands::Any,
            Body::Assigned(_)
            | Body::MergesWithoutOwner(_)
            | Body::Routed(_)
            | Body::ReposAdded(_)
            | Body::ReposRemoved(_)
            | Body::LearnedOwed(_)
            | Body::Pinned(_)
            | Body::Moved(_)
            | Body::Needed(_)
            | Body::Granted(_)
            | Body::RunGranted(_)
            | Body::WindowGranted(_)
            | Body::ActGranted(_)
            | Body::PushLetGo(_) => Hands::Manager,
            Body::Titled(_)
            | Body::Released(_)
            | Body::PlanSplit(_)
            | Body::PrTagged(_)
            | Body::PrUntagged(_) => Hands::Leads,
            Body::Deployed(_)
            | Body::PrOutside(_)
            | Body::Published(_)
            | Body::RunOver(_)
            | Body::Paused(_)
            | Body::Resumed(_)
            | Body::Unplaced(_)
            | Body::RowMoved(_)
            | Body::RowCancelled(_)
            | Body::LookOpened(_) => Hands::Daemon,
            Body::Created(_)
            | Body::Unassigned(_)
            | Body::Joined(_)
            | Body::StepTaken(_)
            | Body::Learned(_)
            | Body::PrLinked(_)
            | Body::PrRow(_)
            | Body::PrRowLeft(_)
            | Body::PrMends(_)
            | Body::PrJoined(_)
            | Body::PushCounts(_)
            | Body::PrLook(_)
            | Body::PrSettled(_)
            | Body::PrHeld(_)
            | Body::Message(_)
            | Body::Verdict(_)
            | Body::Blocker(_)
            | Body::Resolved(_)
            | Body::Standing(_)
            | Body::Dispatched(_)
            | Body::Merged(_)
            | Body::Ran(_)
            | Body::DispatchStarted(_)
            | Body::Taken(_)
            | Body::Finished(_)
            | Body::ReviewsJudged(_)
            | Body::LookLater(_)
            | Body::LookTaken(_)
            | Body::LookWaits(_)
            | Body::LookEnded(_)
            | Body::Left(_)
            | Body::LastRows(_)
            | Body::PieceNamed(_)
            | Body::NewsNamed(_)
            | Body::FeatureSaid(_)
            | Body::KeptBack(_)
            | Body::Chatted(_)
            | Body::Told(_) => Hands::Any,
        }
    }

    /// The roles that may hand in a line of `kind` into the log of `folder`, outside every task.
    fn of_log(folder: &str, kind: &str) -> Hands {
        match (folder, kind) {
            ("notes" | "gripes" | "reminders", _) | ("staff", "began") => Hands::Any,
            ("staff", "held" | "lifted") | ("decisions", _) => Hands::Leads,
            ("staff" | "order", _) => Hands::Manager,
            _ => Hands::Daemon,
        }
    }

    /// The roles that may write a task's file `path` whole. The commands let a member change its own row of the plan, and
    /// print the page of the decisions anew with a step it takes.
    fn of_file(path: &str) -> Hands {
        let named = path.split_once('/').map_or("", |(_, name)| name);
        let file = HandFile::ALL.into_iter().find(|file| file.name() == named);
        match file {
            Some(HandFile::Plan) => Hands::Any,
            None if named == TaskFile::Decisions.name() => Hands::Any,
            None => Hands::Daemon,
            Some(file) if file.writers().contains(&TEAM_LEAD) => Hands::Leads,
            Some(_) => Hands::Manager,
        }
    }
}

/// The member who hands a write in, among the others.
pub struct Giver<'g> {
    /// Who the kernel says it is.
    pub asking: &'g Asking,
    /// Every member.
    pub directory: &'g Directory,
    /// The store, whose lines a write may repeat.
    pub store: &'g ReadStore,
}

impl Giver<'_> {
    /// Refused where a line of `handed` names another writer, or is of a kind that no role of this member may hand in.
    pub fn may(&self, handed: &Handed) -> Result<(), NotHanded> {
        for (path, line) in handed.lines() {
            self.may_line(handed, path, line)?;
        }
        for (path, _) in handed.whole() {
            self.holds(Hands::of_file(path), path, "whole")?;
        }
        Ok(())
    }

    fn may_line(&self, handed: &Handed, path: &str, line: &str) -> Result<(), NotHanded> {
        let Some((folder, name)) = path.split_once('/') else {
            return self.holds(Hands::Daemon, path, "");
        };
        if !Task::is_id(folder) {
            return self.may_said(folder, path, line);
        }
        if name == CURRENT {
            return self.may_event(path, line);
        }
        if name == TaskFile::Steps.name() {
            return self.may_step(handed, folder, path, line);
        }
        if name.starts_with(OWN_FILES) {
            return self.may_answer(folder, path, line);
        }
        // A thread or a hand file holds text.
        match name.ends_with(".md") {
            true => Ok(()),
            false => self.holds(Hands::Daemon, path, ""),
        }
    }

    fn may_event(&self, path: &str, line: &str) -> Result<(), NotHanded> {
        let event =
            Event::from_json(line).map_err(|error| NotHanded::unread(path, error))?;
        let event = event.ok_or_else(|| NotHanded::unknown(path))?;
        self.is(path, &event.session)?;
        // A manager gives the verdict of a subagent it ran, which the line names.
        if let Body::Verdict(verdict) = &event.body
            && !self.has(verdict.role.as_str())
            && (verdict.name.is_empty() || !self.has(MANAGER))
        {
            return Err(self.poses(&verdict.role));
        }
        self.holds(Hands::of(&event.body), path, event.body.kind())
    }

    /// A line of a task's steps. A row under a new name takes over the marks that others set, each as it stands.
    fn may_step(
        &self,
        handed: &Handed,
        task: &str,
        path: &str,
        line: &str,
    ) -> Result<(), NotHanded> {
        let unread = |error: serde_json::Error| NotHanded::unread(path, error);
        let row: StepRow = serde_json::from_str(line).map_err(unread)?;
        if !row.is_known() {
            return Err(NotHanded::unknown(path));
        }
        let Err(another) = self.is(path, row.session()) else {
            return Ok(());
        };
        let mut from = BTreeSet::from([task.to_owned()]);
        for (_, line) in handed.lines().filter(|(at, _)| *at == path) {
            let beside: StepRow = serde_json::from_str(line).map_err(unread)?;
            from.extend(beside.was().iter().map(|row| row.task.to_string()));
        }
        for task in from {
            let standing = StepRow::all(self.store, &task)
                .map_err(|error| NotHanded::unread(path, error))?;
            if standing.iter().any(|standing| row.repeats(standing)) {
                return Ok(());
            }
        }
        Err(another)
    }

    /// A line of a pull request's questions and answers. The first one brings along those of `answers.jsonl`, whoever
    /// wrote them.
    fn may_answer(&self, task: &str, path: &str, line: &str) -> Result<(), NotHanded> {
        let row: AnswerRow =
            serde_json::from_str(line).map_err(|error| NotHanded::unread(path, error))?;
        if !row.is_known() {
            return Err(NotHanded::unknown(path));
        }
        if let Err(another) = self.is(path, row.session()) {
            let standing = AnswerLog::shared(self.store, task)
                .map_err(|error| NotHanded::unread(path, error))?;
            return match standing.contains(&row) {
                true => Ok(()),
                false => Err(another),
            };
        }
        match row.role() {
            // A manager reviews by a subagent it ran.
            Some(role) if !self.has(role.as_str()) && !self.has(MANAGER) => {
                Err(self.poses(role))
            }
            _ => Ok(()),
        }
    }

    /// A line of the log of `folder`, outside every task.
    fn may_said(&self, folder: &str, path: &str, line: &str) -> Result<(), NotHanded> {
        let said: Said =
            serde_json::from_str(line).map_err(|error| NotHanded::unread(path, error))?;
        if folder != "staff" || said.kind.as_deref() == Some("began") {
            said.session.iter().try_for_each(|by| self.is(path, by))?;
        }
        if let Some(by) = &said.by {
            self.is(path, by)?;
        }
        let kind = said.kind.unwrap_or_default();
        self.holds(Hands::of_log(folder, &kind), path, &kind)
    }

    fn poses(&self, role: &RoleKey) -> NotHanded {
        NotHanded::Role {
            role: role.as_str().to_owned(),
            member: self.name(),
        }
    }

    /// Refused where `by` names somebody else: another member by its name or its session, the owner or the watcher, or a
    /// role that this member does not hold. A program's name is nobody's.
    fn is(&self, path: &str, by: &str) -> Result<(), NotHanded> {
        let Asking {
            name,
            member,
            session,
        } = self.asking;
        if by == member.as_str() || by == session.as_str() || *by == name.to_string() {
            return Ok(());
        }
        let others = [OWNER_WORD, WATCHER].contains(&by)
            || self.directory.names.contains_key(by)
            || self.directory.names.values().any(|named| named == by)
            || self.directory.aliases.contains_key(by)
            || Session::is_id(by)
            || self.directory.roles.contains_key(by) && !self.has(by);
        match others {
            true => Err(NotHanded::Another {
                path: path.to_owned(),
                by: by.to_owned(),
                member: self.name(),
            }),
            false => Ok(()),
        }
    }

    fn has(&self, role: &str) -> bool {
        self.directory
            .held_by(self.asking.member.as_str())
            .any(|held| held == role)
    }

    fn name(&self) -> String {
        self.asking.name.to_string()
    }

    fn holds(&self, hands: Hands, path: &str, kind: &str) -> Result<(), NotHanded> {
        let may = match hands {
            Hands::Any => true,
            Hands::Leads => self.has(TEAM_LEAD) || self.has(MANAGER),
            Hands::Manager => self.has(MANAGER),
            Hands::Daemon => false,
        };
        match may {
            true => Ok(()),
            false => Err(NotHanded::Kind {
                path: path.to_owned(),
                kind: kind.to_owned(),
                member: self.name(),
            }),
        }
    }
}

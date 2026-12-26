//! Who may hand in what: the daemon applies the writes of the members' commands, and reads each line before it does.
//!
//! A line names the member who hands it in, and one table says which roles may hand in its kind. The rules that go by
//! the state of a task, such as whose row it is, stand in the commands.

use co_core::{
    Body,
    Event,
    MANAGER,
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
    store::{
        CURRENT,
        Hand,
        Handed,
    },
    task::Task,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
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
            Body::Assigned(_)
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
            | Body::MergesWithoutOwner(_)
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

    /// The roles that may write a task's file `path` whole. The commands let a member change its own row of the plan.
    fn of_file(path: &str) -> Hands {
        let named = path.split_once('/').map_or("", |(_, name)| name);
        let file = HandFile::ALL.into_iter().find(|file| file.name() == named);
        match file {
            None | Some(HandFile::Plan) => Hands::Any,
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
}

impl Giver<'_> {
    /// Refused where a line of `handed` names another writer, or is of a kind that no role of this member may hand in.
    pub fn may(&self, handed: &Handed) -> Result<(), NotHanded> {
        for (path, line) in handed.lines() {
            self.may_line(path, line)?;
        }
        for (path, _) in handed.whole() {
            self.holds(Hands::of_file(path), path, "whole")?;
        }
        Ok(())
    }

    fn may_line(&self, path: &str, line: &str) -> Result<(), NotHanded> {
        let unread = |why: String| NotHanded::Unread {
            path: path.to_owned(),
            why,
        };
        let Some((folder, name)) = path.split_once('/') else {
            return Ok(());
        };
        if Task::is_id(folder) && name == CURRENT {
            let event =
                Event::from_json(line).map_err(|error| unread(error.to_string()))?;
            let event =
                event.ok_or_else(|| unread("no kind that co knows".to_owned()))?;
            self.is(path, &event.session)?;
            // A manager gives the verdict of a subagent it ran, which the line names.
            if let Body::Verdict(verdict) = &event.body
                && !self.has(verdict.role.as_str())
                && (verdict.name.is_empty() || !self.has(MANAGER))
            {
                return Err(NotHanded::Role {
                    role: verdict.role.as_str().to_owned(),
                    member: self.name(),
                });
            }
            return self.holds(Hands::of(&event.body), path, event.body.kind());
        }
        if Task::is_id(folder) && !name.ends_with(".jsonl") {
            // A thread or a hand file holds text.
            return Ok(());
        }
        let said: Said =
            serde_json::from_str(line).map_err(|error| unread(error.to_string()))?;
        if folder != "staff" || said.kind.as_deref() == Some("began") {
            said.session.iter().try_for_each(|by| self.is(path, by))?;
        }
        if let Some(by) = &said.by {
            self.is(path, by)?;
        }
        if Task::is_id(folder) {
            return Ok(());
        }
        let kind = said.kind.unwrap_or_default();
        self.holds(Hands::of_log(folder, &kind), path, &kind)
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

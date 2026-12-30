//! Who the company's members are: every task's assignments, by role in its open tasks, and the standing staff, less
//! the sessions that left the staff.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    time::Duration,
};

use co_core::{
    ChangeName,
    ClosedTasks,
    CompanySession,
    MANAGER,
    MemberName,
    PassedOver,
    PullRequestRef,
    Refusal,
    Refuses,
    RoleNames,
    SessionRecord,
    SessionRecords,
    SessionsError,
    TEAM_LEAD,
};
use indexmap::IndexMap;
use thiserror::Error;

use super::{
    Hire,
    Left,
    Rest,
    Roster,
    RosterError,
    Session,
};
use crate::{
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Task,
        Tasks,
    },
};

/// How long a member of each role stays quiet after its first unread line, so a burst of lines is one delivery. A line
/// wakes a member of no listed role at once, and the rest of its burst comes with that turn's tool results.
const QUIET: [(&str, Duration); 1] = [(MANAGER, Duration::from_secs(300))];

/// The company's members, as the tasks and the roster name them. A session that left the staff is no member, whatever
/// task still names it. That stops a mistake, not a forger: a caller's session is read
/// from Claude Code's records, which
/// any process of the same user can write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Directory {
    /// Each member's session name; `manager` for a manager the task names no otherwise.
    pub names: BTreeMap<String, String>,
    /// The members holding each role in an open task, and each standing member's role.
    pub roles: BTreeMap<String, BTreeSet<String>>,
    /// The member each Claude session that joined as one runs as, in the order the tasks record the joins: a session
    /// joined again keeps its first place.
    pub aliases: IndexMap<String, String>,
    /// The standing members, each with the role it has on the staff.
    pub staff: BTreeMap<String, String>,
    /// The standing members put to rest, each with its rest, as [`Roster::rest_of`] tells of each.
    pub rests: BTreeMap<String, Rest>,
    /// The standing members, by session, in another vendor's program, whose chat `co` never exchanges.
    pub launched: BTreeSet<String>,
    /// The sessions that left the staff, as [`Roster::left`] tells of each.
    pub former: BTreeMap<String, Former>,
    /// What the company calls its roles.
    pub called: RoleNames,
    /// The member who goes on with each pull request that an open task links.
    pub authors: BTreeMap<PullRequestRef, String>,
}

/// What a directory keeps of a session that left the staff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Former {
    /// The name it was last hired under.
    pub name: String,
    /// The standing session that has its name now.
    pub heir: Option<String>,
}

impl From<Left<'_>> for Former {
    fn from(left: Left<'_>) -> Former {
        Former {
            name: left.name.to_owned(),
            heir: left.heir.map(str::to_owned),
        }
    }
}

/// The store could not say who the members are.
#[derive(Debug, Error)]
pub enum DirectoryError {
    /// The tasks could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The roster could not be read.
    #[error(transparent)]
    Roster(#[from] RosterError),
}

impl Refuses for DirectoryError {}

impl Directory {
    /// The members `tasks` assign, in order, a later name over an earlier, and `roster`'s standing ones over both; none
    /// of the sessions that left it.
    pub fn of<'t>(
        tasks: impl IntoIterator<Item = &'t Task>,
        roster: &Roster,
    ) -> Directory {
        let mut directory = Directory {
            former: roster
                .former()
                .map(|left| (left.session.to_owned(), left.into()))
                .collect(),
            ..Directory::default()
        };
        for task in tasks {
            if task.open() {
                let own = |name: &ChangeName| {
                    let pr = task.shown_by(name)?;
                    Some((pr.clone(), task.self_reviewer(pr)?.to_owned()))
                };
                directory.authors.extend(task.prs.keys().filter_map(own));
            }
            directory.aliases.extend(
                task.aliases
                    .iter()
                    .filter(|(_, member)| !directory.former.contains_key(*member))
                    .map(|(claude, member)| (claude.clone(), member.clone())),
            );
            for (member, role) in &task.members {
                if directory.former.contains_key(member) {
                    continue;
                }
                let known = directory.names.get(member).filter(|name| !name.is_empty());
                let name = match task
                    .names
                    .get(member)
                    .filter(|name| !name.is_empty())
                    .or(known)
                {
                    Some(name) => name.clone(),
                    None if role == MANAGER => MANAGER.to_owned(),
                    None => String::new(),
                };
                directory.names.insert(member.clone(), name);
                if task.open() {
                    directory
                        .roles
                        .entry(role.clone())
                        .or_default()
                        .insert(member.clone());
                }
            }
        }
        for member in roster.members() {
            directory
                .names
                .insert(member.session.clone(), member.name.clone());
            directory
                .roles
                .entry(member.role.clone())
                .or_default()
                .insert(member.session.clone());
            directory
                .staff
                .insert(member.session.clone(), member.role.clone());
            if member.is_launched() {
                directory.launched.insert(member.session.clone());
            }
            if let Some(rest) = roster.rest_of(&member.name) {
                directory.rests.insert(member.session.clone(), rest.clone());
            }
        }
        directory
    }

    /// The standing `member` passed over for what goes to its role, since it was put to rest; none while it takes work.
    pub fn resting(&self, member: &str) -> Option<PassedOver> {
        let rest = self.rests.get(member)?;
        Some(PassedOver {
            name: self.names.get(member)?.parse().ok()?,
            limit: format!("is {rest}"),
        })
    }

    /// The first pull request that `text` links and `member` wrote.
    pub fn wrote(&self, member: &str, text: &str) -> Option<PullRequestRef> {
        PullRequestRef::linked(text)
            .find(|pr| self.authors.get(pr).is_some_and(|author| author == member))
    }

    /// The Claude conversations of every session that is or was a member, as `records` and the tasks name them.
    pub fn conversations(
        &self,
        records: &SessionRecords,
    ) -> Result<BTreeSet<String>, SessionsError> {
        let ours: Vec<&String> = self.names.keys().chain(self.former.keys()).collect();
        let sessions = records.all()?.0;
        let ran = sessions
            .iter()
            .filter(|record| ours.iter().any(|member| record.runs_for(member)))
            .flat_map(SessionRecord::conversations)
            .map(str::to_owned);
        Ok(ran.chain(self.aliases.keys().cloned()).collect())
    }

    /// The store's members: its readable tasks' and its roster's.
    pub fn load(store: &ReadStore) -> Result<Directory, DirectoryError> {
        let listing = store.tasks()?;
        let roster = store.roster()?;
        Ok(Directory::of(listing.iter(), &roster))
    }

    /// The name of the member that `session` runs as, or its id when it is none. The tasks are read only for a session
    /// that is not on the staff.
    pub fn caller(
        store: &ReadStore,
        session: &Session,
    ) -> Result<String, DirectoryError> {
        if let Some(member) = store.roster()?.by_session(&session.id) {
            return Ok(member.name.clone());
        }
        let directory = Directory::load(store)?;
        let member = directory.member(session);
        Ok(member
            .map_or(session.id.as_str(), |member| directory.label(member))
            .to_owned())
    }

    /// Whether `session` runs as a manager: the standing one, or that of an open task. The tasks are read only where
    /// the staff does not tell.
    pub fn managed_by(
        store: &ReadStore,
        session: &Session,
    ) -> Result<bool, DirectoryError> {
        let standing = store
            .roster()?
            .by_session(&session.id)
            .map(|member| member.role == MANAGER);
        match standing {
            Some(true) => Ok(true),
            _ => Ok(Directory::load(store)?.manages(session)),
        }
    }

    /// Whether `session` runs as a team lead of the staff, or as a manager as [`Directory::managed_by`] tells. The tasks
    /// are read only where the staff does not tell, so a team lead's answer needs none that reads.
    pub fn leads(store: &ReadStore, session: &Session) -> Result<bool, DirectoryError> {
        let standing = store
            .roster()?
            .by_session(&session.id)
            .is_some_and(|member| member.role == TEAM_LEAD);
        Ok(standing || Directory::managed_by(store, session)?)
    }

    /// These members, in a company that calls its roles as `called` says.
    pub fn calling(self, called: RoleNames) -> Directory {
        Directory { called, ..self }
    }

    /// `typed` as a message keeps it: the key of the role it names, whatever the company calls that one; any other
    /// address as it is.
    pub fn address<'a>(&'a self, typed: &'a str) -> &'a str {
        self.called.key(typed).unwrap_or(typed)
    }

    /// Whether `address` names a role, by its key or by what it is called, and the key is no member or session name.
    pub fn is_role(&self, address: &str) -> bool {
        let address = self.address(address);
        self.roles.contains_key(address)
            && !self.names.contains_key(address)
            && !self.names.values().any(|name| name == address)
    }

    /// The member a session runs as, by its own id or a Claude session that joined as it; none for one that left the
    /// staff.
    pub fn member(&self, session: &Session) -> Option<&str> {
        if self.former.contains_key(&session.id) {
            return None;
        }
        if let Some((member, _)) = self.names.get_key_value(&session.id) {
            return Some(member);
        }
        let claude = session.claude.as_deref()?;
        self.aliases.get(claude).map(String::as_str)
    }

    /// `session`, when it left the staff.
    pub fn left(&self, session: &str) -> Option<Left<'_>> {
        let (session, former) = self.former.get_key_value(session)?;
        Some(Left {
            session,
            name: &former.name,
            heir: former.heir.as_deref(),
        })
    }

    /// Whether `session` may read the texts of `task`: anybody, but for a task `closed` holds, which stays with its
    /// members, less those that left the staff.
    pub fn shows(&self, task: &Task, session: &Session, closed: &ClosedTasks) -> bool {
        closed.named(&task.id).is_none()
            || task
                .member_of(session)
                .is_some_and(|member| self.left(member).is_none())
    }

    /// The standing member named `name`.
    fn standing(&self, name: &str) -> Option<&str> {
        let mut staff = self.staff.keys().map(String::as_str);
        staff.find(|member| self.names.get(*member).is_some_and(|held| held == name))
    }

    /// The session at which `caller` hears, as [`Directory::caller`] names one: a member's, or one that a task names and the
    /// staff never hired, such as the first one of a new company. None for whoever is no member.
    pub fn hears(&self, caller: &str) -> Option<&str> {
        self.names
            .iter()
            .find(|(session, name)| *session == caller || *name == caller)
            .map(|(session, _)| session.as_str())
    }

    /// The session, other than the one `hire` names, that has its name in an open task and no place on the staff: the
    /// hire would take its messages.
    pub fn loses(&self, hire: &Hire<'_>) -> Option<&str> {
        let at_work =
            |member: &String| self.roles.values().any(|members| members.contains(member));
        self.names
            .iter()
            .filter(|(member, held)| *held == hire.name && *member != hire.session)
            .map(|(member, _)| member)
            .find(|member| !self.staff.contains_key(*member) && at_work(member))
            .map(String::as_str)
    }

    /// The session that answers for `member` now: when it left the staff, the standing member that has its name, if any
    /// does; else its own.
    pub fn heir<'a>(&'a self, member: &'a str) -> &'a str {
        self.left(member)
            .and_then(|left| left.heir)
            .unwrap_or(member)
    }

    /// Whether a session runs as a manager: of an open task, or the standing one.
    pub fn manages(&self, session: &Session) -> bool {
        self.member(session).is_some_and(|me| self.is_manager(me))
    }

    /// Whether the member with this key is a manager: of an open task, or the standing one.
    pub fn is_manager(&self, member: &str) -> bool {
        self.roles
            .get(MANAGER)
            .is_some_and(|managers| managers.contains(member))
    }

    /// The manager whose session `session` is; none where it is anybody else's.
    pub fn manager_in(&self, session: &Session) -> Option<&str> {
        self.member(session)
            .filter(|member| self.is_manager(member))
    }

    /// The company's manager: the standing one, else one of an open task.
    pub fn manager(&self) -> Option<&str> {
        let holders = self.holders(MANAGER);
        let standing = holders
            .iter()
            .find(|member| self.staff.get(**member).is_some_and(|own| own == MANAGER));
        standing.or(holders.first()).copied()
    }

    /// The members a message to `role` is for: who has it on the staff or in an open task, but for a standing member
    /// of another role, who gets it only where nobody else does. Every manager is one, of a task too.
    pub fn holders(&self, role: &str) -> Vec<&str> {
        let held = || {
            self.roles
                .get(role)
                .into_iter()
                .flatten()
                .map(String::as_str)
        };
        let elsewhere =
            |member: &str| self.staff.get(member).is_some_and(|own| own != role);
        let holders: Vec<&str> = held().filter(|member| !elsewhere(member)).collect();
        match role == MANAGER || holders.is_empty() {
            true => held().collect(),
            false => holders,
        }
    }

    /// The members an address names: a standing member's name, a session id, a session name, a role or `manager`;
    /// refused when none, for a session that left the staff, and for a member's name that a role is called too. The
    /// staff's names come first, since an old task row may hold a name as its session id.
    pub fn resolve(&self, address: &str) -> Result<Vec<String>, Refusal> {
        let named = self.names.iter().find(|(_, name)| *name == address);
        if let (Some((member, _)), Some(role)) = (
            named,
            self.called.key(address).filter(|role| *role != address),
        ) {
            return Err(Refusal::new(format!(
                "{address} names the member {member} and is what role.{role} is called: call the role otherwise in \
                 roles.toml, or write to {member} or {role}"
            )));
        }
        if let Some(member) = self.standing(address) {
            return Ok(vec![member.to_owned()]);
        }
        if let Some(left) = self.left(address) {
            return Err(Refusal::of(left));
        }
        if self.names.contains_key(address) {
            return Ok(vec![address.to_owned()]);
        }
        let by_name: Vec<String> = self
            .names
            .iter()
            .filter(|(_, name)| *name == address && name.as_str() != MANAGER)
            .map(|(member, _)| member.clone())
            .collect();
        if !by_name.is_empty() {
            return Ok(by_name);
        }
        let holders = self.holders(self.address(address));
        if !holders.is_empty() {
            return Ok(holders.into_iter().map(str::to_owned).collect());
        }
        let known: BTreeSet<&str> = self
            .names
            .values()
            .filter(|name| !name.is_empty())
            .map(String::as_str)
            .chain(self.roles.keys().map(|role| self.called.called(role)))
            .collect();
        let known: Vec<&str> = known.into_iter().collect();
        Err(Refusal::new(format!(
            "no member, session name or role {address:?}; known: {}",
            known.join(", ")
        )))
    }

    /// The member's session name, or the one it had on the staff it left, else its id.
    pub fn label<'a>(&'a self, member: &'a str) -> &'a str {
        self.names
            .get(member)
            .or_else(|| Some(&self.former.get(member)?.name))
            .filter(|name| !name.is_empty())
            .map_or(member, String::as_str)
    }

    /// The session of `recipient`, as a message's record holds it: a session, or in an old record the name of a member,
    /// whose session now it is; none where nobody on the staff has that name.
    pub fn recipient(&self, recipient: &str) -> Option<CompanySession> {
        let named = || self.standing(recipient)?.parse().ok();
        recipient.parse().ok().or_else(named)
    }

    /// The member's name as [`Directory::label`] gives it; its session where a task recorded a text that is no name.
    pub fn name_of(&self, member: &CompanySession) -> MemberName {
        self.label(member.as_str())
            .parse()
            .unwrap_or_else(|_| member.into())
    }

    /// The member's quiet window: the longest of its roles', or none.
    pub fn quiet(&self, member: &str) -> Duration {
        QUIET
            .iter()
            .filter(|(role, _)| self.held_by(member).any(|held| held == *role))
            .map(|(_, quiet)| *quiet)
            .max()
            .unwrap_or_default()
    }

    /// The roles `member` holds in an open task, or as a standing member.
    pub fn held_by<'d>(&'d self, member: &str) -> impl Iterator<Item = &'d str> {
        self.roles
            .iter()
            .filter(move |(_, members)| members.contains(member))
            .map(|(role, _)| role.as_str())
    }

    /// Whether `member` is a team lead or a manager.
    pub fn leads_work(&self, member: &str) -> bool {
        let mut held = self.held_by(member);
        held.any(|role| role == MANAGER || role == TEAM_LEAD)
    }

    /// Whether closed tasks alone name `member`: it has work no more, and it does not stand on the staff.
    pub fn is_past(&self, member: &str) -> bool {
        self.names.contains_key(member) && self.held_by(member).next().is_none()
    }
}

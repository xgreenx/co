//! The members the safeguard stops duty reads: each standing member and manager by name, in its current Claude
//! session as the hearing finds it, and the open rows each owns in the open tasks' plans.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Build,
    ConfigError,
    Home,
    MANAGER,
    RoleSettings,
    SessionRecords,
};
use co_messages::members::{
    KeptStaff,
    Members,
};
use co_session::{
    course::Assigned,
    transcript::Transcript,
};
use co_staff::servers::WakeServers;
use co_store::{
    Plan,
    roster::{
        Member,
        Roster,
    },
    settings::Settings,
    store::ReadStore,
};
use co_watch::{
    astray::Assigns,
    ring::RingState,
    safeguards::{
        Row,
        Staffed,
    },
    toolless::Given,
};

use crate::cmd::counted::Counted;

/// The company's members over its store, Claude Code's session records and transcripts, and the ringer's state.
pub struct StoreStaffed {
    staff: Arc<KeptStaff>,
    /// The settings, which say who is off.
    settings: Settings,
    store: Arc<ReadStore>,
    records: SessionRecords,
    /// Claude Code's projects folder, which holds every session's transcript.
    projects: PathBuf,
    /// The ringer's `ring.json`, which names the Claude conversation each member last ran in.
    ringer: PathBuf,
}

impl StoreStaffed {
    /// The members of the company `staff` keeps over `store`, for the user whose home is `home`.
    pub fn of(
        home: &Home,
        staff: Arc<KeptStaff>,
        settings: Settings,
        store: Arc<ReadStore>,
    ) -> StoreStaffed {
        StoreStaffed {
            staff,
            settings,
            store,
            projects: home.claude_projects(),
            records: SessionRecords(home.claude_sessions()),
            ringer: RingState::file(home),
        }
    }
}

impl Staffed for StoreStaffed {
    /// None, with a warning, while the store, the ringer's state or the session records do not read.
    fn transcripts(&self) -> Vec<(String, Transcript)> {
        let members = match self.staff.members() {
            Ok(members) => members,
            Err(why) => {
                tracing::warn!(
                    "co daemon: safeguard stops are not read: the store does not read: {why}"
                );
                return Vec::new();
            }
        };
        let state = match RingState::read(&self.ringer) {
            Ok(state) => state,
            Err(error) => {
                tracing::warn!(%error, "co daemon: safeguard stops are not read: the ringer's state does not read");
                return Vec::new();
            }
        };
        let records = match self.records.all() {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(%error, "co daemon: safeguard stops are not read");
                return Vec::new();
            }
        };
        let directory = &members.directory;
        let counted = Counted::of(&state, &records, directory, &[]);
        counted
            .members
            .iter()
            .filter_map(|member| {
                let session = counted.sessions.get(member)?;
                let name = directory
                    .names
                    .get(member)
                    .filter(|name| !name.is_empty())
                    .unwrap_or(member);
                match Transcript::of_session(&self.projects, session) {
                    Ok(transcript) => Some((name.clone(), transcript?)),
                    Err(error) => {
                        tracing::warn!(%error, %member, "co daemon: a member's transcript is not found");
                        None
                    }
                }
            })
            .collect()
    }

    /// Each row's lead by its member name. None, with a warning, while the store does not read; a plan that does not
    /// read is passed over.
    fn rows(&self, member: &str) -> Vec<Row> {
        let set = self.settings.now();
        let open = self.staff.read(|index, roster| {
            let gone = roster.gone(&set.limits);
            index
                .tasks()
                .filter(|task| task.open())
                .map(|task| {
                    let lead = task
                        .lead(&gone)
                        .map(|lead| task.names.get(lead).map_or(lead, String::as_str));
                    (task.id.clone(), lead.unwrap_or(MANAGER).to_owned())
                })
                .collect::<Vec<_>>()
        });
        let open = match open {
            Ok(open) => open,
            Err(why) => {
                tracing::warn!("co daemon: a safeguard stop's rows are not read: {why}");
                return Vec::new();
            }
        };
        let snapshot = match self.store.snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                tracing::warn!(%error, "co daemon: a safeguard stop's rows are not read");
                return Vec::new();
            }
        };
        let mut rows = Vec::new();
        for (task, lead) in open {
            let text = match snapshot.planned(&task) {
                Ok(text) => text,
                Err(error) => {
                    tracing::warn!(%error, %task, "co daemon: a plan does not read");
                    continue;
                }
            };
            rows.extend(
                Plan::from(text.as_str())
                    .open_rows()
                    .into_iter()
                    .filter(|row| row.owned_by(member))
                    .map(|row| Row {
                        task: task.clone(),
                        row: row.id().to_owned(),
                        lead: lead.clone(),
                    }),
            );
        }
        rows
    }
}

/// The servers `wake.toml` in this build folder gives each member.
pub struct WakeGiven(pub Build);

impl Given for WakeGiven {
    fn servers(&self) -> BTreeSet<String> {
        let servers = WakeServers::of(&self.0).unwrap_or_else(|error| {
            tracing::warn!(%error, "co daemon: the servers each member is given do not read");
            WakeServers::default()
        });
        servers.names().map(str::to_owned).collect()
    }
}

/// The settings of each role, by which its members' chats are to run.
pub struct ByRole(BTreeMap<String, RoleSettings>);

impl ByRole {
    /// Those of `build`.
    pub fn of(build: &Build) -> Result<ByRole, ConfigError> {
        Ok(ByRole(build.role_settings()?))
    }

    /// What the chat of `session`, which has `role`, is to run on; none for a member that `roster` has in another
    /// vendor's program, and for a role without settings.
    pub fn assigned(
        &self,
        roster: &Roster,
        session: &str,
        role: &str,
    ) -> Option<Assigned> {
        if roster.by_session(session).is_some_and(Member::is_launched) {
            return None;
        }
        self.0.get(role).map(Assigned::of)
    }
}

/// What `roles.toml` in this build folder gives each member that Claude Code runs.
pub struct RoleAssigns {
    /// The build folder.
    pub build: Build,
    /// The members.
    pub staff: Arc<KeptStaff>,
}

impl Assigns for RoleAssigns {
    fn assigned(&self) -> BTreeMap<String, Assigned> {
        let settings = match ByRole::of(&self.build) {
            Ok(settings) => settings,
            Err(error) => {
                tracing::warn!(%error, "co daemon: what each chat is to run on does not read");
                return BTreeMap::new();
            }
        };
        let members = match self.staff.members() {
            Ok(members) => members,
            Err(why) => {
                tracing::warn!(
                    "co daemon: what each chat is to run on does not read: {why}"
                );
                return BTreeMap::new();
            }
        };
        let Members { directory, roster } = &members;
        let standing = directory
            .staff
            .iter()
            .map(|(session, role)| (session.as_str(), role.as_str()));
        // The manager may hold the role in the tasks alone.
        let manager = directory.manager().map(|session| (session, MANAGER));
        standing
            .chain(manager)
            .filter_map(|(session, role)| {
                let assigned = settings.assigned(roster, session, role)?;
                Some((directory.label(session).to_owned(), assigned))
            })
            .collect()
    }
}

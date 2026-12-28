//! `co staff list`: each standing member's state and queue, whose JSON the board reads.

use std::{
    collections::BTreeMap,
    fmt,
    ops::Not,
};

use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    At,
    Presence,
    RoleNames,
    StoreJson,
    daemon::Route,
};

/// `staff.list`: the staff list, which the board and each session's title read, so it names no caller.
pub struct StaffRoute;

impl Route for StaffRoute {
    const NAME: &'static str = "staff.list";
    type Ask = ();
    type Answer = StaffList;
    const WRITES: bool = false;
}

/// `staff.doing`: what each member of the staff has to do now, by its session.
pub struct DoingRoute;

impl Route for DoingRoute {
    const NAME: &'static str = "staff.doing";
    type Ask = ();
    type Answer = BTreeMap<String, Doing>;
    const WRITES: bool = false;
}

/// What a member has to do now, as an offer of new work reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Doing {
    /// It has the last look at a row, with rows of its own to work on or without.
    Looks,
    /// It has a row to work on, of no paused task.
    Works,
    /// Neither: what it has open waits for somebody else.
    Free,
}

impl fmt::Display for Doing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Doing::Looks => "has a last look",
            Doing::Works => "has a row to work on",
            Doing::Free => "free",
        })
    }
}

/// The staff list: each standing member, by role then name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffList {
    /// [`StaffList::VERSION`].
    pub v: u32,
    /// The members.
    pub staff: Vec<StaffRow>,
}

/// A standing member now: working, stuck or idle by its Claude Code process; with none, headless when the watcher's wakes
/// run it, else down; how many messages wait for it, and when its last wake ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffRow {
    /// Its app session id.
    pub session: String,
    /// Its name.
    pub name: String,
    /// Its role.
    pub role: String,
    /// When it was hired.
    pub hired: String,
    /// What it does now.
    pub state: Presence,
    /// Since when it works, is stuck or idles; none in any other state, and where its session's record does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<At>,
    /// The messages waiting for it.
    pub unread: usize,
    /// When its last wake ended.
    pub woke: Option<String>,
    /// What it never takes and why, a limit each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<String>,
    /// Whether its session ran with other settings than the main checkout's when it last said so.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub older_settings: bool,
}

impl StaffList {
    /// The version of the staff list's JSON.
    pub const VERSION: u32 = 1;

    /// The list as `co staff list` prints it: a member a line, with its name, role, state and unread count, what it has to do where `doing` tells it, when
    /// its last wake ended while the watcher's wakes run it, since when a question holds it up, what it never takes,
    /// whether its session has older settings, and the role that `names` calls as it is named, so that no message
    /// reaches either by that name.
    pub fn table(&self, names: &RoleNames, doing: &BTreeMap<String, Doing>) -> String {
        self.staff
            .iter()
            .map(|m| {
                let woke = match (m.state, &m.woke) {
                    (Presence::Headless, Some(woke)) => format!(", woke {woke}"),
                    (Presence::Stuck, _) => {
                        let since = m.since.map(|since| format!(" since {since}")).unwrap_or_default();
                        format!(", at a question in its window{since}")
                    }
                    _ => String::new(),
                };
                let doing = doing.get(&m.session).map(|doing| format!(", {doing}")).unwrap_or_default();
                let limits: String = m.limits.iter().map(|limit| format!(", {limit}")).collect();
                let older = if m.older_settings { ", older settings at its last call" } else { "" };
                let role = names.key(&m.name).filter(|key| *key != m.name).map(|key| {
                    format!(", role.{key} is called the same, so its name reaches nobody: call the role otherwise")
                });
                let clash = role.unwrap_or_default();
                format!(
                    "{:<20} {:<22} {:<8} {} unread{doing}{woke}{limits}{older}{clash}\n",
                    m.name, m.role, m.state, m.unread
                )
            })
            .collect()
    }

    /// The list as `co staff list --json` prints it.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        StoreJson { ascii: false }.write(self)
    }
}

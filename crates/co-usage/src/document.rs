//! What `co usage` is asked with and what it answers: the board's tasks and staff in, the version-3 document out.

use std::collections::BTreeMap;

use co_core::{
    PullRequestRef,
    StaffRow,
    daemon::Route,
};
use co_store::{
    board::{
        Listed,
        ListedStep,
        Member,
    },
    task::Step,
};
use indexmap::IndexMap;
use jiff::{
    Timestamp,
    civil::Date,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::tokens::Tokens;

/// The document's version: the board refuses another.
pub const VERSION: u32 = 3;

/// `usage.read`: the tokens each task used, from the daemon's tally.
pub struct UsageRoute;

impl Route for UsageRoute {
    const NAME: &'static str = "usage.read";
    type Ask = Ask;
    type Answer = Document;
    const WRITES: bool = false;
}

/// The tasks as `co task list --json` prints them and the staff as `co staff list --json` does.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    /// The tasks.
    pub tasks: Vec<Listed>,
    /// The standing members, as `co staff list --json` lists them.
    #[serde(default)]
    pub staff: Option<Vec<StaffRow>>,
    /// The UTC day the tokens are counted from; every day's without one.
    #[serde(default)]
    pub since: Option<Date>,
}

impl Ask {
    /// Whether an answer to `other` answers this ask too: the same day, tasks by id, steps, members and pull request
    /// links, and standing members by session, name and role. A member's state may differ, since an answer's live
    /// states may be a minute old; the other fields of a task or a staff row change with every message, verdict or
    /// decision and are not read.
    pub(crate) fn answered_by(&self, other: &Ask) -> bool {
        self.since == other.since
            && self.listed().eq(other.listed())
            && self.members().eq(other.members())
    }

    /// Each task's id, steps, members and pull request links.
    fn listed(
        &self,
    ) -> impl Iterator<Item = (&str, &[ListedStep], &[Member], Vec<&PullRequestRef>)>
    {
        self.tasks.iter().map(|task| {
            let prs = task.prs.iter().map(|pr| &pr.url).collect();
            (
                task.id.as_str(),
                task.steps.as_slice(),
                task.members.as_slice(),
                prs,
            )
        })
    }

    /// Each standing member's session, name and role.
    fn members(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        let rows = self.staff.iter().flatten();
        rows.map(|row| (row.session.as_str(), row.name.as_str(), row.role.as_str()))
    }
}

/// Tokens and time in progress per task, tokens tied to no task and those of jobs of a model per member, USD per UTC day, each
/// member's live state, the keys merged into another, how many logs are left to read, how many places the last listing
/// could not read, and when the totals were answered when they are the last full answer kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Document {
    /// [`VERSION`].
    pub v: u32,
    /// Each task's tokens.
    pub tasks: IndexMap<String, TaskSpend>,
    /// Each member's tokens no task can be named for.
    pub untied: IndexMap<String, Tokens>,
    /// What each member's jobs of a model spent, those of `co agent` and of the looks for memories, which counts for no task and in no
    /// other of the member's figures.
    #[serde(default)]
    pub jobs: IndexMap<String, Tokens>,
    /// USD per UTC day, rounded to four places.
    pub days: BTreeMap<String, f64>,
    /// Each member's live state.
    pub live: IndexMap<String, Live>,
    /// Each key `co` filed a member under that names the same session as another, and the key it shows under.
    pub merged: IndexMap<String, String>,
    /// The logs with bytes not read yet.
    pub pending: usize,
    /// The folders and logs the last look could not read, the message log and the session records among them: the logs
    /// under them count as last read.
    #[serde(default)]
    pub unlisted: usize,
    /// When `tasks`, `untied`, `jobs` and `days` were answered, when they are the last
    /// answer that had read every log: a new
    /// build serves them while it reads every log again. None when they are read now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<Timestamp>,
}

/// A task's tokens: in total, by kind and by member, how many agents worked on it, and how long it was in progress.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskSpend {
    /// All of them.
    pub total: Tokens,
    /// By kind: work, waiting, review, or a briefed role's own.
    pub kinds: IndexMap<String, Tokens>,
    /// By member.
    pub members: IndexMap<String, MemberSpend>,
    /// The subagents that worked on it.
    pub agents: u64,
    /// How long it was in progress.
    pub active: Active,
}

/// A member's tokens on a task, and its role there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MemberSpend {
    /// Its role.
    pub role: String,
    /// Its tokens.
    pub tokens: Tokens,
}

/// Seconds someone worked on a task, in total and per step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Active {
    /// In total.
    pub seconds: i64,
    /// Per step, in the order first entered.
    pub steps: Vec<StepTime>,
}

/// Seconds someone worked on a task while it was in a step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepTime {
    /// The step.
    pub step: Step,
    /// The seconds.
    pub seconds: i64,
}

/// A member's live state: busy or not, the tasks it works on now, its subagents running, and since when.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Live {
    /// Its session runs a turn.
    pub busy: bool,
    /// The tasks it works on now.
    pub focus: Vec<String>,
    /// Its subagents running.
    pub agents: Vec<RunningAgent>,
    /// Since when: a busy session's turn began then, an idle one's ended then.
    pub since: Option<String>,
}

/// A subagent running: what it was launched for, and the tasks it works on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RunningAgent {
    /// Its description.
    pub description: String,
    /// Its tasks.
    pub tasks: Vec<String>,
}

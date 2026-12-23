//! The company's layer 0: the stored formats, the build files, the shared names, and the processes co reads and runs.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod at;
mod clock;
pub mod company;
mod config;
pub mod daemon;
pub mod details;
mod event;
mod git_dir;
mod globs;
mod home;
mod hook_room;
mod ids;
mod json;
mod launchd;
mod lenient;
mod line;
mod okapi;
mod orbit;
mod passage;
mod pattern;
mod plan;
mod pr_state;
mod process;
mod realpath;
mod refusal;
mod replace;
mod role;
mod row_id;
mod sha;
pub mod shlex;
mod staff;
mod subject;
mod template;
mod text;
mod verdict;

pub use at::{At, AtError};
pub use clock::{Clock, SystemClock};
pub use config::{
    Account, Acts, ActsError, Approvals, AskedMethod, Build, Buttons, ByRepoError, Changed, ClosedTasks, Config,
    ConfigError, Critical, Doer, Doing, Effort, FieldList, Gate, GateName, Group, Groups, Guide, HeldBy, IssueWatch,
<<<<<<< page-missed
    Kind, Limit, Meaning, MergeTable, MergedBy, Never, NoDoer, NoProgramFile, PageList, PageScreen, PassedOver,
    PathRule, ProgramFile, ProjectName, ProjectNameError, Projects, Question, RoleSettings, Route, Routing, Ruling,
    Screens, StaffLimits, Stored, UnknownWord, Unnamed, UnnamedError, VersionsReport, WakeServers, Work,
=======
    Kind, Limit, Meaning, MergeTable, MergedBy, Never, NoDoer, NoProgramFile, PageList, PageLook, PageScreen,
    PassedOver, PathRule, ProgramFile, ProjectName, ProjectNameError, Projects, Question, RoleSettings, Route, Routing,
    Ruling, Screens, StaffLimits, Stored, UnknownWord, Unnamed, UnnamedError, WakeServers, Work,
>>>>>>> page-look
};
pub use event::{
    ActGranted, Assigned, Blocker, Body, Created, Decision, DispatchStarted, Dispatched, Event, EventError, Fix,
    Granted, Joined, LastRows, Learned, LearnedError, LearnedOwed, Merged, Message, Moved, Pinned, PrHeld, PrLinked,
    PrOutside, PrSettled, PrTagged, PrUntagged, Ran, ReposAdded, ReposRemoved, Resolved, RouteName, Routed, RunGranted,
    Scope, Standing, StepTaken, Tags, Taken, Trigger, Unassigned, Verdict, WindowGranted, json_lines,
};
pub use git_dir::GitDir;
pub use globs::Globs;
pub use home::Home;
pub use hook_room::HookRoom;
pub use ids::{CompanySession, IdError, MemberName, TaskId};
pub use json::StoreJson;
pub use launchd::LaunchdJob;
pub use lenient::{Lenient, Object};
pub use line::{Held, Line, WrittenOut};
pub use okapi::Okapi;
pub use orbit::Orbit;
pub use passage::Passage;
pub use plan::{Plan, Row};
pub use pr_state::{PrState, PrStateError};
pub use process::{
    Attendance, Callers, Command, CommandRunner, Done, Env, Exited, FormerName, HOST_SESSION, HoldError,
    LauncherRecord, LauncherRoots, LimitWindow, Own, Owned, Pid, PlanLimit, Presence, Proc, ProcessStart, RunError,
    SessionRecord, SessionRecords, Sessions, System, Unwound, Waiting, Wakes,
};
pub use realpath::Realpath;
pub use refusal::Refusal;
#[doc(hidden)]
pub use regex;
pub use replace::Replace;
pub use role::{
    ARCHITECT, CODE_OWNER, DEVELOPER, MANAGER, PANEL, PERFORMANCE_ENGINEER, RELEASE_OPERATOR, REVIEWER,
    SECURITY_AUDITOR, TEAM_LEAD, WATCHER,
};
pub use row_id::{DecisionId, NoteId, ReminderId, RowId, RowIdError, WordId};
pub use sha::{NotASha, Sha};
pub use staff::{StaffList, StaffRoute, StaffRow};
pub use subject::{PullRequestRef, PushRef, ReleaseRef, Repo, RepoError, RunRef, Subject, SubjectError};
pub use template::{Template, TemplateError};
pub use text::{EveryLine, Fold, LONGEST_TEXT, OneLine, STOPWORDS, TooLong};
pub use verdict::VerdictText;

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
mod chat;
mod clock;
pub mod company;
mod conclusion;
mod config;
pub mod daemon;
mod deadline;
pub mod details;
mod event;
mod file_stamp;
mod git_dir;
mod git_object;
mod globs;
mod home;
mod hook_room;
mod ids;
mod json;
mod launchd;
mod leaving;
mod lenient;
mod okapi;
mod orbit;
mod pattern;
mod plan;
mod pr_state;
mod process;
mod realpath;
mod refusal;
mod replace;
mod role;
mod row_id;
mod seen;
mod sha;
pub mod shell;
pub mod shlex;
mod staff;
mod subject;
mod template;
mod text;
mod there;
mod tool_use;
mod url_path;
mod verdict;
mod way;
mod written;

pub use at::{At, AtError, Minute};
pub use chat::{ChatMessage, ChatPerson, ChatRecord, ChatRecordError, ChatStep, ChatWords};
pub use clock::{Clock, SystemClock};
pub use conclusion::{Conclusion, Unconcluded};
pub use config::*;
pub use deadline::Deadline;
pub use event::{
    ActGranted, Assigned, Blocker, Body, Created, Decision, Deployed, DispatchStarted, Dispatched, Event, EventError,
    Fix, Granted, Joined, KeptBack, LastRows, Learned, LearnedError, LearnedOwed, Merged, MergesWithoutOwner, Message,
    Moved, Paused, Pinned, PrHeld, PrLinked, PrOutside, PrSettled, PrTagged, PrUntagged, Ran, Released, ReposAdded,
    ReposRemoved, Resolved, Resumed, RouteName, Routed, RunGranted, Scope, Standing, StepTaken, Tags, Taken, Trigger,
    Unassigned, Unplaced, Verdict, WindowGranted, json_lines,
};
pub use file_stamp::{FileStamp, LastChange};
pub use git_dir::GitDir;
pub use git_object::{GitObject, GitObjectError, GitObjects, TreeEntry};
pub use globs::Globs;
pub use home::Home;
pub use hook_room::HookRoom;
pub use ids::{AccountNumber, CompanySession, IdError, MemberName, ProviderId, TaskId};
pub use json::StoreJson;
pub use launchd::LaunchdJob;
pub use leaving::{Leaving, Proof, Stays};
pub use lenient::{Lenient, Object};
pub use okapi::Okapi;
pub use orbit::Orbit;
pub use plan::{Label, Plan, Row, TableLine, unmarked};
pub use pr_state::{PrState, PrStateError};
pub use process::{
    Attendance, Callers, Command, CommandRunner, Done, Env, Exited, FormerName, HOST_SESSION, HoldError,
    LauncherRecord, LauncherRoots, LimitWindow, Own, Owned, Pid, PlanLimit, Presence, Proc, ProcessStart, RunError,
    SessionRecord, SessionRecords, Sessions, System, Unwound, Waiting, Wakes,
};
pub use realpath::Realpath;
pub use refusal::{Refusal, Refuses};
#[doc(hidden)]
pub use regex;
pub use replace::Replace;
pub use role::{
    ARCHITECT, CODE_OWNER, DEVELOPER, MANAGER, PANEL, PERFORMANCE_ENGINEER, RELEASE_OPERATOR, REVIEWER, RoleNames,
    SECURITY_AUDITOR, TEAM_LEAD, WATCHER,
};
pub use row_id::{ChatTaskId, DecisionId, NoteId, QuestionId, ReminderId, RowId, RowIdError, WordId};
pub use seen::{AsSeen, WrittenOut};
pub use sha::{NotASha, ORIGIN_MAIN, Sha, ShortSha};
pub use staff::{StaffList, StaffRoute, StaffRow};
pub use subject::{PullRequestRef, PushRef, ReleaseRef, Repo, RepoError, RunRef, Subject, SubjectError};
pub use template::{Template, TemplateError};
pub use text::{Beginning, Cell, EveryLine, Fold, Headed, Hex, LONGEST_TEXT, OneLine, STOPWORDS, TooLong};
pub use there::IfThere;
pub use tool_use::ToolUseId;
pub use url_path::UrlPath;
pub use verdict::VerdictText;
pub use way::{EachWay, Way};
pub use written::named;

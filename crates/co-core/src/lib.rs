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

mod ancestry;
mod at;
pub mod attached;
pub mod blank;
mod build_machine;
mod change_notes;
mod chat;
mod clock;
mod code_at;
mod code_language;
pub mod company;
mod conclusion;
mod config;
mod copy_files;
pub mod daemon;
mod deadline;
mod default_branch;
pub mod details;
mod difference;
mod event;
mod file_stamp;
mod git_dir;
mod globs;
mod heard;
mod home;
mod hook_room;
mod https_address;
mod ids;
mod json;
mod last_test;
mod launchd;
mod lenient;
mod live;
mod made;
mod okapi;
mod orbit;
pub mod pasted;
mod pattern;
mod point;
mod pr_state;
mod process;
mod random;
mod realpath;
mod refusal;
pub mod replace;
mod role;
mod row_end;
mod row_id;
mod sandbox_tests;
mod scope;
mod scoped;
mod seen;
mod settings_stamp;
mod sha;
mod solidity;
mod staff;
mod stand;
mod stored;
mod subject;
mod test_command;
mod test_folder;
mod test_path;
mod text;
mod there;
mod tool_use;
mod url_path;
mod way;
mod whole;
mod wording;
mod written;

pub use ancestry::{
    Ancestry,
    Fork,
    Holds,
};
pub use at::{
    At,
    AtError,
    Minute,
};
pub use build_machine::MachineFolder;
pub use change_notes::{
    LacksNote,
    NOTE_ASKS,
    NOTES,
};
pub use chat::{
    ChatMessage,
    ChatPerson,
    SlackConversation,
    SlackIdError,
    SlackPerson,
    SlackTime,
    SlackWorkspace,
};
pub use clock::{
    Clock,
    SystemClock,
};
pub use code_at::CodeAt;
pub use code_language::CodePath;
pub use conclusion::{
    Conclusion,
    Unconcluded,
};
pub use config::*;
pub use copy_files::{
    CopyFiles,
    Uncopied,
};
pub use deadline::Deadline;
pub use default_branch::{
    DefaultBranch,
    NamedBy,
    ORIGIN_HEAD,
    ORIGIN_UNTOLD,
};
pub use difference::{
    DifferenceId,
    DifferenceIdError,
    FindingId,
    FindingIdError,
};
pub use event::{
    ActGranted,
    ActionSummed,
    Answer,
    Answered,
    Assigned,
    Became,
    Blocker,
    Body,
    ChangeOpened,
    ChangeShown,
    Chatted,
    Created,
    Decision,
    Deployed,
    DispatchStarted,
    Dispatched,
    Event,
    EventError,
    FeatureSaid,
    Finished,
    Fix,
    Found,
    GoesOut,
    Granted,
    HelpGiven,
    Joined,
    Judged,
    KeptBack,
    LastRows,
    Late,
    Learned,
    LearnedError,
    LearnedOwed,
    Left,
    Leftover,
    LintsPassed,
    LookEnded,
    LookGiven,
    LookLater,
    LookOpened,
    LookTaken,
    LookWaits,
    Mend,
    Merged,
    MergesWithoutOwner,
    Message,
    MetEnd,
    MetSaid,
    Moved,
    Needed,
    NewsNamed,
    OwedEnd,
    OwedEnded,
    OwedItem,
    PartEnd,
    PartSeen,
    Paused,
    PieceNamed,
    Pinned,
    PlanSplit,
    PointAnswered,
    PrCoworkers,
    PrDecided,
    PrHandedUp,
    PrHeld,
    PrHelped,
    PrHolds,
    PrJoined,
    PrLinked,
    PrLook,
    PrMends,
    PrOutside,
    PrRow,
    PrRowLeft,
    PrSettled,
    PrTagged,
    PrUntagged,
    PrWentInto,
    Published,
    PushCounts,
    PushLetGo,
    Raised,
    Ran,
    Released,
    ReplyBegun,
    ReplyUndone,
    ReposAdded,
    ReposRemoved,
    Resolved,
    Resumed,
    ReviewEnded,
    ReviewOwed,
    ReviewRound,
    ReviewsJudged,
    RouteName,
    Routed,
    RowAsked,
    RowCancelled,
    RowMoved,
    RowOpened,
    RowsDesigned,
    RunGranted,
    RunOver,
    Scope,
    SeenOnce,
    Severity,
    ShapeAsked,
    ShapeSettled,
    SplitWhy,
    Standing,
    StepTaken,
    Summed,
    Tags,
    TakeSaid,
    Taken,
    TimePart,
    Titled,
    Told,
    Trigger,
    Unassigned,
    Unplaced,
    UnreadFiles,
    Verdict,
    VerdictAct,
    VersionMove,
    VersionTried,
    WentBack,
    WindowGranted,
    WordAnswered,
    Worked,
    json_lines,
};
pub use file_stamp::{
    FileStamp,
    LastChange,
};
pub use git_dir::{
    GitDir,
    Origin,
    RefFiles,
};
pub use globs::Globs;
pub use heard::{
    Seen,
    listen,
};
pub use home::Home;
pub use hook_room::HookRoom;
pub use https_address::{
    HttpsAddress,
    NoHttpsAddress,
};
pub use ids::{
    AccountNumber,
    CompanySession,
    IdError,
    MemberName,
    ProviderId,
    TaskId,
};
pub use json::StoreJson;
pub use last_test::LastTest;
pub use launchd::{
    LaunchdJob,
    Loaded,
};
pub use lenient::{
    Lenient,
    Object,
};
pub use live::Live;
pub use made::{
    LONGEST_SOURCE,
    Made,
};
pub use okapi::Okapi;
pub use orbit::Orbit;
pub use point::{
    AnsweredPoint,
    AnsweredPointError,
    Elsewhere,
    Instead,
    PointAnswer,
    PointAnswerError,
    PointId,
    PointIdError,
    PointSays,
    SaidPoint,
};
pub use pr_state::{
    PrState,
    PrStateError,
};
pub use process::{
    Attendance,
    CLAUDE_CHILD,
    CliTokens,
    Command,
    CommandRunner,
    Done,
    Env,
    Exited,
    FormerName,
    GitVersion,
    HOST_SESSION,
    HoldError,
    LauncherRecord,
    LauncherRoots,
    LeadsGroup,
    LimitWindow,
    NoGitVersion,
    NotedPrograms,
    OthersClone,
    Own,
    Owned,
    Pid,
    PlanLimit,
    Presence,
    Proc,
    ProcessStart,
    Program,
    RunError,
    SANDBOX,
    Say,
    SessionRecord,
    SessionRecords,
    Sessions,
    SessionsError,
    SharedRecord,
    StartLead,
    StartsAlone,
    SteadyGit,
    System,
    UNSTARTED,
    Wakes,
};
pub use random::{
    RANDOM,
    Random,
};
pub use realpath::Realpath;
pub use refusal::{
    Refusal,
    Refuses,
};
#[doc(hidden)]
pub use regex;
pub use replace::Replace;
pub use role::{
    ARCHITECT,
    CODE_OWNER,
    CompanyRoles,
    DEVELOPER,
    MANAGER,
    PANEL,
    PERFORMANCE_ENGINEER,
    RELEASE_OPERATOR,
    REVIEWER,
    RoleKey,
    RoleNames,
    SECURITY_AUDITOR,
    TEAM_LEAD,
    WATCHER,
};
pub use row_end::{
    AsksBy,
    MEMORY,
    RowEnd,
    RowEndError,
};
pub use row_id::{
    ChangeId,
    ChatTaskId,
    DecisionId,
    NoteId,
    QuestionId,
    ReminderId,
    RowId,
    RowIdError,
    WordId,
};
pub use sandbox_tests::{
    MAC_TESTED,
    MAC_TESTS,
    SANDBOX_TESTS,
    SANDBOX_WORDS,
};
pub use scope::{
    InScope,
    ScopeName,
    ScopePlaces,
};
pub use scoped::ScopedAnswer;
pub use seen::{
    AsSeen,
    WrittenOut,
};
pub use settings_stamp::SettingsStamp;
pub use sha::{
    NotASha,
    Sha,
    ShortSha,
};
pub use solidity::SolidityPath;
pub use staff::{
    Doing,
    DoingRoute,
    StaffList,
    StaffRoute,
    StaffRow,
};
pub use stand::{
    BeginsAnother,
    NotBegun,
    Stand,
};
pub use stored::{
    Opened,
    Shows,
    Stored,
};
pub use subject::{
    ChangeName,
    NamesChange,
    PullRequestRef,
    PushRef,
    ReleaseRef,
    Repo,
    RepoError,
    RunRef,
    Subject,
    SubjectError,
};
pub use test_command::{
    TestCommand,
    TestLanguage,
};
pub use test_folder::TestFolder;
pub use test_path::TestPath;
pub use text::{
    Beginning,
    Cell,
    EveryLine,
    Fold,
    Headed,
    Hex,
    LONGEST_TEXT,
    OneLine,
    STOPWORDS,
    TooLong,
    one_line,
};
pub use there::{
    IfThere,
    OfPath,
};
pub use tool_use::ToolUseId;
pub use url_path::{
    UrlPath,
    UrlWord,
};
pub use way::{
    EachWay,
    Way,
};
pub use whole::Whole;
pub use wording::Wording;
pub use written::named;

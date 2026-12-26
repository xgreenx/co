//! GitHub reads and writes through `gh`, each with a deadline, and the verdict carries they feed.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod act;
pub mod carry;
pub mod crowd;
pub mod github;
mod mains;

pub use act::doers::{AppSignIn, Doers};
pub use act::form::{FormError, NotAWorkflow, StartForm, WorkflowRef};
pub use act::program::{Programs, Runnable};
pub use act::{
    Act, ActError, Acting, Before, HeldBack, NotAWorkflowFile, Rules, RunApproval, Seen, TakenBack, WaitsOn,
    WorkflowFile,
};
pub use carry::{
    Carried, Carries, Carry, CarryAnswer, CarryAsk, CarryError, CarryQuestion, CarryRoute, Copies, KeptCarry, Known,
    Lent, Lines, Measured, News, NoCarry, Recorder, SecondLook, Step, TellsCompares, Untold,
};
pub use co_core::Conclusion;
pub use github::actions::{
    ActionsRun, Annotation, AnnotationLevel, Issue, IssueText, JobAttempt, Landed, RunEvent, RunStand, RunStatus,
    WorkflowRun,
};
pub use github::acts::{Asset, Placed, Publication, Release, Waiting};
pub use github::again::AskAgain;
pub use github::ancestry::{Ancestry, Fork, Holds};
pub use github::answers::{Answers, Unread};
pub use github::beside::Beside;
pub use github::by_daemon::{DaemonReads, GitHubReadRoute, Named, NoRefName, PLACE, Read, RefName, Told};
pub use github::checkout::{FetchesMain, Git, GitReads};
pub use github::commit::{Commit, CommitError};
pub use github::connection::{ConnectionError, Connections, Reach};
pub use github::counts::{Counted, Counts, Limit, Limits, Part, Payer, Route, Times};
pub use github::error::{Cause, GitHubError};
pub use github::gate::{Ended, Gate, NO_MACHINE, Tested};
pub use github::gh::{COMPARE_FILES, Gh, PR_FILES};
pub use github::login::Login;
pub use github::login_file::LoginFile;
pub use github::merging::Merging;
pub use github::mirror::{Brought, FetchLogin, Mirror, Mirrors, Refs, Source};
pub use github::object::{GitObject, GitObjectError, GitObjects, TreeEntry};
pub use github::pause::Quota;
pub use github::pull_request::{
    Activity, Asked, Association, Base, CheckStands, Checks, Ci, Compare, FileDiff, GitHubReview, Head, HeadCheck,
    Headline, Look, MergeMethod, MergeMethods, MergeState, Merged, Note, OpenPull, Opened, Outcome, PinState, PostId,
    PrText, PullRequest, RequiredChecks, SearchHit, SearchKind, Settlement, Tips, Title, WrittenBy,
};
pub use github::reader::ReadTokens;
pub use github::record::{Found, HeadRecord, HeadRun, Push, PushKind, RequiredRun, Unproven};
pub use github::state::{MergeStatus, ReviewDecision, ReviewState, RollupState};
pub use github::touched::{Committed, Touched};
pub use github::work::Work;
pub use github::{ByPr, GitHub};
pub use mains::MainRow;

//! The names the company's crates share: roles, and the members that are no role's.

pub use crate::company::PANEL;

/// The role that runs the company for the owner.
pub const MANAGER: &str = "manager";
/// The role that runs a task's rounds and merges.
pub const TEAM_LEAD: &str = "team-lead";
/// The role that writes code and reviews a peer's.
pub const DEVELOPER: &str = "developer";
/// The role that cuts releases and rolls them out.
pub const RELEASE_OPERATOR: &str = "release-operator";
/// The role that owns a task's design.
pub const ARCHITECT: &str = "architect";
/// The role that reviews for funds, keys and outside input.
pub const SECURITY_AUDITOR: &str = "security-auditor";
/// The role that reviews hot paths and limits.
pub const PERFORMANCE_ENGINEER: &str = "performance-engineer";
/// The address of whichever developer reviews next.
pub const REVIEWER: &str = "reviewer";
/// The role that owns a repo's code where no task does.
pub const CODE_OWNER: &str = "code-owner";
/// co-watch, as a message's sender.
pub const WATCHER: &str = "co-watch";

//! A small company's roles: its `build/roles.toml`, its `docs/org.md` and a page of its personality.

/// The developer's role, the personality pin and the common reads.
pub const ROLES: &str = include_str!("../tests/fixtures/roles/roles.toml");
/// The reviewer's role, which the positions table's developer row names.
pub const REVIEWER: &str = include_str!("../tests/fixtures/roles/reviewer.toml");
/// A positions table whose developer row names `developer` and `reviewer`.
pub const ORG: &str = include_str!("../tests/fixtures/roles/org.md");
/// `roles/THINKING.md`: a one-page section, a deeper one and a rule after them.
pub const THINKING: &str = include_str!("../tests/fixtures/roles/THINKING.md");

//! A product's code and the playbook that quotes it.

/// The product's `src/lib.rs`.
pub const LIB: &str = include_str!("../tests/fixtures/knowledge/lib.rs.txt");
/// The product's playbook, whose quotes [`LIB`] holds.
pub const BOOK: &str = include_str!("../tests/fixtures/knowledge/playbook.md");

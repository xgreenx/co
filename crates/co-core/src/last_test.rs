//! What the newest run of some tests says of the files that it went over.

/// How the newest run of some tests ended, by the run's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastTest {
    /// It passed.
    Passed(u64),
    /// It failed.
    Failed(u64),
    /// Nobody knows: the record of this run, which is newer than each known end, does not read or is gone.
    Unknown(u64),
}

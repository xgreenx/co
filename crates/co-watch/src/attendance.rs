//! What each standing member does now, for the duties that tell of it.

use co_core::{
    Refusal,
    StaffRow,
};

/// Where a duty reads what each standing member does now.
pub trait Attendance: Send + 'static {
    /// A row for each standing member.
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal>;
}

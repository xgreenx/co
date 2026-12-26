//! Names a test gives by hand.

use co_core::{
    CompanySession,
    MemberName,
};

/// `name` as a member's name; a spelling no member has ends the test.
pub fn member_name(name: &str) -> MemberName {
    name.parse().unwrap_or_else(|e| panic!("{e}"))
}

/// `id` as a company session; a spelling none has ends the test.
pub fn company_session(id: &str) -> CompanySession {
    id.parse().unwrap_or_else(|e| panic!("{e}"))
}

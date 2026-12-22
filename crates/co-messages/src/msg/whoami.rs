//! `msg.whoami`: the member the daemon takes the caller for, so a `co msg` command knows whose mail it reads before it
//! asks for it, and which commands the daemon serves for that member.

use co_core::Refusal;

use crate::answer::{Answer, Asking};
use crate::envelope::WhoamiRoute;

/// Answers `msg.whoami` with the member [`crate::answer::Identify`] named for the request.
#[derive(Clone, Copy, Debug, Default)]
pub struct Whoami;

impl Answer<WhoamiRoute> for Whoami {
    /// The caller's name on the staff, its roster id and the session it asks in.
    fn answer(&self, asking: &Asking, (): ()) -> Result<Asking, Refusal> {
        Ok(asking.clone())
    }
}

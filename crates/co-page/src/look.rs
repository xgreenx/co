//! `page.look`: how the owner's page draws and names the company.

use co_core::daemon::{Route, Serves};
use co_core::{Build, Refusal};
use co_shown::PageLook;

/// `page.look`: the creature and the emblem of each role, and the name of each orbit.
pub struct LookRoute;

impl Route for LookRoute {
    const NAME: &'static str = "page.look";
    type Ask = ();
    type Answer = PageLook;
    const WRITES: bool = false;
}

/// The `page.look` route's handler.
pub struct Looks {
    /// The settings, read at each ask.
    pub build: Build,
}

impl Serves for Looks {
    type Route = LookRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<PageLook, Refusal> {
        Ok(PageLook::of(&self.build)?)
    }
}

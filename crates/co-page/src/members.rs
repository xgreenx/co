//! `page.members`: who is on the staff, and what each member does now.

use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{At, MemberName, Presence, Refusal, StaffRoute, StaffRow};
use co_shown::{Line, PageScreen, Screens};
use serde::{Deserialize, Serialize};

/// `page.members`: the standing members, by role then name.
pub struct MembersRoute;

impl Route for MembersRoute {
    const NAME: &'static str = "page.members";
    type Ask = ();
    type Answer = Crew;
    const WRITES: bool = false;
}

/// The standing members.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crew {
    /// They, by role then name.
    pub members: Vec<Member>,
}

/// A member now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Its name.
    pub name: MemberName,
    /// Its role; none where the page may not show the text.
    pub role: Option<Line>,
    /// What it does.
    pub state: Presence,
    /// Since when it works or idles; none in any other state, and where its session does not say.
    pub since: Option<At>,
}

/// The `page.members` route's handler, over the handler of the staff list.
pub struct Crews<S> {
    /// Where the staff list comes from.
    pub staff: S,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
}

impl<S: Serves<Route = StaffRoute>> Serves for Crews<S> {
    type Route = MembersRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Crew, Refusal> {
        let screen = self.screens.screen()?;
        let list = self.staff.serve(()).map_err(|error| Refusal::new(error.to_string()))?;
        Ok(Crew {
            members: list.staff.iter().filter_map(|row| Member::of(row, &screen)).collect(),
        })
    }
}

impl Member {
    /// The member of `row`; none for one whose name or role names what the page never shows.
    fn of(row: &StaffRow, screen: &PageScreen) -> Option<Member> {
        if screen.names([row.name.as_str(), row.role.as_str()], &[]) {
            return None;
        }
        Some(Member {
            name: row.name.parse().ok()?,
            role: Line::of(&row.role, screen, &[]).ok(),
            state: row.state,
            since: row.since,
        })
    }
}

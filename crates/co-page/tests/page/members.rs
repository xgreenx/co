//! `page.members`: what it says of each member, and what it keeps off the page.

use std::fs;
use std::sync::Arc;

use co_core::daemon::Serves;
use co_core::{Build, Presence, Refusal, StaffList, StaffRoute, StaffRow};
use co_page::members::{Crew, Crews, Member};
use co_shown::Line;
use tempfile::TempDir;

use crate::day::{LIST, Listed};

/// A staff list that stands.
#[derive(Clone, Default)]
pub(crate) struct Staff(pub(crate) Vec<StaffRow>);

impl Serves for Staff {
    type Route = StaffRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<StaffList, Refusal> {
        Ok(StaffList {
            v: StaffList::VERSION,
            staff: self.0.clone(),
        })
    }
}

/// The route over `staff` and the list of what the page never shows, in a build folder of its own.
fn page(staff: Vec<StaffRow>) -> (TempDir, Crews<Staff>) {
    let build = tempfile::tempdir().expect("a folder");
    fs::write(build.path().join("page.toml"), LIST).expect("a list");
    let crews = Crews {
        staff: Staff(staff),
        screens: Arc::new(Listed(Build::at(build.path()))),
    };
    (build, crews)
}

pub(crate) fn row(name: &str, role: &str) -> StaffRow {
    StaffRow {
        session: "local_0c1d".into(),
        name: name.into(),
        role: role.into(),
        hired: "2026-12-01T09:00:00+00:00".into(),
        state: Presence::Down,
        since: None,
        unread: 3,
        woke: None,
        limits: vec!["takes no reviews (until T-0008 is done)".into()],
    }
}

/// A member goes out with its name, role, state and the moment that began, and with nothing else of the staff list.
/// Break: answer the staff list itself, and the session id, the unread count and the limits go out.
#[test]
fn a_member_shows_its_name_role_and_state_since_when_and_no_more() {
    let working = StaffRow {
        state: Presence::Working,
        since: Some("2026-12-18T09:30:00+00:00".parse().expect("a moment")),
        ..row("dev-1", "developer")
    };
    let (_build, crews) = page(vec![working, row("lead-1", "team-lead")]);

    let crew = crews.serve(()).expect("an answer");

    assert_eq!(
        serde_json::to_string(&crew).expect("a text"),
        concat!(
            r#"{"members":[{"name":"dev-1","role":"developer","state":"working","since":"2026-12-18T09:30:00+00:00"},"#,
            r#"{"name":"lead-1","role":"team-lead","state":"down","since":null}]}"#
        )
    );
}

/// A member whose role names what the page never shows is left out whole. A role's markup stays as text, and a mark
/// that turns text around goes. Break: judge the role alone, and the member goes out without one.
#[test]
fn a_member_that_names_a_listed_task_is_left_out() {
    let (_build, crews) = page(vec![
        row("dev-1", "developer of T-0008"),
        row("dev-2", "developer of T\u{200b}-0008"),
        row("dev-3", "<b>developer\u{202e}</b>"),
    ]);

    let Crew { members } = crews.serve(()).expect("an answer");

    let shown: Vec<(&str, Option<&str>)> = members
        .iter()
        .map(|Member { name, role, .. }| (name.as_str(), role.as_ref().map(Line::as_str)))
        .collect();
    assert_eq!(shown, [("dev-3", Some("<b>developer</b>"))]);
}

/// Without the list the route refuses. Break: answer before the judge is asked for.
#[test]
fn no_list_no_members() {
    let (build, crews) = page(vec![row("dev-1", "developer")]);
    fs::remove_file(build.path().join("page.toml")).expect("the list goes");

    assert!(crews.serve(()).is_err());
}

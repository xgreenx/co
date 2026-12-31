//! Lines of the staff log, each without its line end, as the store writes them.

use co_store::{
    log::LogRow as _,
    roster::{
        CLAUDE,
        Change,
        Rest,
    },
};

/// A noon, since when a member rests.
pub const NOON: &str = "2026-12-17T12:00:00+00:00";

/// The rest that a manager put `name` to at `since`, for a test.
pub fn rest(name: &str, since: &str) -> Rest {
    Rest {
        at: since.parse().expect("a moment"),
        name: name.to_owned(),
        by: "local_manager".to_owned(),
        why: "a test".to_owned(),
        size: None,
    }
}

/// `session` hired at `at` as `name` in `role`, in Claude Code.
pub fn hired(at: &str, session: &str, name: &str, role: &str) -> String {
    Change::Hired {
        at: at.parse().expect("a moment"),
        session: session.to_owned(),
        name: name.to_owned(),
        role: role.to_owned(),
        harness: CLAUDE.to_owned(),
    }
    .written()
}

/// `name` fired at `at`.
pub fn fired(at: &str, name: &str) -> String {
    Change::Fired {
        at: at.parse().expect("a moment"),
        name: name.to_owned(),
    }
    .written()
}

/// The staff of [`crate::tasks::TaskFolder::staffed`]'s task with nobody left at work who may lead it: its developer left,
/// and its team lead and its manager rest.
pub fn nobody_at_work() -> Vec<String> {
    let mut staff = vec![
        hired(NOON, "local_developer", "dry-developer", "developer"),
        fired(NOON, "dry-developer"),
    ];
    for role in ["team-lead", "manager"] {
        let name = format!("dry-{role}");
        staff.push(hired(NOON, &format!("local_{role}"), &name, role));
        staff.push(Change::Rest(rest(&name, NOON)).written());
    }
    staff
}

/// The owner's stop of all work at `at`, which its prompt `entry` says in `words`.
pub fn held(at: &str, entry: &str, words: &str) -> String {
    Change::Held {
        at: at.parse().expect("a moment"),
        entry: entry.to_owned(),
        words: words.to_owned(),
        except: Default::default(),
    }
    .written()
}

/// The end of the owner's stop at `at`, which its prompt `entry` says in `words`.
pub fn lifted(at: &str, entry: &str, words: &str) -> String {
    Change::Lifted {
        at: at.parse().expect("a moment"),
        entry: entry.to_owned(),
        words: words.to_owned(),
        stops: None,
    }
    .written()
}

/// A change as the log holds it.
trait Written {
    fn written(&self) -> String;
}

impl Written for Change {
    fn written(&self) -> String {
        self.line().expect("a line")
    }
}

//! Lines of the staff log, each without its line end, as the store writes them.

use co_store::{
    log::LogRow as _,
    roster::{
        CLAUDE,
        Change,
    },
};

/// `session` hired at `at` as `name` in `role`, in Claude Code.
pub fn hired(at: &str, session: &str, name: &str, role: &str) -> String {
    line(&Change::Hired {
        at: at.parse().expect("a moment"),
        session: session.to_owned(),
        name: name.to_owned(),
        role: role.to_owned(),
        harness: CLAUDE.to_owned(),
    })
}

/// `name` fired at `at`.
pub fn fired(at: &str, name: &str) -> String {
    line(&Change::Fired {
        at: at.parse().expect("a moment"),
        name: name.to_owned(),
    })
}

/// The owner's stop of all work at `at`, which its prompt `entry` says in `words`.
pub fn held(at: &str, entry: &str, words: &str) -> String {
    line(&Change::Held {
        at: at.parse().expect("a moment"),
        entry: entry.to_owned(),
        words: words.to_owned(),
        except: Default::default(),
    })
}

/// The end of the owner's stop at `at`, which its prompt `entry` says in `words`.
pub fn lifted(at: &str, entry: &str, words: &str) -> String {
    line(&Change::Lifted {
        at: at.parse().expect("a moment"),
        entry: entry.to_owned(),
        words: words.to_owned(),
        stops: None,
    })
}

fn line(change: &Change) -> String {
    change.line().expect("a line")
}

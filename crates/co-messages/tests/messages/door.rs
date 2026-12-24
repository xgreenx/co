//! What a browser at the door of the owner's page says of itself, and the company behind the door.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use co_core::{Clock, Refusal};
use co_fixtures::member_name;
use co_messages::answer::Asking;
use co_messages::door::{BrowserLabel, Chats, EntryCode};
use co_messages::members::{Reach, Staff};
use co_session::prompt::Prompted;
use co_store::roster::Directory;
use jiff::Timestamp;

pub(crate) const BOSS: &str = "local_boss";
pub(crate) const DEV: &str = "local_dev";

/// A clock the test moves.
pub(crate) struct Hands(pub(crate) Mutex<Timestamp>);

impl Clock for Hands {
    fn now(&self) -> Timestamp {
        *self.0.lock().expect("the clock")
    }
}

/// The company: one manager, one developer, and what a person typed to each.
#[derive(Default)]
pub(crate) struct Office(Mutex<BTreeMap<String, Vec<Prompted>>>);

impl Staff for Office {
    fn reach(&self) -> Result<Reach, Refusal> {
        Ok(Reach {
            directory: Arc::new(Directory {
                roles: BTreeMap::from([("manager".to_owned(), BTreeSet::from([BOSS.to_owned()]))]),
                ..Directory::default()
            }),
        })
    }
}

impl Office {
    /// Puts a prompt of `words` into `member`'s conversation, sent at `at`.
    pub(crate) fn said(&self, member: &str, words: &str, person: bool, at: Timestamp) {
        let prompt = Prompted {
            uuid: "u-1".to_owned(),
            at: SystemTime::from(at),
            person,
            words: words.to_owned(),
            cwd: String::new(),
        };
        let mut typed = self.0.lock().expect("the chats");
        typed.entry(member.to_owned()).or_default().push(prompt);
    }
}

impl Chats for Office {
    fn typed(&self, member: &str) -> Result<Vec<Prompted>, Refusal> {
        let typed = self.0.lock().expect("the chats");
        Ok(typed.get(member).cloned().unwrap_or_default())
    }
}

pub(crate) fn label(text: &str) -> BrowserLabel {
    text.parse().expect("a browser's name")
}

pub(crate) fn asking(member: &str) -> Asking {
    Asking {
        name: member_name("me"),
        member: member.parse().expect("a session"),
        session: member.parse().expect("a session"),
    }
}

/// Break: take any text, and a browser's claim writes a line of its own into a manager's terminal.
#[test]
fn a_claim_of_a_browser_is_short_and_plain() {
    for text in [
        "",
        " Safari",
        "Safari\n",
        "Safari\u{202e}",
        "\u{1b}[2J",
        &"a".repeat(61),
    ] {
        assert!(text.parse::<BrowserLabel>().is_err(), "{text:?}");
    }
    for text in ["K7P4Q2M", "K7P4-Q2M1", "K7P4--Q2MX", "K7-P4Q2MX", "K7P4 Q2MX"] {
        assert!(text.parse::<EntryCode>().is_err(), "{text:?}");
    }
    let code: EntryCode = "k7p4q2mx".parse().expect("a code");
    assert_eq!(code.to_string(), "K7P4-Q2MX");
}

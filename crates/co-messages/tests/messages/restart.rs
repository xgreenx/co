//! A route that only reads, cut after its ask by a daemon restart (`co update` restarts the daemon under every
//! member's commands), is asked again once the daemon is back.

use std::{
    thread::{
        self,
        JoinHandle,
    },
    time::Duration,
};

use co_core::{
    At,
    company::OWNER,
    daemon::{
        Route,
        Socket,
        ask,
    },
};
use co_fixtures::{
    daemon::Played,
    member_name,
};
use co_messages::{
    envelope::{
        Received,
        ShowRoute,
        StandsRoute,
    },
    messages::record::Sent,
    queue::{
        Item,
        OpenRoute,
    },
};
use co_store::roster::Directory;
use serde::Serialize;

use crate::messages::id;

/// How long each ask waits for its answer.
const DEADLINE: Duration = Duration::from_secs(10);

/// A daemon the test plays on a real socket, restarted once: the first takes an ask whole and ends without an answer;
/// the second, bound under the same name, answers.
struct Restarting {
    played: Played,
}

impl Restarting {
    fn socket(&self) -> Socket {
        self.played.socket()
    }

    /// The restart: the first daemon, bound before this returns, closes the call after its whole ask; the second
    /// answers `answer`. Joined, the routes each was asked.
    fn serve<A: Serialize + Send + 'static>(&self, answer: A) -> JoinHandle<[String; 2]> {
        let path = self.played.path();
        let first = Played::bind(&path);
        thread::spawn(move || {
            let (cut, one) = Played::take(&first);
            // The daemon's process ends: its socket's file stays until the next one replaces it.
            drop((cut, first));
            let second = Played::bind(&path);
            let (stream, two) = Played::take(&second);
            Played::answer(&stream, &answer);
            [one, two]
        })
    }
}

fn at() -> At {
    "2026-12-18T18:40:19+00:00".parse().expect("a moment")
}

/// Break: `OpenRoute::WRITES` true; every forward command's queue check refuses as lost.
#[test]
fn a_queue_read_a_restart_cuts_after_its_ask_is_asked_again() {
    let daemon = Restarting {
        played: Played::new(),
    };
    let open = vec![Item::Ask {
        id: id("M-202131"),
        from: member_name("lead-2"),
        at: at(),
        review: None,
        left: Vec::new(),
    }];
    let restart = daemon.serve(open.clone());
    let answer = ask::<OpenRoute>(&daemon.socket(), &(), DEADLINE)
        .expect("the restarted daemon answers");
    assert_eq!(answer, open);
    assert_eq!(
        restart.join().expect("the daemon ran"),
        [OpenRoute::NAME, OpenRoute::NAME]
    );
}

/// Break: `ShowRoute::WRITES` true; `co msg show` refuses as lost.
#[test]
fn a_shown_message_a_restart_cuts_after_its_ask_is_asked_again() {
    let daemon = Restarting {
        played: Played::new(),
    };
    let sent = Sent {
        id: id("M-202131"),
        at: at(),
        sender: "local_lead".into(),
        name: "lead-2".into(),
        to: vec!["local_dev".into()],
        address: "local_dev".into(),
        text: "Which base?".into(),
        meeting: None,
        notice: false,
        no_deadline: false,
        answer: false,
        reply: None,
        asks_back: false,
        acts: Vec::new(),
        files: Vec::new(),
        moved_from: None,
        follows: None,
        offer: false,
        wake: None,
        about: None,
        from: None,
        teller: None,
    };
    let shown =
        Received::of(&sent, &Directory::default()).expect("a message a session receives");
    let restart = daemon.serve(shown.clone());
    let answer = ask::<ShowRoute>(&daemon.socket(), &sent.id, DEADLINE)
        .expect("the restarted daemon answers");
    assert_eq!(answer, shown);
    assert_eq!(
        restart.join().expect("the daemon ran"),
        [ShowRoute::NAME, ShowRoute::NAME]
    );
}

/// Break: `StandsRoute::WRITES` true; `co msg inbox` and `co msg wait` refuse as lost before their own output.
#[test]
fn a_stands_read_a_restart_cuts_after_its_ask_is_asked_again() {
    let daemon = Restarting {
        played: Played::new(),
    };
    let hold = Some(format!("{OWNER} holds the staff until 19:00"));
    let restart = daemon.serve(hold.clone());
    let answer = ask::<StandsRoute>(&daemon.socket(), &(), DEADLINE)
        .expect("the restarted daemon answers");
    assert_eq!(answer, hold);
    assert_eq!(
        restart.join().expect("the daemon ran"),
        [StandsRoute::NAME, StandsRoute::NAME]
    );
}

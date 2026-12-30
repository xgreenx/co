//! Members stuck at a question: when a note goes out, to whom, and what it says of the call.

use std::{
    fs,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    At,
    Presence,
    Refusal,
    StaffRow,
};
use co_messages::messages::room::Part;
use co_session::transcript::Transcript;
use co_watch::{
    attendance::Attendance,
    duty::{
        Duty as _,
        Passed,
    },
    safeguards::{
        Row,
        Staffed,
    },
    stuck::Stuck,
};
use tempfile::TempDir;

use crate::duties::Desk;

const MEMBER: &str = "local_peer";
/// The call that waits: a word of its arguments that no note may repeat, and a program set apart by its folder.
const CALL: &str = r#"{"type":"assistant","message":{"id":"msg_1","content":[{"type":"tool_use","id":"t-1","name":"Bash","input":{"command":"cd /work && TOKEN=hushed /usr/bin/git push hushed | tee log && git log; KEYS=(hushed other) make; [[ $A =~ ^(one|hushed)$ ]]"}}]}}"#;

/// The staff as a test sets it.
#[derive(Clone, Default)]
struct Members {
    rows: Arc<Mutex<Vec<StaffRow>>>,
    /// Who runs the open rows of [`MEMBER`].
    leads: Vec<&'static str>,
    folder: Option<Arc<TempDir>>,
}

impl Attendance for Members {
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal> {
        Ok(self.rows.lock().unwrap().clone())
    }
}

impl Staffed for Members {
    fn transcripts(&self) -> Vec<(String, Transcript)> {
        let folder = self.folder.iter();
        folder
            .map(|folder| {
                (
                    "dry-peer".to_owned(),
                    Transcript::at(folder.path().join("t.jsonl")),
                )
            })
            .collect()
    }

    fn rows(&self, member: &str) -> Vec<Row> {
        assert_eq!(member, "dry-peer");
        let row = |lead: &&str| Row {
            task: "T-0001".into(),
            row: "A".into(),
            lead: (*lead).to_owned(),
        };
        self.leads.iter().map(row).collect()
    }
}

/// A desk with one member and the duty over it.
struct Window {
    desk: Desk,
    members: Members,
    duty: Stuck<Members, Members>,
}

impl Window {
    fn of(leads: &[&'static str], transcript: Option<&str>) -> Window {
        let desk = Desk::planned(&[]);
        desk.hire(MEMBER, "dry-peer", "developer");
        let folder = transcript.map(|text| {
            let folder = tempfile::tempdir().unwrap();
            fs::write(folder.path().join("t.jsonl"), format!("{text}\n")).unwrap();
            Arc::new(folder)
        });
        let members = Members {
            rows: Arc::default(),
            leads: leads.to_vec(),
            folder,
        };
        let duty = Stuck {
            attendance: members.clone(),
            staff: members.clone(),
            room: Arc::clone(&desk.room),
            due: None,
        };
        Window {
            desk,
            members,
            duty,
        }
    }

    /// The member stands in `state` since `since`.
    fn stands(&self, state: Presence, since: Option<&str>) {
        *self.members.rows.lock().unwrap() = vec![StaffRow {
            session: MEMBER.into(),
            name: "dry-peer".into(),
            role: "developer".into(),
            hired: "2026-12-01".into(),
            state,
            since: since.map(|at| at.parse::<At>().unwrap()),
            unread: 6,
            woke: None,
            limits: Vec::new(),
            older_settings: false,
        }];
    }

    /// One turn at `now`: whom it told, and the words.
    fn turn(&mut self, now: &str) -> Vec<(String, String)> {
        self.desk.at(now);
        let passed = Arc::clone(&self.desk.duties).turn(&mut self.duty);
        let Passed::Told(ids) = passed else {
            panic!("the turn did not run: {passed:?}")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        sent.map(|sent| (sent.address, sent.text)).collect()
    }

    /// Whom a turn at `now` told.
    fn told(&mut self, now: &str) -> Vec<String> {
        self.turn(now).into_iter().map(|(to, _)| to).collect()
    }
}

/// Break: tell at once, tell at each pass, or leave out the time the next pass comes.
#[test]
fn a_question_is_told_once_when_it_stood_five_minutes() {
    let mut window = Window::of(&["dry-team-lead"], Some(CALL));
    let none: [(String, String); 0] = [];
    window.stands(Presence::Stuck, Some("2026-12-18T10:00:00+00:00"));
    assert_eq!(window.turn("2026-12-18T10:04:00Z"), none);
    let now = "2026-12-18T10:04:00Z".parse().unwrap();
    assert_eq!(window.duty.every(now), Duration::from_secs(60));

    let text = "**dry-peer is stuck at a question in its own window since 2026-12-18 10:00 UTC** and goes on only once a \
                person answers it there. It holds up a call of Bash that names `git`, `tee`, `make`. Unread there: 6.";
    let told = ["dry-team-lead", "manager"].map(|to| (to.to_owned(), text.to_owned()));
    assert_eq!(window.turn("2026-12-18T10:05:00Z"), told);
    assert_eq!(window.turn("2026-12-18T10:30:00Z"), none);

    window.stands(Presence::Working, Some("2026-12-18T10:31:00+00:00"));
    assert_eq!(window.turn("2026-12-18T10:31:00Z"), none);
    window.stands(Presence::Stuck, Some("2026-12-18T10:32:00+00:00"));
    assert_eq!(window.turn("2026-12-18T10:33:00Z"), none);
    assert_eq!(
        window.told("2026-12-18T10:37:00Z").len(),
        2,
        "a second question is news"
    );
}

/// Break: forget what was told once the member is at work, and each turn of another session of its brings the note anew.
#[test]
fn a_question_that_outlasts_another_session_s_turn_is_told_once() {
    let mut window = Window::of(&["dry-team-lead"], Some(CALL));
    let since = "2026-12-18T10:00:00+00:00";
    window.stands(Presence::Stuck, Some(since));
    assert_eq!(window.told("2026-12-18T10:06:00Z").len(), 2);
    window.stands(Presence::Working, Some("2026-12-18T10:07:00+00:00"));
    assert_eq!(window.told("2026-12-18T10:07:00Z"), Vec::<String>::new());
    window.stands(Presence::Stuck, Some(since));
    assert_eq!(window.told("2026-12-18T10:08:00Z"), Vec::<String>::new());
}

/// Break: tell of an idle member, or of one at work on a long call.
#[test]
fn a_member_at_rest_or_at_work_is_not_stuck() {
    let mut window = Window::of(&["dry-team-lead"], Some(CALL));
    for state in [
        Presence::Working,
        Presence::Idle,
        Presence::Headless,
        Presence::Down,
        Presence::Off,
    ] {
        window.stands(state, Some("2026-12-18T10:00:00+00:00"));
        assert_eq!(
            window.told("2026-12-18T12:00:00Z"),
            Vec::<String>::new(),
            "{state}"
        );
    }
}

/// Break: send a note to the stuck member, or none where it leads its own rows or holds none.
#[test]
fn the_manager_hears_where_nobody_else_leads_and_with_no_call_to_name() {
    for leads in [&["dry-peer"][..], &[]] {
        let mut window = Window::of(leads, None);
        window.stands(Presence::Stuck, None);
        let [(to, text)] = window.turn("2026-12-18T10:00:00Z").try_into().unwrap();
        assert_eq!(to, "manager");
        assert_eq!(
            text,
            "**dry-peer is stuck at a question in its own window** and goes on only once a person answers it there. \
             Unread there: 6."
        );
    }
}

/// Break: leave out the duty's news, and a question that comes while the duty sleeps is found a day later.
#[test]
fn a_change_of_a_session_wakes_the_duty() {
    let window = Window::of(&[], None);
    let mut news = window.duty.news().unwrap().unwrap();
    let (woke, wakes) = mpsc::channel();
    let waiting = thread::spawn(move || {
        news.wait().unwrap();
        woke.send(()).unwrap();
    });
    window.desk.room.moved(Part::Staff);
    wakes
        .recv_timeout(Duration::from_secs(30))
        .expect("a changed session wakes the duty");
    waiting.join().unwrap();
}

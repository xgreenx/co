//! `page.stumble` over a company's settings and its mailroom.

use std::{
    fs,
    num::NonZeroU32,
    sync::Arc,
};

use co_core::{
    Build,
    Clock as _,
    StaffLimits,
    daemon::Serves as _,
};
use co_fixtures::{
    clock::Hands,
    settings::settings,
    tasks::TaskFolder,
};
use co_messages::{
    button::Sent,
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        room::Room,
    },
    msg::notices::WatcherSends,
    word::Word,
};
use co_page::stumble::{
    Engine,
    ErrorName,
    Pressed,
    Says,
    Spot,
    Stumble,
    Stumbled,
    Stumbles,
    Why,
};
use co_store::store::Store;
use tempfile::TempDir;

/// A company whose `page.toml` names somebody or nobody, and its daemon's folder.
struct Desk {
    room: Arc<Room>,
    sends: WatcherSends,
    folder: TempDir,
    _tasks: TaskFolder,
}

impl Desk {
    fn open(page: &str) -> Desk {
        let tasks = TaskFolder::open();
        tasks.staffed();
        let store = Arc::new(Store::folder(tasks.root().to_owned()));
        let folder = tempfile::tempdir().expect("a folder");
        fs::write(folder.path().join("page.toml"), page).expect("the settings");
        let clock = Hands::at("2026-05-04T12:00:00Z".parse().expect("a moment"));
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let mailroom = Mailroom::start(
            &folder.path().join("messages"),
            &history,
            clock.now().into(),
        );
        let room = Arc::new(Room::of(mailroom.expect("a start")));
        let sends = WatcherSends {
            room: Arc::clone(&room),
            staff: Arc::clone(store.reading()) as Arc<_>,
            clock: Arc::new(clock),
            settings: settings(StaffLimits::default()),
        };
        Desk {
            room,
            sends,
            folder,
            _tasks: tasks,
        }
    }

    /// The handler of a daemon that starts now.
    fn daemon(&self) -> Stumbles {
        Stumbles::of(
            Build::at(self.folder.path()),
            self.sends.clone(),
            self.folder.path(),
        )
    }

    /// What `daemon` tells of `stumbles` in the page of the commit that `digit` fills; none where it tells nothing.
    fn told(
        &self,
        daemon: &Stumbles,
        digit: &str,
        stumbles: Vec<Stumble>,
    ) -> Option<String> {
        let id = self.room.read(|mailroom| mailroom.next_id());
        let commit = digit.repeat(40).parse().expect("a commit");
        let stumbled = Stumbled {
            commit,
            engine: Some(Engine::WebKit),
            stumbles,
        };
        daemon.serve(stumbled).expect("an answer");
        let next = self.room.read(|mailroom| mailroom.next_id());
        (next != id).then(|| self.room.logged(id).text)
    }
}

fn error(line: u32) -> Stumble {
    let file = "space/hands.js".to_owned();
    Stumble::Error {
        name: Some(ErrorName::TypeError),
        at: Some(Spot {
            file,
            line,
            column: 7,
        }),
        times: NonZeroU32::MIN,
    }
}

fn slow(press: Pressed) -> Stumble {
    Stumble::Slow {
        press,
        ms: 2400,
        times: NonZeroU32::MIN,
    }
}

const NAMED: &str = "unnamed = []\nstumbles = \"dry-developer\"\n";

/// Breaks: tell a place again at the next report, forget what was told when the daemon starts, or keep it for the next
/// commit.
#[test]
fn a_place_is_told_once_in_a_commit() {
    let desk = Desk::open(NAMED);
    let daemon = desk.daemon();
    let first = desk
        .told(&daemon, "1", vec![error(210)])
        .expect("a message");
    assert!(
        first.contains("space/hands.js:210:7") && first.contains("TypeError"),
        "{first}"
    );
    assert!(
        first.contains("1111111") && first.contains("WebKit"),
        "{first}"
    );
    assert_eq!(desk.told(&daemon, "1", vec![error(210)]), None);
    let second = desk
        .told(&daemon, "1", vec![error(210), error(9)])
        .expect("a message");
    assert!(
        second.contains(":9:7") && !second.contains(":210:7"),
        "{second}"
    );

    let again = desk.daemon();
    assert_eq!(
        desk.told(&again, "1", vec![error(210), error(9)]),
        None,
        "a daemon that starts again"
    );
    assert!(
        desk.told(&again, "2", vec![error(210)]).is_some(),
        "another commit"
    );
}

/// Breaks: count slow presses as any other place, and they leave no room for an error; or tell without end.
#[test]
fn slow_presses_leave_room_for_errors_and_a_commit_has_ten_places() {
    let desk = Desk::open(NAMED);
    let daemon = desk.daemon();
    let presses = [Pressed::Press, Pressed::Ask, Pressed::Word].map(slow);
    let told = desk
        .told(&daemon, "1", presses.to_vec())
        .expect("a message");
    assert_eq!(told.matches("slow answer").count(), 2, "{told}");
    let told = desk
        .told(&daemon, "1", (1..=20).map(error).collect())
        .expect("a message");
    assert_eq!(told.matches("\n- ").count(), 8, "{told}");
    assert!(told.contains("No further place"), "{told}");
    assert_eq!(desk.told(&daemon, "1", vec![error(30)]), None);
}

/// Breaks: tell a press without an answer by its kind alone; or take two reasons for one place.
#[test]
fn a_press_without_an_answer_is_told_with_its_form_and_reason() {
    let desk = Desk::open(NAMED);
    let daemon = desk.daemon();
    let unanswered = |why| Stumble::Unanswered {
        press: Pressed::Ask,
        says: Some(Says::Assign),
        why,
        times: NonZeroU32::MIN,
    };
    let told = desk
        .told(&daemon, "1", vec![unanswered(Why::Unfit)])
        .expect("a message");
    assert!(
        told.contains("\n- no answer to Ask of Assign, the server could not read it ×1"),
        "{told}"
    );
    let told = desk.told(
        &daemon,
        "1",
        vec![unanswered(Why::Unfit), unanswered(Why::Lost)],
    );
    let told = told.expect("another reason");
    assert!(
        told.contains("the connection broke") && !told.contains("could not read"),
        "{told}"
    );
}

/// Break: tell the managers where the settings name nobody.
#[test]
fn a_company_that_names_nobody_is_told_nothing() {
    let desk = Desk::open("unnamed = []\n");
    assert_eq!(desk.told(&desk.daemon(), "1", vec![error(1)]), None);
}

/// Breaks: look for WebKit first, or for a browser's own name.
#[test]
fn a_browser_is_told_by_what_draws_its_pages() {
    let webkit = "AppleWebKit/605.1.15 (KHTML, like Gecko)";
    for (agent, engine) in [
        (
            format!("Mozilla/5.0 (Macintosh) {webkit} Version/26.0 Safari/605.1.15"),
            Some(Engine::WebKit),
        ),
        (
            format!("Mozilla/5.0 (iPhone) {webkit} CriOS/143.0 Mobile/15E148"),
            Some(Engine::WebKit),
        ),
        (
            format!("Mozilla/5.0 (Macintosh) {webkit} Chrome/143.0.0.0 Safari/537.36"),
            Some(Engine::Chromium),
        ),
        (
            "Mozilla/5.0 (X11; Linux) Gecko/20100101 Firefox/146.0".to_owned(),
            Some(Engine::Firefox),
        ),
        ("curl/8.7.1".to_owned(), None),
    ] {
        assert_eq!(Engine::named(&agent), engine, "{agent}");
    }
}

/// A press by its name.
trait Named {
    /// The name of each press, which no kind of `Sent` lacks: a new one does not compile here without its own.
    fn pressed(&self) -> Pressed;
}

impl Named for Sent {
    fn pressed(&self) -> Pressed {
        match self {
            Sent::Ask { .. } => Pressed::Ask,
            Sent::Word(_) => Pressed::Word,
            Sent::Press(_) => Pressed::Press,
            Sent::PressList(_) => Pressed::PressList,
            Sent::GoOn { .. } => Pressed::GoOn,
            Sent::Skip { .. } => Pressed::Skip,
            Sent::TakeBack { .. } => Pressed::TakeBack,
            Sent::FreeDisk { .. } => Pressed::FreeDisk,
            Sent::MeasureDisk => Pressed::MeasureDisk,
            Sent::Docker { .. } => Pressed::Docker,
            Sent::SelfMerge { .. } => Pressed::SelfMerge,
            Sent::Seen { .. } => Pressed::Seen,
            Sent::End { .. } => Pressed::End,
        }
    }
}

/// Break: name a press otherwise than it is sent.
#[test]
fn a_slow_press_has_the_word_it_is_sent_with() {
    for (word, fields) in [
        ("skip", r#""list":3,"item":4"#),
        ("take_back", r#""item":4"#),
        ("free_disk", r#""marks":[]"#),
        ("end", r#""list":3"#),
    ] {
        let sent: Sent =
            serde_json::from_str(&format!(r#"{{"send":"{word}",{fields}}}"#))
                .expect("a press");
        let named: Pressed =
            serde_json::from_str(&format!("\"{word}\"")).expect("its name");
        assert_eq!(sent.pressed(), named);
    }
}

/// A word by the name of its form.
trait Formed {
    /// The name of each form, which no kind of `Word` lacks: a new one does not compile here without its own.
    fn says(&self) -> Says;
}

impl Formed for Word {
    fn says(&self) -> Says {
        match self {
            Word::Answer { .. } => Says::Answer,
            Word::AskBack { .. } => Says::AskBack,
            Word::Task { .. } => Says::Task,
            Word::Line { .. } => Says::Line,
            Word::About { .. } => Says::About,
            Word::Staff { .. } => Says::Staff,
            Word::Assign { .. } => Says::Assign,
            Word::Free { .. } => Says::Free,
            Word::Orbit { .. } => Says::Orbit,
            Word::RowOrbit { .. } => Says::RowOrbit,
            Word::Cancel { .. } => Says::Cancel,
            Word::PlaceTask { .. } => Says::PlaceTask,
            Word::PlaceRow { .. } => Says::PlaceRow,
            Word::SetRow { .. } => Says::SetRow,
            Word::UnsetRow { .. } => Says::UnsetRow,
            Word::Stop => Says::Stop,
            Word::GoOn => Says::GoOn,
            Word::Later { .. } => Says::Later,
            Word::Pause { .. } => Says::Pause,
            Word::Quiet { .. } => Says::Quiet,
            Word::Undo { .. } => Says::Undo,
            Word::ToLead { .. } => Says::ToLead,
        }
    }
}

/// Break: name a form otherwise than it is sent.
#[test]
fn a_form_without_an_answer_has_the_word_it_is_sent_with() {
    for (form, fields) in [
        ("assign", r#","member":"ada","task":"T-0001","row":"Oven""#),
        ("row_orbit", r#","task":"T-0001","row":"Oven","to":"now""#),
        ("cancel", r#","task":"T-0001","row":"Oven""#),
        ("task", r#","text":"a""#),
        ("go_on", ""),
        ("quiet", r#","on":true"#),
        ("to_lead", r#","word":"W-0001""#),
    ] {
        let word: Word = serde_json::from_str(&format!(r#"{{"says":"{form}"{fields}}}"#))
            .expect("a form");
        let named: Says = serde_json::from_str(&format!("\"{form}\"")).expect("its name");
        assert_eq!(word.says(), named);
    }
}

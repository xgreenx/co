//! `page.notes`: what it says of each live note, and what it keeps off the page.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    sync::Arc,
};

use co_core::{
    Build,
    Config,
    Home,
    NoteId,
    daemon::Serves as _,
};
use co_ledger::{
    Signature,
    notes::{
        AnyOf,
        Ending,
        Event,
        Form,
        Line as NoteLine,
        Move,
        Moving,
        Needed,
        Notes,
        On,
        Place,
        Program,
        Showing,
        Showings,
        Shown,
        Source,
        Topic,
        Without,
    },
};
use co_page::notes::{
    Learned,
    LiveNotes,
};
use co_shown::Line;
use co_store::{
    log::LogRow as _,
    store::{
        CURRENT,
        ReadStore,
        Store,
    },
};

use crate::day::{
    OPEN,
    Page,
    at,
};

/// A note without an event, on the question where the price list stands.
fn asked(text: &str) -> Form {
    Form {
        text: text.parse().expect("a text"),
        needed: Needed::Topic(Topic {
            topic: "Prices".into(),
            question: "Where does the price list stand?".into(),
        }),
        program: None,
        without: Without::Unshown {
            why: "a test".into(),
        },
        source: Source::Ruling { id: "D-001".into() },
        touches: Vec::new(),
        roles: Vec::new(),
        repositories: Vec::new(),
        learned_in: None,
    }
}

/// `forms` as one word of an event.
fn word(forms: &[&str]) -> AnyOf {
    let forms: Vec<String> = forms.iter().map(|&form| form.to_owned()).collect();
    forms.try_into().expect("a form")
}

/// A note that comes up when a till's answer says it is locked.
fn locked() -> Form {
    Form {
        needed: Needed::Event(Event {
            on: On::Answer,
            has: vec![word(&["till is locked", "till was locked"])],
            lacks: vec!["till is open".into()],
            command: vec![word(&["till open"])],
            seen: Shown::Unshown {
                why: "a test".into(),
            },
        }),
        program: Some(Program {
            command: "till open".into(),
            does: "Unlocks the till first.".into(),
        }),
        roles: vec!["developer".into()],
        repositories: vec!["acme/shop".into()],
        ..asked("Unlock the till with its own key.")
    }
}

impl Page {
    /// Appends `line` to the notes' log.
    fn noted(&self, line: &str) {
        let folder = self.home.path().join("tasks").join(NoteLine::FOLDER);
        fs::create_dir_all(&folder).expect("a folder");
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join(CURRENT));
        writeln!(log.expect("the log"), "{line}").expect("a line in the log");
    }

    fn notes(&self) -> Notes {
        Notes::of(&Store::folder(self.home.path().join("tasks"))).expect("the notes")
    }

    /// Adds a note, which waits for its reader.
    fn proposes(&self, form: Form) -> NoteId {
        let approvals = Config::load(&Build::compiled())
            .expect("the settings")
            .approvals;
        let checked = form.checked(&approvals).expect("a whole note");
        let (standing, line) = self
            .notes()
            .add(checked, "dev-1", None, at(10))
            .expect("a note");
        self.noted(&line.line().expect("a line"));
        standing.note.id
    }

    /// Moves the note `id`.
    fn moves(&self, id: NoteId, to: Move) {
        let approvals = Config::load(&Build::compiled())
            .expect("the settings")
            .approvals;
        let moving = Moving {
            to,
            because: "a test",
        };
        let signature = Signature {
            by: "dev-2",
            at: at(20),
        };
        let (_, line) = self
            .notes()
            .move_to(id, moving, signature, &approvals)
            .expect("a move");
        self.noted(&line.line().expect("a line"));
    }

    /// Adds a note its reader let in.
    fn lives(&self, form: Form) -> NoteId {
        let id = self.proposes(form);
        let live = Move::Live {
            topic: None,
            found: None,
            text: None,
        };
        self.moves(id, live);
        id
    }

    /// Writes `lines` as the log of the showings.
    fn showings(&self, lines: &[String]) {
        let path = Showings::log(&Home::at(self.home.path()));
        fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        fs::write(path, lines.join("\n")).expect("the showings");
    }

    fn learned(&self) -> Learned {
        let route = LiveNotes {
            store: Arc::new(ReadStore::folder(self.home.path().join("tasks"))),
            staff: Arc::clone(&self.days.staff),
            screens: Arc::clone(&self.days.screens),
            shown: Showings::log(&Home::at(self.home.path())),
        };
        route.serve(()).expect("an answer")
    }
}

/// A note that a member was shown.
trait ShownTo {
    /// A showing of it to `member`, `second` seconds into the day.
    fn shown_to(self, member: &str, second: u32) -> String;
}

impl ShownTo for NoteId {
    fn shown_to(self, member: &str, second: u32) -> String {
        let showing = Showing {
            at: at(second),
            note: self,
            member: member.to_owned(),
            conversation: "c-1".to_owned(),
            call: None,
        };
        serde_json::to_string(&showing).expect("a showing")
    }
}

/// Break: count each showing as a member, take the first showing for the last, or give the note's writing for its
/// letting in.
#[test]
fn a_note_says_what_brings_it_up_and_how_often_it_did() {
    let page = Page::open();
    let id = page.lives(locked());
    page.showings(&[
        id.shown_to("dev-1", 40),
        id.shown_to("dev-2", 90),
        id.shown_to("dev-1", 60),
    ]);

    let learned = page.learned();
    let [note] = learned.notes.as_slice() else {
        panic!("one note: {learned:?}");
    };

    assert_eq!(note.text.as_str(), "Unlock the till with its own key.");
    assert_eq!(note.since, at(20));
    let event = note.event.as_ref().expect("an event");
    assert_eq!(event.on, On::Answer);
    let forms: Vec<&str> = event.words.iter().flatten().map(Line::as_str).collect();
    assert_eq!(forms, ["till is locked", "till was locked"]);
    let lacks: Vec<&str> = event.lacks.iter().map(Line::as_str).collect();
    assert_eq!(lacks, ["till is open"]);
    let command: Vec<&str> = event.command.iter().flatten().map(Line::as_str).collect();
    assert_eq!(command, ["till open"]);
    assert_eq!(
        note.program.as_ref().map(Line::as_str),
        Some("Unlocks the till first.")
    );
    assert_eq!(
        (note.shown.times, note.shown.members, note.shown.last),
        (3, 2, Some(at(90)))
    );
}

/// Break: hand out the id of a message or a session, which the page's reader can't open, or leave out where a note was
/// learned; or link to the file as it is today, which may be gone.
#[test]
fn a_note_says_where_it_was_learned_and_what_it_rests_on() {
    let page = Page::open();
    let quote = || "a second page".to_owned();
    let rests = |source: Source| {
        page.lives(Form {
            source,
            learned_in: Some("acme/site".into()),
            ..asked("It stands beside the till.")
        })
    };
    rests(Source::File {
        repository: "acme/site".parse().expect("a repository"),
        path: "docs/the prices.md".into(),
        quote: quote(),
    });
    rests(Source::Pull {
        link: "https://github.com/acme/site/pull/12"
            .parse()
            .expect("a link"),
        quote: quote(),
    });
    rests(Source::Decision {
        id: "P-0007".parse().expect("a decision"),
    });
    rests(Source::Ruling { id: "D-001".into() });
    rests(Source::Message {
        id: "M-000001".into(),
        quote: quote(),
    });
    rests(Source::Session(Place {
        session: "s-1".into(),
        entry: "e-1".into(),
        quote: quote(),
    }));

    let learned = page.learned();

    let sources: Vec<Option<&str>> = learned
        .notes
        .iter()
        .map(|note| note.source.as_ref().map(Line::as_str))
        .collect();
    assert_eq!(
        sources,
        [
            Some(
                "https://github.com/acme/site/blob/HEAD@%7B2026-12-18T00:00:10Z%7D/docs/the%20prices.md"
            ),
            Some("https://github.com/acme/site/pull/12"),
            Some("P-0007"),
            Some("D-001"),
            None,
            None,
        ]
    );
    let places = learned
        .notes
        .iter()
        .map(|note| note.learned_in.as_ref().map(Line::as_str));
    assert!(places.eq([Some("acme/site"); 6]), "{learned:?}");
}

/// Break: list a waiting note or one that is over, or drop the question of a note without an event.
#[test]
fn only_live_notes_are_listed_and_those_that_wait_are_counted() {
    let page = Page::open();
    page.lives(asked("It stands beside the till."));
    page.proposes(asked("It stands at the door."));
    let over = page.lives(asked("It stands in the attic."));
    page.moves(over, Move::Ended { why: Ending::Wrong });

    let learned = page.learned();

    let texts: Vec<&str> = learned
        .notes
        .iter()
        .map(|note| note.text.as_str())
        .collect();
    assert_eq!(texts, ["It stands beside the till."]);
    assert_eq!(learned.waiting, 1);
    let question = learned
        .notes
        .first()
        .and_then(|note| note.question.as_ref());
    let question = question.map(|asked| (asked.topic.as_str(), asked.question.as_str()));
    assert_eq!(
        question,
        Some(("Prices", "Where does the price list stand?"))
    );
}

/// Break: judge the shown text alone, count a held note among the waiting, or leave out the pull request a note rests
/// on.
#[test]
fn a_note_that_names_a_held_thing_in_any_field_is_missing_whole() {
    let page = Page::open();
    let held = |source: Source| Form {
        source,
        ..asked("The price list has a second page.")
    };
    page.lives(held(Source::Message {
        id: "M-000001".into(),
        quote: "as T-0008 says".into(),
    }));
    page.lives(held(Source::Pull {
        link: "https://github.com/acme/shop/pull/70"
            .parse()
            .expect("a link"),
        quote: "a second page".into(),
    }));
    page.proposes(asked("T-0008 moves the price list."));

    let learned = page.learned();

    assert_eq!(
        (learned.notes.len(), learned.waiting, learned.unread),
        (0, 0, 0)
    );
}

/// Break: read a bare number by the repositories a note is for alone, or leave out one of the places it comes from.
#[test]
fn a_bare_number_is_read_by_where_a_note_comes_from() {
    let page = Page::open();
    let second = || asked("The price list got a second page in #71.");
    page.lives(Form {
        source: Source::File {
            repository: "acme/shop".parse().expect("a repository"),
            path: "prices.md".into(),
            quote: "a second page".into(),
        },
        ..second()
    });
    page.lives(Form {
        source: Source::Pull {
            link: OPEN.parse().expect("a link"),
            quote: "a second page".into(),
        },
        ..second()
    });
    page.lives(Form {
        learned_in: Some("acme/shop".into()),
        ..second()
    });
    page.lives(Form {
        learned_in: Some("acme/app".into()),
        ..second()
    });

    assert_eq!(page.learned().notes.len(), 1);
}

/// Break: refuse the whole answer for one damaged line, or say nothing of it.
#[test]
fn a_damaged_line_costs_its_own_row_and_is_counted() {
    let page = Page::open();
    let id = page.lives(asked("It stands beside the till."));
    page.noted(r#"{"v":1,"kind":"added""#);
    page.showings(&[id.shown_to("dev-1", 40), "{".into()]);

    let learned = page.learned();

    assert_eq!((learned.notes.len(), learned.unread), (1, 2));
    assert_eq!(learned.notes.first().map(|note| note.shown.times), Some(1));
}

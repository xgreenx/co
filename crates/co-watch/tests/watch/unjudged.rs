//! The unjudged notes duty: which note is read when, who hears of it, and what a failed reading or a spent day leads to.

use std::{
    collections::BTreeMap,
    error::Error,
    slice,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Build,
    Config,
    NoteId,
    StaffLimits,
};
use co_fixtures::settings::{
    off,
    settings,
};
use co_ledger::{
    Signature,
    notes::{
        Form,
        Move,
        Moving,
        Needed,
        Notes,
        Place,
        Source,
        Topic,
        Without,
    },
};
use co_messages::messages::record::{
    Sent,
    Wake,
};
use co_store::{
    roster::Change,
    store::Store,
};
use co_watch::{
    duty::{
        Duty as _,
        Passed,
        Tell,
        To,
    },
    unjudged::{
        Reading,
        Readings,
        ReadsNotes,
        Unjudged,
    },
};
use jiff::Timestamp;

use crate::duties::{
    Desk,
    Unread,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const KEPT: &str = "2026-12-22T14:00:00+00:00";

/// A reader that says of each note what a test laid down, else that it is live, and remembers whom it was asked for.
#[derive(Default)]
struct Scripted {
    says: Mutex<BTreeMap<NoteId, Reading>>,
    asked: Mutex<Vec<(NoteId, Option<String>)>>,
}

impl ReadsNotes for Scripted {
    fn read(&self, id: NoteId, writer: Option<&str>, _now: Timestamp) -> Reading {
        let writer = writer.map(str::to_owned);
        self.asked.lock().expect("the asks").push((id, writer));
        let says = self.says.lock().expect("the words").get(&id).cloned();
        says.unwrap_or_else(|| Reading::Done(format!("{id} is live")))
    }
}

/// Keeps a member's note.
pub(crate) trait KeepsNote {
    /// A note that `by` wrote at `now` and that waits for its reader.
    fn keeps_note(&self, by: &str, now: At) -> Outcome<NoteId>;
}

impl KeepsNote for Store {
    fn keeps_note(&self, by: &str, now: At) -> Outcome<NoteId> {
        let form = Form {
            text: "Write what ends a hold.".parse()?,
            needed: Needed::Topic(Topic {
                topic: "holds".into(),
                question: "What does a hold need?".into(),
            }),
            program: None,
            without: Without::Harm(Place {
                session: "local_dev".into(),
                entry: "e1".into(),
                quote: "waited".into(),
            }),
            source: Source::File {
                repository: "ada/company".parse()?,
                path: "docs/flow.md".into(),
                quote: "a hold is written with what ends it".into(),
            },
            touches: Vec::new(),
            roles: vec!["developer".into()],
            repositories: Vec::new(),
            learned_in: None,
        };
        let approvals = Config::load(&Build::compiled())?.approvals;
        let (added, line) =
            Notes::of(self)?.add(form.checked(&approvals)?, by, None, now)?;
        self.write(|write| write.add_rows(slice::from_ref(&line), "note"))?;
        Ok(added.note.id)
    }
}

struct Case {
    desk: Desk,
    reads: Arc<Scripted>,
}

impl Case {
    fn open() -> Case {
        let desk = Desk::new();
        desk.hire("local_ada", "ada", "developer");
        desk.hire("local_lead-a", "lead-a", "team-lead");
        Case {
            desk,
            reads: Arc::default(),
        }
    }

    fn says(&self, id: NoteId, reading: Reading) {
        self.reads
            .says
            .lock()
            .expect("the words")
            .insert(id, reading);
    }

    /// A note `by` wrote, which waits for its reader.
    fn note(&self, by: &str) -> Outcome<NoteId> {
        self.desk.store.keeps_note(by, KEPT.parse()?)
    }

    fn moves(&self, id: NoteId, to: Move) -> Outcome {
        let store = &self.desk.store;
        let approvals = Config::load(&Build::compiled())?.approvals;
        let signature = Signature {
            by: "reader",
            at: KEPT.parse()?,
        };
        let (_, line) = Notes::of(&**store)?.move_to(
            id,
            Moving {
                to,
                because: "read",
            },
            signature,
            &approvals,
        )?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "note"))?;
        Ok(())
    }

    fn duty(&self) -> Unjudged {
        Unjudged {
            store: Arc::clone(self.desk.store.reading()),
            sends: self.desk.duties.sends.clone(),
            staff: Arc::clone(&self.desk.staff),
            settings: settings(StaffLimits::default()),
            build: Build::compiled(),
            reads: Arc::clone(&self.reads) as Arc<_>,
            due: None,
        }
    }

    /// A pass at `now` of a daemon that started anew: which notes it read, what it sent, and when the next one is due.
    fn pass(&self, now: &str) -> Outcome<(Vec<NoteId>, Vec<Sent>, Option<String>)> {
        self.desk.at(now);
        let mut duty = self.duty();
        let Passed::Told(ids) = self.desk.duties.turn(&mut duty) else {
            return Err("the pass did not run".into());
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        let asked = self
            .reads
            .asked
            .lock()
            .expect("the asks")
            .drain(..)
            .collect::<Vec<_>>();
        Ok((
            asked.into_iter().map(|(id, _)| id).collect(),
            sent.collect(),
            duty.next(now.parse()?).map(|due| due.to_string()),
        ))
    }
}

fn live() -> Move {
    Move::Live {
        topic: None,
        found: None,
        text: None,
    }
}

/// Breaks: read all that wait in one pass; leave the second for an hour; wake the writer; or tell somebody else.
#[test]
fn each_waiting_note_is_read_by_itself_and_its_writer_hears_once() -> Outcome {
    let case = Case::open();
    assert_eq!(case.pass(KEPT)?.0, [], "none waits");
    let (first, second) = (case.note("ada")?, case.note("ada")?);
    let (read, sent, due) = case.pass(KEPT)?;
    assert_eq!(read, [first]);
    assert_eq!(
        due.as_deref(),
        Some("2026-12-22T14:00:00Z"),
        "the second at once"
    );
    let [told] = sent.as_slice() else {
        return Err(format!("one word: {sent:?}").into());
    };
    assert_eq!(told.to, ["local_ada"]);
    assert_eq!(told.text, format!("{first} is live"));
    assert_eq!((told.wakes(), told.notice), (Wake::Ride, true));

    case.moves(first, live())?;
    let (read, sent, due) = case.pass(KEPT)?;
    assert_eq!((read, sent.len(), due), (vec![second], 1, None));
    case.moves(second, live())?;
    assert_eq!(case.pass(KEPT)?.0, [], "each once");
    Ok(())
}

/// Break: leave a note unread whose writer has left.
#[test]
fn a_note_whose_writer_left_is_read_and_nobody_is_told() -> Outcome {
    let case = Case::open();
    let note = case.note("bob")?;
    case.desk.at(KEPT);
    let Passed::Told(sent) = case.desk.duties.turn(&mut case.duty()) else {
        return Err("the pass did not run".into());
    };
    assert_eq!(sent, []);
    assert_eq!(*case.reads.asked.lock().expect("the asks"), [(note, None)]);
    Ok(())
}

/// Breaks: try again at once; forget the tries as the daemon starts anew; tell the lead at each one; let one note that fails
/// hold up the others; or never try again once the lead has heard.
#[test]
fn a_reading_that_fails_is_tried_three_times_and_then_the_lead_hears_why() -> Outcome {
    let case = Case::open();
    let (bad, good) = (case.note("ada")?, case.note("ada")?);
    case.says(bad, Reading::Failed("claude is signed out".into()));
    let (read, sent, due) = case.pass("2026-12-22T14:00:00+00:00")?;
    assert_eq!((read, sent.len()), (vec![bad], 0));
    assert_eq!(
        due.as_deref(),
        Some("2026-12-22T14:00:00Z"),
        "the other is due"
    );
    assert_eq!(case.pass("2026-12-22T14:01:00+00:00")?.0, [good]);
    case.moves(good, live())?;
    let (read, _, due) = case.pass("2026-12-22T14:09:00+00:00")?;
    assert_eq!(
        (read, due.as_deref()),
        (vec![], Some("2026-12-22T14:10:00Z"))
    );
    let (read, sent, _) = case.pass("2026-12-22T14:10:00+00:00")?;
    assert_eq!((read, sent.len()), (vec![bad], 0));
    let (read, sent, due) = case.pass("2026-12-22T14:20:00+00:00")?;
    assert_eq!(read, [bad]);
    let [told] = sent.as_slice() else {
        return Err(format!("the lead hears: {sent:?}").into());
    };
    assert_eq!(told.to, ["local_lead-a"]);
    assert!(told.text.contains("claude is signed out"), "{}", told.text);
    assert_eq!(due.as_deref(), Some("2026-12-23T14:20:00Z"));
    let (read, sent, _) = case.pass("2026-12-23T14:20:00+00:00")?;
    assert_eq!((read, sent.len()), (vec![bad], 0), "the lead heard once");
    Ok(())
}

/// A reader that takes ten minutes and comes to no verdict.
struct Slow(Arc<Case>);

impl ReadsNotes for Slow {
    fn read(&self, _id: NoteId, _writer: Option<&str>, _now: Timestamp) -> Reading {
        self.0.desk.at("2026-12-22T14:10:00+00:00");
        Reading::Failed("claude ran past 600s and was ended".into())
    }
}

/// Break: count the rest from the start of the reading, and one that takes as long as the rest is tried again at once.
#[test]
fn a_note_rests_from_the_end_of_its_reading() -> Outcome {
    let case = Arc::new(Case::open());
    case.note("ada")?;
    case.desk.at(KEPT);
    let mut duty = Unjudged {
        reads: Arc::new(Slow(Arc::clone(&case))),
        ..case.duty()
    };
    duty.pass(&mut None, KEPT.parse()?)?;
    let due = duty.due.map(|due| due.to_string());
    assert_eq!(due.as_deref(), Some("2026-12-22T14:20:00Z"));
    Ok(())
}

/// Breaks: count the account's limit as a failed reading of a note; go on with the next note, which it stops too; tell the lead
/// at each try, or wake them; or keep the notes at rest once one was read.
#[test]
fn what_stops_every_reading_counts_for_no_note_and_is_told_once() -> Outcome {
    let case = Case::open();
    let (first, second) = (case.note("ada")?, case.note("ada")?);
    for note in [first, second] {
        case.says(
            note,
            Reading::Stopped("the account's limit is reached".into()),
        );
    }
    let mut told = Vec::new();
    for (at, next) in [
        ("2026-12-22T14:00:00+00:00", "2026-12-22T14:10:00Z"),
        ("2026-12-22T14:10:00+00:00", "2026-12-22T15:10:00Z"),
        ("2026-12-22T15:10:00+00:00", "2026-12-22T16:10:00Z"),
        ("2026-12-22T16:10:00+00:00", "2026-12-22T17:10:00Z"),
    ] {
        let (read, sent, due) = case.pass(at)?;
        assert_eq!((read, due.as_deref()), (vec![first], Some(next)), "{at}");
        told.extend(sent);
    }
    let [word] = told.as_slice() else {
        return Err(format!("one word: {told:?}").into());
    };
    assert_eq!(
        (&*word.to, word.wakes()),
        (&["local_lead-a".to_owned()][..], Wake::Ride)
    );
    assert!(word.text.contains("limit is reached"), "{}", word.text);
    let kept = case.desk.duties.records.told::<Unjudged>()?;
    assert_eq!(kept.map(|kept| kept.failed.len()), Some(0));

    case.says(first, Reading::Done("live".into()));
    let (read, _, due) = case.pass("2026-12-22T17:10:00+00:00")?;
    assert_eq!(read, [first]);
    assert_eq!(
        due.as_deref(),
        Some("2026-12-22T17:10:00Z"),
        "the other at once"
    );
    Ok(())
}

/// The words may quote a message that the writer alone was found to be able to open. Break: send them to the managers in the place of a
/// writer who is off.
#[test]
fn a_writer_who_is_off_hears_nothing_and_neither_does_anybody_else() -> Outcome {
    let case = Case::open();
    case.desk.hire("local_boss", "boss", "manager");
    let note = case.note("ada")?;
    case.desk.at(KEPT);
    let mut duties = case.duty();
    duties.sends.settings = settings(off("ada"));
    assert_eq!(duties.pass(&mut None, KEPT.parse()?)?, []);
    let asked = case.reads.asked.lock().expect("the asks");
    assert_eq!(*asked, [(note, Some("local_ada".to_owned()))]);
    Ok(())
}

/// The note has moved by then, so no later pass tells of it. Breaks: end the pass with the error, and the writer never hears; or
/// send the reader's words, which whoever hears them in the writer's place may not open.
#[test]
fn a_writer_hears_the_outcome_alone_where_the_look_for_them_fails() -> Outcome {
    let case = Arc::new(Case::open());
    let note = case.note("ada")?;
    case.desk.at(KEPT);
    let mut duty = Unjudged {
        reads: Arc::new(Moved {
            case: Arc::clone(&case),
            says: Reading::Done("the reader's words".into()),
        }),
        ..case.duty()
    };
    duty.sends.staff = Arc::new(Unread {
        staff: Arc::clone(&case.desk.staff),
        room: Arc::clone(&case.desk.room),
        most: 0,
    });
    let text = format!("{note} is live.");
    let outcome = Tell::notice(To::chat("local_ada"), text, Wake::Ride);
    assert_eq!(duty.pass(&mut None, KEPT.parse()?)?, [outcome]);
    Ok(())
}

/// Break: count a day without dollars, or the switch that is off, as a failed reading.
#[test]
fn a_spent_day_is_no_failed_reading() -> Outcome {
    let case = Case::open();
    let note = case.note("ada")?;
    let told = || case.desk.duties.records.told::<Unjudged>();
    for reading in [Reading::Spent, Reading::Off] {
        let spent = (reading == Reading::Spent).then(|| "2026-12-22".parse());
        case.says(note, reading);
        assert_eq!(case.pass(KEPT)?.1, []);
        let expected = Readings {
            spent: spent.transpose()?,
            ..Readings::default()
        };
        if expected.spent.is_some() {
            assert_eq!(told()?, Some(expected));
        }
        let failed = told()?.map(|told| told.failed.len());
        assert_eq!(failed.unwrap_or_default(), 0);
    }
    case.says(note, Reading::Done("live".into()));
    assert_eq!(case.pass("2026-12-23T00:10:00+00:00")?.0, [note]);
    assert_eq!(told()?, None);
    Ok(())
}

/// A reading at whose end the note is live, and what it says then.
struct Moved {
    case: Arc<Case>,
    says: Reading,
}

impl ReadsNotes for Moved {
    fn read(&self, id: NoteId, _writer: Option<&str>, _now: Timestamp) -> Reading {
        self.case.moves(id, live()).expect("a move");
        self.says.clone()
    }
}

/// Break: count it, and a lead hears of a note that was read by hand.
#[test]
fn a_note_that_somebody_read_meanwhile_did_not_fail() -> Outcome {
    let case = Arc::new(Case::open());
    case.note("ada")?;
    case.desk.at(KEPT);
    let mut duty = Unjudged {
        reads: Arc::new(Moved {
            case: Arc::clone(&case),
            says: Reading::Failed("it is live, not waiting".into()),
        }),
        ..case.duty()
    };
    let mut told = None;
    assert_eq!(duty.pass(&mut told, KEPT.parse()?)?, []);
    assert_eq!(told, None);
    Ok(())
}

/// Break: pay for a reading while the owner's stop leaves some rows out.
#[test]
fn none_is_read_while_the_owner_stops_work() -> Outcome {
    let case = Case::open();
    let note = case.note("ada")?;
    let held = Change::Held {
        at: KEPT.parse()?,
        entry: "u-1".into(),
        words: "stop all but one".into(),
        except: ["T-0001/Menu".to_owned()].into(),
    };
    case.desk.roster(held, "staff hold");
    assert_eq!(case.pass(KEPT)?.0, []);
    let lifted = Change::Lifted {
        at: KEPT.parse()?,
        entry: "u-2".into(),
        words: "go on".into(),
        stops: None,
    };
    case.desk.roster(lifted, "staff lift");
    assert_eq!(case.pass(KEPT)?.0, [note]);
    Ok(())
}

/// Breaks: refuse the record of a version that asked a team lead, and the duty stands still; or leave one behind that says nothing
/// and that the version before does not read, where that one serves again.
#[test]
fn what_a_version_before_asked_of_a_lead_is_taken_back() -> Outcome {
    let before = r#"{"reader":"lead-a","at":"2026-12-22T14:00:00Z","notes":["N-0001"],"text":"Please run each"}"#;
    let mut told: Option<Readings> = serde_json::from_str(before)?;
    let case = Case::open();
    case.duty().pass(&mut told, KEPT.parse()?)?;
    assert_eq!(told, None);
    Ok(())
}

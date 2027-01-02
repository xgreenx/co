//! The unjudged notes duty: which notes go to whom, how often, and when an ask is taken back.

use std::{
    error::Error,
    slice,
    sync::Arc,
};

use co_core::{
    At,
    Build,
    Config,
    NoteId,
    Presence,
    Refusal,
    StaffRow,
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
use co_store::roster::Change;
use co_watch::{
    attendance::Attendance,
    duty::Passed,
    unjudged::Unjudged,
};

use crate::duties::Desk;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const DAY_ONE: &str = "2026-12-22T14:00:00+00:00";
const LATER: &str = "2026-12-22T20:00:00+00:00";
const DAY_TWO: &str = "2026-12-23T14:00:00+00:00";
const DAY_THREE: &str = "2026-12-24T14:00:00+00:00";

/// The staff as it stands.
#[derive(Clone)]
struct Staff(Vec<StaffRow>);

impl Attendance for Staff {
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal> {
        Ok(self.0.clone())
    }
}

struct Case {
    desk: Desk,
    staff: Staff,
}

impl Case {
    /// A staff of `members`, each by its name, role and state.
    fn of(members: &[(&str, &str, Presence)]) -> Case {
        let row = |(name, role, state): &(&str, &str, Presence)| StaffRow {
            session: format!("local_{name}"),
            name: (*name).to_owned(),
            role: (*role).to_owned(),
            hired: DAY_ONE.to_owned(),
            state: *state,
            since: None,
            unread: 0,
            woke: None,
            limits: Vec::new(),
            older_settings: false,
        };
        let desk = Desk::new();
        for (name, role, _) in members {
            desk.hire(&format!("local_{name}"), name, role);
        }
        Case {
            desk,
            staff: Staff(members.iter().map(row).collect()),
        }
    }

    /// A note `by` wrote, which waits for its reader.
    fn note(&self, by: &str) -> Outcome<NoteId> {
        self.note_on(
            by,
            Source::File {
                repository: "ada/company".parse()?,
                path: "docs/flow.md".into(),
                quote: "a hold is written with what ends it".into(),
            },
        )
    }

    /// The same of a note that rests on `source`.
    fn note_on(&self, by: &str, source: Source) -> Outcome<NoteId> {
        let store = &self.desk.store;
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
            source,
            touches: Vec::new(),
            roles: vec!["developer".into()],
            repositories: Vec::new(),
            learned_in: None,
        };
        let approvals = Config::load(&Build::compiled())?.approvals;
        let now: At = DAY_ONE.parse()?;
        let (added, line) =
            Notes::of(&**store)?.add(form.checked(&approvals)?, by, None, now)?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "note"))?;
        Ok(added.note.id)
    }

    fn moves(&self, id: NoteId, to: Move) -> Outcome {
        let store = &self.desk.store;
        let approvals = Config::load(&Build::compiled())?.approvals;
        let signature = Signature {
            by: "reader",
            at: DAY_ONE.parse()?,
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

    /// Whom a pass at `now` asks, and which notes it names.
    fn asks(&self, now: &str) -> Outcome<Vec<(String, Vec<String>)>> {
        self.desk.at(now);
        let mut duty = Unjudged {
            store: Arc::clone(self.desk.store.reading()),
            sends: self.desk.duties.sends.clone(),
            attendance: self.staff.clone(),
        };
        let Passed::Told(ids) = self.desk.duties.turn(&mut duty) else {
            return Err("the pass did not run".into());
        };
        let named = |id| {
            let sent = self.desk.room.logged(id);
            let read = sent
                .text
                .lines()
                .filter_map(|line| line.strip_prefix("- `bin/co memory read "));
            let notes = read.map(|id| id.trim_end_matches('`').to_owned()).collect();
            (sent.to.join(" "), notes)
        };
        Ok(ids.into_iter().map(named).collect())
    }

    /// How many asks wait in the queue of `name`.
    fn waits(&self, name: &str) -> usize {
        let session = format!("local_{name}");
        self.desk
            .room
            .read(|mailroom| mailroom.inbox(&session).queue().count())
    }
}

fn live() -> Move {
    Move::Live {
        topic: None,
        found: None,
        text: None,
    }
}

/// A note sent back waits as one never read does. Breaks: leave out one that was sent back; hand a note to its writer; ask
/// a member that is off or no team lead; or ask again as the daemon starts anew.
#[test]
fn the_notes_that_wait_go_to_one_member_who_wrote_none() -> Outcome {
    let case = Case::of(&[
        ("lead-a", "team-lead", Presence::Idle),
        ("lead-b", "team-lead", Presence::Working),
        ("lead-c", "team-lead", Presence::Idle),
        ("lead-d", "team-lead", Presence::Off),
        ("arch-a", "architect", Presence::Idle),
    ]);
    assert_eq!(case.asks(DAY_ONE)?, [], "none waits");
    let [back, new, shown] = [
        case.note("lead-a")?,
        case.note("lead-a")?,
        case.note("lead-a")?,
    ];
    for id in [back, shown] {
        case.moves(id, live())?;
    }
    case.moves(back, Move::Waiting)?;
    let both = vec![back.to_string(), new.to_string()];
    assert_eq!(case.asks(DAY_ONE)?, [("local_lead-c".to_owned(), both)]);
    assert_eq!(case.waits("lead-c"), 1);
    assert_eq!(case.asks(LATER)?, [], "once a day");
    case.moves(back, live())?;
    case.moves(new, live())?;
    assert_eq!(case.asks(LATER)?, []);
    assert_eq!(case.waits("lead-c"), 0, "its notes are read");
    assert_eq!(case.asks(DAY_TWO)?, []);
    let alone = Case::of(&[
        ("lead-a", "team-lead", Presence::Idle),
        ("lead-d", "team-lead", Presence::Off),
        ("arch-a", "architect", Presence::Idle),
    ]);
    alone.note("lead-a")?;
    assert_eq!(alone.asks(DAY_ONE)?, [], "only its writer could read it");
    Ok(())
}

/// The daemon shows a lead no message of others, so the lead could not have the note read. Break: hand out every waiting note.
#[test]
fn a_note_on_a_message_goes_to_no_lead() -> Outcome {
    let case = Case::of(&[("lead-a", "team-lead", Presence::Idle)]);
    let message = Source::Message {
        id: "M-0001".into(),
        quote: "it waits".into(),
    };
    case.note_on("dev-a", message)?;
    assert_eq!(case.asks(DAY_ONE)?, []);
    let file = case.note("dev-a")?;
    let asked = vec![file.to_string()];
    assert_eq!(case.asks(DAY_ONE)?, [("local_lead-a".to_owned(), asked)]);
    Ok(())
}

/// Breaks: ask the same member each day; leave yesterday's ask beside today's; or name a note to its writer where each
/// member wrote one.
#[test]
fn what_is_still_unread_goes_to_somebody_else_the_next_day() -> Outcome {
    let case = Case::of(&[
        ("lead-a", "team-lead", Presence::Idle),
        ("lead-b", "team-lead", Presence::Idle),
    ]);
    let [a, b] = [case.note("lead-a")?, case.note("lead-b")?];
    assert_eq!(
        case.asks(DAY_ONE)?,
        [("local_lead-a".to_owned(), vec![b.to_string()])]
    );
    assert_eq!(
        case.asks(DAY_TWO)?,
        [("local_lead-b".to_owned(), vec![a.to_string()])]
    );
    assert_eq!(
        (case.waits("lead-a"), case.waits("lead-b")),
        (0, 1),
        "yesterday's is taken back"
    );
    Ok(())
}

/// Break: ask while the owner's stop leaves some rows out.
#[test]
fn nobody_is_asked_while_the_owner_stops_work() -> Outcome {
    let case = Case::of(&[("lead-a", "team-lead", Presence::Idle)]);
    let note = case.note("lead-b")?;
    let held = Change::Held {
        at: DAY_ONE.parse()?,
        entry: "u-1".into(),
        words: "stop all but one".into(),
        except: ["T-0001/Menu".to_owned()].into(),
    };
    case.desk.roster(held, "staff hold");
    assert_eq!(case.asks(DAY_TWO)?, []);
    let lifted = Change::Lifted {
        at: DAY_TWO.parse()?,
        entry: "u-2".into(),
        words: "go on".into(),
        stops: None,
    };
    case.desk.roster(lifted, "staff lift");
    assert_eq!(
        case.asks(DAY_THREE)?,
        [("local_lead-a".to_owned(), vec![note.to_string()])]
    );
    Ok(())
}

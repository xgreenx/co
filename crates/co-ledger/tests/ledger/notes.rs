//! The notes log: what a note needs, who sees it after each move, and what a damaged line costs.

use std::error::Error;

use co_core::{
    Approvals,
    At,
    HookRoom,
    NoteId,
    Refusal,
};
use co_ledger::{
    LogError,
    Signature,
    notes::{
        AnyOf,
        End,
        Ending,
        Event,
        Form,
        How,
        Known,
        Line,
        Move,
        Moving,
        Needed,
        NoForm,
        Notes,
        On,
        Place,
        Program,
        Shown,
        Source,
        Standing,
        State,
        Text,
        TextError,
        Topic,
        Touch,
        Without,
    },
};
use co_store::log::LogRow as _;

use crate::decisions::approvals;

/// The move of a note its reader takes as written.
const LIVE: Move = Move::Live {
    topic: None,
    found: None,
    text: None,
};

type Outcome = Result<(), Box<dyn Error>>;

fn now() -> At {
    "2026-12-22T14:00:00+00:00".parse().expect("a time")
}

fn place(quote: &str) -> Place {
    Place {
        session: "0b9d3c52-6f1e-4a7b-9c58-2d4e8f1a7b36".into(),
        entry: "5f1c-a7".into(),
        quote: quote.into(),
    }
}

/// One of `forms`.
fn any_of(forms: &[&str]) -> AnyOf {
    let forms: Vec<String> = forms.iter().map(|form| (*form).to_owned()).collect();
    forms.try_into().expect("a form")
}

/// A note on a push the App may not make, needed at the answer that refuses it.
fn form() -> Form {
    Form {
        text: "The App can't push a workflow file: commit it apart."
            .parse()
            .expect("a text"),
        needed: Needed::Event(Event {
            on: On::Answer,
            has: vec![any_of(&[
                "refusing to allow a GitHub App",
                "without `workflows` permission",
            ])],
            lacks: Vec::new(),
            command: Vec::new(),
            seen: Shown::At(place("! [remote rejected]")),
        }),
        program: None,
        without: Without::Harm(place("! [remote rejected]")),
        source: Source::File {
            repository: "ada/company".parse().expect("a repo"),
            path: "docs/flow.md".into(),
            quote: "never a workflow file".into(),
        },
        touches: Vec::new(),
        roles: vec!["developer".into()],
        repositories: Vec::new(),
        learned_in: Some("ada/company".into()),
    }
}

/// What a program would do to `command`.
fn program(command: &str, does: &str) -> Option<Program> {
    Some(Program {
        command: command.into(),
        does: does.into(),
    })
}

/// [`form`], which does `how` to the note `old`.
fn touching(how: How, old: NoteId) -> Form {
    Form {
        touches: vec![Touch {
            how,
            what: Known::Note(old),
        }],
        ..form()
    }
}

/// A notes log a test writes through the calls co makes.
struct Log {
    text: String,
    approvals: Approvals,
}

/// The reader's signature.
fn reader() -> Signature<'static> {
    Signature {
        by: "reader-1",
        at: now(),
    }
}

impl Log {
    fn new() -> Log {
        Log {
            text: String::new(),
            approvals: approvals(),
        }
    }

    fn notes(&self) -> Notes {
        self.text.parse().expect("the log reads")
    }

    /// The note a change returns, its line appended; the log read again holds the same.
    fn kept(&mut self, (standing, line): (Standing, Line)) -> NoteId {
        self.text
            .push_str(&format!("{}\n", line.line().expect("a line")));
        let id = standing.note.id;
        assert_eq!(self.notes().note(id).ok(), Some(&standing));
        id
    }

    fn add(&mut self, form: Form) -> Result<NoteId, Refusal> {
        let checked = form.checked(&self.approvals)?;
        let added = self
            .notes()
            .add(checked, "dev-1", Some("T-0036".into()), now())?;
        Ok(self.kept(added))
    }

    fn move_to(&mut self, id: NoteId, to: Move) -> Result<NoteId, Refusal> {
        let moving = Moving {
            to,
            because: "read against main",
        };
        let moved = self
            .notes()
            .move_to(id, moving, reader(), &self.approvals)?;
        Ok(self.kept(moved))
    }

    fn give(&mut self, id: NoteId, event: Event) -> Result<NoteId, Refusal> {
        let given = self
            .notes()
            .give_moment(id, event, reader(), &self.approvals)?;
        Ok(self.kept(given))
    }

    /// A note on [`form`] that went live.
    fn live(&mut self, form: Form) -> Result<NoteId, Refusal> {
        let id = self.add(form)?;
        self.move_to(id, LIVE)
    }

    fn state(&self, id: NoteId) -> State {
        self.notes().note(id).expect("the note").state
    }

    /// The ids of the shown notes.
    fn shown(&self) -> Vec<NoteId> {
        self.notes()
            .shown()
            .map(|standing| standing.note.id)
            .collect()
    }
}

/// Break: take a new note for live, and one nobody read is shown.
#[test]
fn a_note_is_shown_from_the_reader_s_yes_until_it_waits_or_ends() -> Outcome {
    let mut log = Log::new();
    let id = log.add(form())?;
    assert_eq!((id.to_string(), log.shown()), ("N-0001".to_owned(), vec![]));
    log.move_to(id, LIVE)?;
    assert_eq!(log.shown(), [id]);
    log.move_to(id, Move::Waiting)?;
    assert_eq!((log.shown(), log.notes().waiting().count()), (vec![], 1));
    log.move_to(id, LIVE)?;
    log.move_to(id, Move::Ended { why: Ending::Built })?;
    assert_eq!((log.shown(), log.notes().waiting().count()), (vec![], 0));
    Ok(())
}

/// Breaks: read what its writer named, or drop the topic while the note waits, and an event the reader turned down still
/// speaks.
#[test]
fn a_note_whose_event_its_reader_turned_down_is_shown_to_nobody() -> Outcome {
    let mut log = Log::new();
    let topic = Topic {
        topic: "Merges".into(),
        question: "Who merges a pull request?".into(),
    };
    let under = |topic: Topic| Move::Live {
        topic: Some(topic),
        found: None,
        text: None,
    };
    let needed =
        |log: &Log, id: NoteId| log.notes().note(id).expect("the note").needed().clone();
    let id = log.live(form())?;
    assert_eq!((needed(&log, id), log.shown()), (form().needed, vec![id]));
    log.move_to(id, Move::Waiting)?;
    let poor = [
        Topic {
            question: " ".into(),
            ..topic.clone()
        },
        Topic {
            topic: format!("ghp_{}", "a1B2".repeat(9)),
            ..topic.clone()
        },
    ];
    for topic in poor {
        assert!(log.move_to(id, under(topic)).is_err());
    }
    log.move_to(id, under(topic.clone()))?;
    assert_eq!(
        (needed(&log, id), log.shown()),
        (Needed::Topic(topic.clone()), vec![])
    );
    assert!(
        log.move_to(id, LIVE).is_err(),
        "it goes by the reader again"
    );
    log.move_to(id, Move::Waiting)?;
    log.move_to(id, LIVE)?;
    assert_eq!(
        needed(&log, id),
        Needed::Topic(topic),
        "its event stays turned down"
    );
    Ok(())
}

/// A live note under a topic is found by its question and stands among the topics, and nothing else shows it until a member
/// gives it an event. Breaks: find those with an event alone; show each live note by itself; keep the event that its reader
/// turned down; or take an event for a note that is over.
#[test]
fn a_question_finds_a_note_that_no_event_brings() -> Outcome {
    let mut log = Log::new();
    let topic = Topic {
        topic: "Merges".into(),
        question: "Who merges a pull request?".into(),
    };
    let Needed::Event(event) = form().needed else {
        return Err("the form names an event".into());
    };
    let id = log.live(Form {
        needed: Needed::Topic(topic.clone()),
        ..form()
    })?;
    let found = |log: &Log| -> Vec<NoteId> {
        let notes = log.notes();
        let answering = notes.answering("Who merges a pull request?");
        let found: Vec<NoteId> = answering.iter().map(|one| one.note.id).collect();
        assert_eq!(notes.topics(&["developer"]).is_empty(), found.is_empty());
        found
    };
    let asked_alone = |log: &Log| {
        log.shown().is_empty()
            && found(log) == [id]
            && log.notes().unplaced().count() == 1
    };
    assert!(asked_alone(&log));
    let reason = format!(
        r#"{{"v":1,"kind":"moment","id":"{id}","at":"{}","by":"dev-1","moment":{{"kind":"unseen","why":"a judgement"}}}}"#,
        now()
    );
    log.text.push_str(&format!("{reason}\n"));
    assert!(asked_alone(&log), "a reason is no event");
    log.give(id, event.clone())?;
    let notes = log.notes();
    let standing = notes.note(id)?;
    assert_eq!(
        (standing.event(), standing.topic()),
        (Some(&event), Some(&topic))
    );
    assert_eq!((log.shown(), found(&log)), (vec![id], vec![id]));
    log.move_to(id, Move::Waiting)?;
    assert_eq!(found(&log), [], "it waits for its reader");
    log.move_to(
        id,
        Move::Live {
            topic: Some(topic),
            found: None,
            text: None,
        },
    )?;
    assert!(asked_alone(&log), "its reader turned the event down");

    let secret = AnyOf::try_from(vec![format!("ghp_{}", "a1B2".repeat(9))])?;
    for has in [
        Vec::new(),
        vec![AnyOf::try_from(vec![" ".to_owned()])?],
        vec![secret],
    ] {
        let poor = Event {
            has,
            ..event.clone()
        };
        assert!(log.give(id, poor.clone()).is_err(), "{poor:?}");
    }
    log.move_to(id, Move::Ended { why: Ending::Built })?;
    assert!(log.give(id, event).is_err(), "it is over");
    assert_eq!(found(&log), [], "it is over");
    Ok(())
}

/// Break: allow every move, and an ended note is shown again.
#[test]
fn a_move_that_does_not_follow_the_note_s_state_is_refused() -> Outcome {
    let mut log = Log::new();
    let id = log.add(form())?;
    assert!(log.move_to(id, Move::Waiting).is_err());
    log.move_to(id, LIVE)?;
    assert!(log.move_to(id, LIVE).is_err());
    let refused = Move::Ended {
        why: Ending::Refused,
    };
    assert!(
        log.move_to(id, refused).is_err(),
        "the reader refuses a note that waits"
    );
    log.move_to(id, Move::Ended { why: Ending::Wrong })?;
    for to in [LIVE, Move::Waiting, Move::Ended { why: Ending::Built }] {
        assert!(log.move_to(id, to.clone()).is_err(), "{to:?}");
    }
    Ok(())
}

/// Break: end the old note once the new one is written, and a note the reader refuses leaves neither.
#[test]
fn a_replaced_note_is_shown_until_the_new_one_is() -> Outcome {
    let mut log = Log::new();
    let old = log.live(form())?;
    let refused = log.add(touching(How::Replaces, old))?;
    log.move_to(
        refused,
        Move::Ended {
            why: Ending::Refused,
        },
    )?;
    assert_eq!(log.shown(), [old]);
    let new = log.live(touching(How::Replaces, old))?;
    assert_eq!(log.shown(), [new]);
    assert_eq!(log.state(old), State::Ended(End::Replaced(new)));
    assert!(log.move_to(old, LIVE).is_err());
    let beside = log.live(touching(How::Extends, new))?;
    assert_eq!(log.shown(), [new, beside]);
    Ok(())
}

/// Break: skip the look at the touched note, and a note replaces one nobody is shown.
#[test]
fn a_note_replaces_a_live_one_and_extends_one_that_is_not_over() -> Outcome {
    let mut log = Log::new();
    let waiting = log.add(form())?;
    assert!(log.add(touching(How::Replaces, waiting)).is_err());
    log.add(touching(How::Extends, waiting))?;
    log.move_to(
        waiting,
        Move::Ended {
            why: Ending::Refused,
        },
    )?;
    assert!(log.add(touching(How::Extends, waiting)).is_err());
    assert!(log.add(touching(How::Extends, "N-0009".parse()?)).is_err());
    let fact = Touch {
        how: How::Replaces,
        what: "F542".parse()?,
    };
    log.add(Form {
        touches: vec![fact],
        ..form()
    })?;
    Ok(())
}

/// Break: drop a field from the check, and a note without it enters.
#[test]
fn a_note_with_an_empty_field_is_refused_by_the_field_s_name() -> Outcome {
    let topic = |topic: &str, question: &str| {
        Needed::Topic(Topic {
            topic: topic.into(),
            question: question.into(),
        })
    };
    let event = |has: &[&str], seen: &str| {
        Needed::Event(Event {
            on: On::Call,
            has: has.iter().map(|word| any_of(&[word])).collect(),
            lacks: Vec::new(),
            command: Vec::new(),
            seen: Shown::At(place(seen)),
        })
    };
    let steps = Without::Steps {
        first: place("a"),
        last: place("b"),
        count: 0,
    };
    let needed = [
        topic("", "Who merges?"),
        topic("Merges", " "),
        event(&[], "a"),
        event(&["a", ""], "a"),
        event(&["a"], ""),
    ];
    let unshown = Without::Unshown { why: String::new() };
    let mut cases: Vec<(&str, Form)> = needed
        .into_iter()
        .map(|needed| ("needed", Form { needed, ..form() }))
        .collect();
    cases.extend([
        (
            "without",
            Form {
                without: unshown,
                ..form()
            },
        ),
        (
            "program",
            Form {
                program: program("git push", ""),
                ..form()
            },
        ),
        (
            "without",
            Form {
                without: Without::Harm(place("")),
                ..form()
            },
        ),
        (
            "without",
            Form {
                without: steps,
                ..form()
            },
        ),
        (
            "source",
            Form {
                source: Source::Session(place("")),
                ..form()
            },
        ),
        (
            "source",
            Form {
                source: Source::Ruling { id: String::new() },
                ..form()
            },
        ),
        (
            "roles",
            Form {
                roles: vec![String::new()],
                ..form()
            },
        ),
        (
            "repositories",
            Form {
                repositories: vec![" ".into()],
                ..form()
            },
        ),
        (
            "learned in",
            Form {
                learned_in: Some(String::new()),
                ..form()
            },
        ),
    ]);
    let approvals = approvals();
    form().checked(&approvals)?;
    for (field, form) in cases {
        let refusal = form.checked(&approvals).expect_err(field);
        assert_eq!(refusal.reason(), format!("the note's `{field}` is empty"));
    }
    Ok(())
}

/// Break: leave a field out of the credential check, and its value enters the log.
#[test]
fn a_credential_in_any_field_is_refused_without_its_value() {
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    let leaks = [
        Form {
            learned_in: Some(secret.clone()),
            ..form()
        },
        Form {
            program: program(&secret, "refuse it"),
            ..form()
        },
        Form {
            without: Without::Harm(place(&secret)),
            ..form()
        },
        Form {
            source: Source::Session(place(&secret)),
            ..form()
        },
        Form {
            text: secret.parse().expect("a text"),
            ..form()
        },
        Form {
            roles: vec![secret.clone()],
            ..form()
        },
    ];
    let approvals = approvals();
    for form in leaks {
        let refusal = form.checked(&approvals).expect_err("a credential");
        assert!(
            refusal.reason().contains("credential"),
            "{}",
            refusal.reason()
        );
        assert!(!refusal.reason().contains(&secret));
    }
}

/// What its writer says of when a note matters finds it, and stands in no list of what members ask about; its reader's topic does
/// both. Breaks: let one of the two hide the other; or list the sentence's name.
#[test]
fn a_writers_sentence_finds_a_note_and_is_no_topic() -> Outcome {
    let mut log = Log::new();
    let when = Topic::when("I push a branch of a fork");
    let found = Topic {
        topic: "Merges".into(),
        question: "Who merges a pull request?".into(),
    };
    let id = log.add(Form {
        needed: Needed::Topic(when.clone()),
        ..form()
    })?;
    let listed = |log: &Log| log.notes().topics(&["developer"]).within(HookRoom::hook());
    log.move_to(id, LIVE)?;
    assert_eq!(listed(&log), "");
    log.move_to(id, Move::Waiting)?;
    let live = Move::Live {
        topic: Some(when.clone()),
        found: Some(found.clone()),
        text: None,
    };
    log.move_to(id, live)?;
    assert_eq!(listed(&log), "Merges");
    let notes = log.notes();
    assert!(notes.note(id)?.topics().eq([&found, &when]));
    assert_eq!(
        notes.unplaced().count(),
        0,
        "its writer said when it matters"
    );
    for question in ["I push a branch of a fork", "Who merges a pull request?"] {
        assert_eq!(notes.answering(question).len(), 1, "{question}");
    }
    Ok(())
}

/// Break: let `command` pass on every event, and a note waits for an answer no event gives.
#[test]
fn a_command_goes_with_an_answer_alone() {
    let on = |on| Form {
        needed: Needed::Event(Event {
            on,
            has: vec![any_of(&["denied"])],
            lacks: Vec::new(),
            command: vec![any_of(&["git push"])],
            seen: Shown::At(place("denied")),
        }),
        ..form()
    };
    let approvals = approvals();
    assert!(on(On::Answer).checked(&approvals).is_ok());
    for other in [On::Written, On::Created, On::Message, On::Call] {
        assert!(on(other).checked(&approvals).is_err(), "{other:?}");
    }
}

/// Break: take an empty list of forms, and its event matches nothing for good.
#[test]
fn a_word_without_a_form_is_none() {
    assert_eq!(AnyOf::try_from(Vec::new()), Err(NoForm));
    assert!(serde_json::from_str::<AnyOf>("[]").is_err());
}

/// Breaks: count bytes, and 400 letters of two bytes are too long; let a line break in, and a text goes on as a line of
/// its own.
#[test]
fn a_text_is_one_line_of_at_most_four_hundred_characters() -> Outcome {
    assert_eq!(
        "é".repeat(400).parse::<Text>()?.to_string().chars().count(),
        400
    );
    assert_eq!("a".repeat(401).parse::<Text>(), Err(TextError::Long(401)));
    assert_eq!(" \n".parse::<Text>(), Err(TextError::Empty));
    for broken in ["a\nb", "a\u{1b}[1mb", "a\u{2028}b"] {
        assert_eq!(
            broken.parse::<Text>(),
            Err(TextError::Control),
            "{broken:?}"
        );
    }
    Ok(())
}

/// Break: read a stored text with the limit of today, and a lowered limit hides the notes written before it.
#[test]
fn a_stored_text_reads_at_any_length_and_a_new_one_does_not() -> Outcome {
    let mut log = Log::new();
    let id = log.live(form())?;
    let long = "a".repeat(401);
    log.text = log.text.replace(&form().text.to_string(), &long);
    let notes = log.notes();
    let standing = notes.note(id)?;
    assert_eq!(standing.note.form.text.to_string(), long);
    let refusal = standing
        .note
        .form
        .clone()
        .checked(&log.approvals)
        .expect_err("401");
    assert!(refusal.reason().contains("401"), "{}", refusal.reason());
    Ok(())
}

/// Break: check the topic alone, and an error a reader quotes takes its token into the log.
#[test]
fn a_reason_with_a_credential_moves_nothing() -> Outcome {
    let mut log = Log::new();
    let id = log.add(form())?;
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    let because = format!("the call failed: {secret}");
    let refusal = log.notes().move_to(
        id,
        Moving {
            to: LIVE,
            because: &because,
        },
        reader(),
        &log.approvals,
    );
    let refusal = refusal.expect_err("a credential");
    assert!(
        refusal.reason().contains("credential"),
        "{}",
        refusal.reason()
    );
    assert!(!refusal.reason().contains(&secret));
    Ok(())
}

/// Break: compare the quotes too, and a file that changes brings up no note that quotes another line of it.
#[test]
fn the_notes_on_a_source_are_found_by_its_place_until_they_end() -> Outcome {
    let mut log = Log::new();
    let file = |path: &str| Source::File {
        repository: "ada/company".parse().expect("a repo"),
        path: path.into(),
        quote: "another line".into(),
    };
    let on_flow = log.live(form())?;
    let decided = Source::Decision {
        id: "P-0005".parse()?,
    };
    let on_decision = log.add(Form {
        source: decided.clone(),
        ..form()
    })?;
    let resting = |log: &Log, source: &Source| -> Vec<NoteId> {
        log.notes()
            .resting_on(source)
            .map(|standing| standing.note.id)
            .collect()
    };
    assert_eq!(resting(&log, &file("docs/flow.md")), [on_flow]);
    assert_eq!(resting(&log, &file("docs/org.md")), []);
    assert_eq!(resting(&log, &decided), [on_decision]);
    log.move_to(
        on_flow,
        Move::Ended {
            why: Ending::Overturned,
        },
    )?;
    assert_eq!(resting(&log, &file("docs/flow.md")), []);
    Ok(())
}

/// Break: stop at the first line that does not read, and no note after it is shown.
#[test]
fn a_damaged_line_costs_a_reader_that_line_and_stops_a_writer() -> Outcome {
    let mut log = Log::new();
    let first = log.live(form())?;
    let second = log.live(form())?;
    let whole = log.text.clone();
    let later = r#"{"v": 2, "kind": "added", "id": "N-0003"}"#;
    let text = whole.replacen('\n', &format!("\n{{cut\n{later}\n"), 1);
    let (notes, unread) = Notes::readable(&text);
    let shown: Vec<NoteId> = notes.live().map(|standing| standing.note.id).collect();
    assert_eq!(shown, [first, second]);
    assert!(matches!(
        unread[..],
        [LogError::Unread { line: 2, .. }, LogError::Version { .. }]
    ));
    assert!(text.parse::<Notes>().is_err());
    assert_eq!(Notes::readable(&whole).1.len(), 0);
    Ok(())
}

/// Break: let notes that lack a line take a row, and the new note gets the id of the one left out.
#[test]
fn notes_that_lack_a_line_take_no_row() -> Outcome {
    let mut log = Log::new();
    let first = log.add(form())?;
    log.add(form())?;
    let text = log.text.replacen(
        r#""v": 1, "kind": "added", "id": "N-0002""#,
        r#""v": 2, "id": "N-0002""#,
        1,
    );
    let (notes, unread) = Notes::readable(&text);
    assert_eq!(unread.len(), 1);
    let checked = form().checked(&log.approvals)?;
    assert!(notes.add(checked, "dev-1", None, now()).is_err());
    let moved = notes.move_to(
        first,
        Moving {
            to: LIVE,
            because: "read against main",
        },
        reader(),
        &log.approvals,
    );
    assert!(moved.is_err());
    Ok(())
}

/// Breaks: count the notes held, and a log without its first line gives the last id again; let a second row of an id
/// in, and it takes the first one's place.
#[test]
fn an_id_is_given_once() -> Outcome {
    let mut log = Log::new();
    log.add(form())?;
    let second = log.add(form())?;
    let (_, rest) = log.text.split_once('\n').expect("two lines");
    log.text = rest.to_owned();
    assert_eq!(log.add(form())?.to_string(), "N-0003");
    let line = log.text.lines().next().expect("a line").to_owned();
    let twice = format!("{}{line}\n", log.text);
    assert!(
        matches!(twice.parse::<Notes>(), Err(LogError::Repeated { id, .. }) if id == second.to_string())
    );
    let (notes, unread) = Notes::readable(&twice);
    assert_eq!((notes.waiting().count(), unread.len()), (2, 1));
    Ok(())
}

/// The line a later co reads. Break: rename a field or a kind, and a written log no longer reads.
#[test]
fn a_note_s_line_keeps_its_form() -> Outcome {
    let mut log = Log::new();
    let id = log.live(form())?;
    log.move_to(
        id,
        Move::Ended {
            why: Ending::Unhelpful,
        },
    )?;
    let lines: Vec<&str> = log.text.lines().collect();
    assert_eq!(
        lines,
        [
            r#"{"v": 1, "kind": "added", "id": "N-0001", "at": "2026-12-22T14:00:00+00:00", "by": "dev-1", "task": "T-0036", "text": "The App can't push a workflow file: commit it apart.", "needed": {"kind": "event", "on": "answer", "has": [["refusing to allow a GitHub App", "without `workflows` permission"]], "lacks": [], "command": [], "seen": {"kind": "at", "session": "0b9d3c52-6f1e-4a7b-9c58-2d4e8f1a7b36", "entry": "5f1c-a7", "quote": "! [remote rejected]"}}, "without": {"kind": "harm", "session": "0b9d3c52-6f1e-4a7b-9c58-2d4e8f1a7b36", "entry": "5f1c-a7", "quote": "! [remote rejected]"}, "source": {"kind": "file", "repository": "ada/company", "path": "docs/flow.md", "quote": "never a workflow file"}, "touches": [], "roles": ["developer"], "repositories": [], "learned_in": "ada/company"}"#,
            r#"{"v": 1, "kind": "moved", "id": "N-0001", "at": "2026-12-22T14:00:00+00:00", "by": "reader-1", "to": {"kind": "live"}, "because": "read against main"}"#,
            r#"{"v": 1, "kind": "moved", "id": "N-0001", "at": "2026-12-22T14:00:00+00:00", "by": "reader-1", "to": {"kind": "ended", "why": "unhelpful"}, "because": "read against main"}"#,
        ]
    );
    Ok(())
}

/// Nearest is the note with the rarer words, whatever the text's case; a waiting note and one without a word of it stay
/// out. Break: weigh each word alike.
#[test]
fn a_text_finds_the_live_notes_nearest_to_it() -> Result<(), Refusal> {
    let mut log = Log::new();
    let with = |text: &str| Form {
        text: text.parse().expect("a text"),
        ..form()
    };
    let push = log.live(with("Push the branch before the review of a branch."))?;
    let review = log.live(with("A review reads the branch, never the ledger."))?;
    let ledger = log.live(with("The ledger has one writer."))?;
    log.live(with("Nothing of it stands here."))?;
    log.add(with("The ledger waits."))?;
    let notes = log.notes();
    let near = notes.near("Which LEDGER, and which review of the branch?");
    let found: Vec<_> = near
        .iter()
        .map(|near| (near.note.note.id, near.held, near.of))
        .collect();
    assert_eq!(found, [(review, 3, 3), (push, 2, 3), (ledger, 1, 3)]);
    let rare = notes.near("push the ledger");
    assert_eq!(
        rare[0].note.note.id, push,
        "one note holds `push`, two newer ones `ledger`"
    );
    Ok(())
}

#[test]
fn a_note_goes_live_with_its_text_put_right() -> Result<(), Refusal> {
    let mut log = Log::new();
    let id = log.add(form())?;
    let live = |text: &str| Move::Live {
        topic: None,
        found: None,
        text: serde_json::from_str(&format!("{text:?}"))
            .expect("a text as the log reads one"),
    };
    let long = "a".repeat(Text::LONGEST + 1);
    let token = format!("ghp_{}", "a1B2".repeat(9));
    for text in ["", long.as_str(), token.as_str()] {
        assert!(log.move_to(id, live(text)).is_err(), "{text}");
    }
    log.move_to(id, live("It waits 60 s."))?;

    let text =
        |log: &Log| Ok::<_, Refusal>(log.notes().note(id)?.note.form.text.to_string());
    assert_eq!(text(&log)?, "It waits 60 s.");
    log.move_to(id, Move::Waiting)?;
    log.move_to(id, LIVE)?;
    assert_eq!(text(&log)?, "It waits 60 s.", "a later reading keeps it");
    Ok(())
}

/// A question answers from the notes that hold a telling word of it, and one that is only ids from those that are, rest
/// on or speak of one: a ledger of few notes has none for the rest. Break: read an id as words.
#[test]
fn a_question_that_is_an_id_finds_what_rests_on_it() -> Outcome {
    let mut log = Log::new();
    let with = |text: &str, source: Source| Form {
        text: text.parse().expect("a text"),
        source,
        ..form()
    };
    let ruling = |id: &str| Source::Ruling { id: id.to_owned() };
    let decided = Source::Decision {
        id: "P-0002".parse()?,
    };
    let push = log.live(with("Bake once a day.", decided))?;
    let spoken = log.live(with("The oven came with P-0003.", ruling("D-001")))?;
    let ruled = log.live(with("A washed tray dries.", ruling("D-004")))?;
    let notes = log.notes();
    let found = |question: &str| -> Vec<NoteId> {
        let answering = notes.answering(question);
        answering.iter().map(|standing| standing.note.id).collect()
    };
    assert_eq!(found("P-0002"), [push]);
    assert_eq!(found("p-0003, d-004"), [spoken, ruled]);
    assert_eq!(found(&ruled.to_string()), [ruled]);
    assert_eq!(found("T-0005"), []);
    assert_eq!(found("P-0006"), []);
    let waits = log.add(with("The cellar waits.", ruling("D-005")))?;
    let notes = log.notes();
    for (question, alone) in [
        (push.to_string(), true),
        (format!("{push}, n-0002"), true),
        (format!("{push} P-0002"), false),
        (format!("{push} bread"), false),
        (waits.to_string(), false),
        ("P-0002".to_owned(), false),
    ] {
        assert_eq!(notes.asks_notes(&question), alone, "{question}");
    }
    assert!(Notes::asks_for("P-0002 n-0001", push));
    assert!(!Notes::asks_for("P-0002", push), "it rests on it alone");
    Ok(())
}

/// A question brings the notes that hold two of its words, or its only one, a name counted as one word: a single ordinary
/// word names no subject. Break: take a note for one word.
#[test]
fn a_question_brings_the_notes_of_its_subject_alone() -> Result<(), Refusal> {
    let mut log = Log::new();
    let with = |text: &str| Form {
        text: text.parse().expect("a text"),
        ..form()
    };
    let oven = log.live(with("Bake bread of the shop in the oven, never beside it."))?;
    let delivery = log.live(with(
        "example.org's delivery takes the morning van alone: check it first.",
    ))?;
    let notes = log.notes();
    let found = |question: &str| -> Vec<NoteId> {
        let answering = notes.answering(question);
        answering.iter().map(|standing| standing.note.id).collect()
    };
    assert_eq!(found("Where do I bake bread?"), [oven]);
    assert_eq!(found("the oven"), [oven]);
    assert_eq!(
        found("May example.org delivery use an older van?"),
        [delivery]
    );
    for unknown in [
        "How long must one bake a cake?",
        "What do we check before opening?",
        "What does example.org cost a month?",
        "Which of the drawers holds the spare key?",
    ] {
        assert_eq!(found(unknown), [], "{unknown}");
    }
    Ok(())
}

/// The topics that hold the most notes stay when not all fit, the rest is counted, and a hook's room is never passed.
/// Break: count no room for the last words.
#[test]
fn the_topics_stay_within_one_hooks_output() -> Result<(), Refusal> {
    let mut log = Log::new();
    let mut found_by = |topic: String| {
        let id = log.add(form())?;
        let found = Some(Topic {
            topic,
            question: "What holds here?".into(),
        });
        log.move_to(
            id,
            Move::Live {
                topic: None,
                found,
                text: None,
            },
        )
    };
    let kept = "zebra crossings of the lane";
    found_by(kept.into())?;
    found_by(kept.into())?;
    for n in 0..90 {
        found_by(format!("{n} {}", "a long topic of the store ".repeat(5)))?;
    }
    let topics = log.notes().topics(&["developer"]);
    let list = topics.within(HookRoom::hook());
    let (named, more) = list.rsplit_once(", and ").expect("some are left out");
    assert!(named.ends_with(kept), "{named}");
    let left: usize = more
        .strip_suffix(" more")
        .and_then(|n| n.parse().ok())
        .expect("a count");
    assert_eq!(named.split(", ").count() + left, 91);
    assert!(
        (HookRoom::KEPT - 200..=HookRoom::KEPT).contains(&list.len()),
        "{}",
        list.len()
    );
    assert_eq!(topics.within(HookRoom::endless()).split(", ").count(), 91);
    assert_eq!(
        log.notes().topics(&["reviewer"]).within(HookRoom::hook()),
        ""
    );
    Ok(())
}

/// Break: end the sentence at each stop, also one inside a number or a name.
#[test]
fn a_list_names_a_note_by_its_first_sentence() -> Outcome {
    for (text, first) in [
        (
            "Bake at 3.5 degrees in `oven.rs`. Then wait.",
            "Bake at 3.5 degrees in `oven.rs`.",
        ),
        ("Is the oven cold? Light it.", "Is the oven cold?"),
        ("One sentence without an end", "One sentence without an end"),
    ] {
        assert_eq!(text.parse::<Text>()?.first_sentence(), first);
    }
    Ok(())
}

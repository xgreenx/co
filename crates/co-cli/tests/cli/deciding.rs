//! The owner's answers in the ledger of the company's store: each stands there once, for the row that asked.

use std::{
    error::Error,
    slice,
    sync::Arc,
};

use co_cli::cmd::daemon::deciding::LedgerDecides;
use co_core::{
    Build,
    Config,
    DecisionId,
    StaffLimits,
    Way,
};
use co_fixtures::{
    settings::{
        configured,
        settings,
    },
    tasks::{
        TaskFolder,
        session,
    },
};
use co_ledger::{
    Signature,
    decisions::{
        Ledger,
        Level,
        Line,
        Reader,
        Wanted,
    },
    notes::{
        End,
        Ending,
        Form,
        JUDGE,
        Move,
        Moving,
        Needed,
        Notes,
        Source,
        State,
        Topic,
        Without,
    },
};
use co_messages::{
    awaited::Put,
    button::Mark,
    msg::question::{
        Decides as _,
        OwnersAnswer,
    },
    question::About,
    word::{
        Said,
        Word,
    },
};
use co_store::log::LogRow as _;

const PLAN: &str =
    "| task | owner | state |\n|---|---|---|\n| Menu the menu | dev-1 | open |\n";

/// The word `n` of the owner's, an answer in words of its own.
fn answer(n: u32) -> Said {
    let text = "Only the drinks.\nThe rest waits.".to_owned();
    Said {
        id: format!("W-{n:04}").parse().expect("a word's id"),
        form: format!("{n:032x}").parse().expect("a form's number"),
        at: "2026-12-18T12:00:00+00:00".parse().expect("a moment"),
        browser: "this Mac, Safari".to_owned(),
        way: Way::Inside,
        sentence: "Item 1, “Does the menu go live?”: Only the drinks. The rest waits."
            .to_owned(),
        word: Some(Word::Answer {
            item: 1,
            mark: Mark::of(&"the item").expect("a mark"),
            text,
        }),
        files: Vec::new(),
    }
}

/// Breaks: refuse an answer whose older decision was replaced meanwhile, or let it end nothing; add a decision with
/// each call; cut the owner's words; lose the question they answer; let one of a row hold for its whole task; refuse the answer to a row that left the
/// plan.
#[test]
fn an_answer_is_one_decision_however_often_it_is_recorded() {
    let folder = TaskFolder::open();
    let task = folder.create("The menu", &session("local_manager"));
    std::fs::write(folder.root().join(&task.id).join("plan.md"), PLAN).expect("a plan");
    let build = Build::compiled();
    let decides = LedgerDecides {
        store: Arc::clone(folder.shared()),
        settings: settings(StaffLimits::default()),
        build,
    };
    let decide = |said: &Said, row: &str, replaces: Option<DecisionId>| {
        let about: About = format!("{}/{row}", task.id).parse().expect("a row");
        let settles = "Only the drinks go live.";
        let put = Put {
            n: 1,
            task: Some(about.task.clone()),
            text: "Does the menu go live?".to_owned(),
        };
        let answer = OwnersAnswer {
            about: &about,
            settles,
            put: Some(&put),
            replaces,
            chosen: false,
            difference: None,
            said,
        };
        decides.decide(&answer).expect("it is recorded")
    };
    let first = decide(&answer(1), "Menu", None);
    assert_eq!(decide(&answer(1), "Menu", None), first);
    let second = decide(&answer(2), "Gone", None);
    assert_ne!(second, first);

    let log = folder.shared().read_log(Line::FOLDER).expect("the log");
    let ledger: Ledger = log.parse().expect("a ledger");
    let rows = |id: DecisionId| {
        let decision = ledger.recorded(id).expect("it stands");
        assert_eq!(decision.words, "Only the drinks.\nThe rest waits.");
        let question = decision.question.as_ref().expect("the question");
        assert_eq!(
            (question.item, question.text.as_str()),
            (Some(1), "Does the menu go live?")
        );
        // Nobody asked the owner what to build, so `co next` asks the task's lead.
        assert_eq!(decision.wanted, Some(Wanted::Unsaid));
        match &decision.reach.as_ref().expect("a reach").level() {
            Level::Task { rows, .. } => {
                rows.iter().map(ToString::to_string).collect::<Vec<_>>()
            }
            other => panic!("it holds for the task alone: {other:?}"),
        }
    };
    assert_eq!(rows(first), ["Menu"]);
    assert!(rows(second).is_empty());
    assert_eq!(ledger.recorded(DecisionId::after(2)), None);
    assert!(
        folder
            .file(&task.id, "decisions.md")
            .contains(&first.to_string())
    );

    // Two answers end the same decision: the later one finds it replaced, and stands all the same.
    let third = decide(&answer(3), "Menu", Some(first));
    let fourth = decide(&answer(4), "Menu", Some(first));
    let log = folder.shared().read_log(Line::FOLDER).expect("the log");
    let ledger: Ledger = log.parse().expect("a ledger");
    let supersedes = |id| ledger.recorded(id).expect("it stands").supersedes;
    assert_eq!((supersedes(third), supersedes(fourth)), (Some(first), None));
    assert_eq!(
        [first, third, fourth].map(|id| ledger.stands(id)),
        [false, true, true]
    );
}

/// Breaks: let an answer in the owner's own words owe no word where the settings ask for one; or let a choice that he pressed owe one.
#[test]
fn an_answer_in_own_words_owes_a_word() -> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let task = folder.create("The menu", &session("local_manager"));
    std::fs::write(folder.root().join(&task.id).join("plan.md"), PLAN)?;
    let build = Build::compiled();
    let about: About = format!("{}/Menu", task.id).parse()?;
    let owes = |n: u32, asks_word: bool, chosen: bool| -> Result<bool, Box<dyn Error>> {
        let mut config = Config::load(&build)?;
        config.routing.asks_word = asks_word;
        let decides = LedgerDecides {
            store: Arc::clone(folder.shared()),
            settings: configured(config, StaffLimits::default()),
            build: build.clone(),
        };
        let id = decides.decide(&OwnersAnswer {
            about: &about,
            settles: "Only the drinks go live.",
            put: None,
            replaces: None,
            chosen,
            difference: None,
            said: &answer(n),
        })?;
        let ledger: Ledger = folder.shared().read_log(Line::FOLDER)?.parse()?;
        Ok(ledger.recorded(id).ok_or("it stands")?.owes_word)
    };
    assert!(owes(1, true, false)?);
    assert!(!owes(2, true, true)?);
    assert!(!owes(3, false, false)?);
    Ok(())
}

/// Break: give every reader of the answer what the question quotes of an order that stays with a closed task's members.
#[test]
fn an_answer_on_a_closed_tasks_order_keeps_its_question() -> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let task = folder.create("The menu", &session("local_manager"));
    std::fs::write(folder.root().join(&task.id).join("plan.md"), PLAN)?;
    folder.create_up_to("T-0008", "Sealed", &session("local_keeper"));
    let order = r#"{"v":1,"kind":"added","id":"P-0001","at":"2026-12-01T10:00:00+00:00","said":"2026-12-01","words":"Hide the key.","settles":"The key is hidden.","task":"T-0008","source":"chat:1","supersedes":""}"#;
    let word = r#"{"v":1,"kind":"said","order":"P-0001","otherwise":[{"id":"P-0001/d1","on":{"sentence":"Hide the key."},"instead":{"proposed":"it lies open","why":"nobody comes"}}],"by":"ada","at":"2026-12-01T11:00:00+00:00"}"#;
    let log = folder.root().join("decisions/events.jsonl");
    std::fs::create_dir_all(log.parent().ok_or("a folder")?)?;
    std::fs::write(&log, format!("{order}\n{word}\n"))?;
    let decides = LedgerDecides {
        store: Arc::clone(folder.shared()),
        settings: settings(StaffLimits::default()),
        build: Build::compiled(),
    };
    let about: About = format!("{}/Menu", task.id).parse()?;
    let asked = "May it be done otherwise than you said (P-0001/d1), so: it lies open?";
    let put = Put {
        n: 7,
        task: Some(task.id.parse()?),
        text: format!("{asked}\nYou said: “Hide the key.”"),
    };
    let id = decides.decide(&OwnersAnswer {
        about: &about,
        settles: &format!("{asked} the owner: later"),
        put: Some(&put),
        replaces: None,
        chosen: false,
        difference: Some("P-0001/d1".parse()?),
        said: &answer(1),
    })?;
    let ledger: Ledger = folder.shared().read_log(Line::FOLDER)?.parse()?;
    let recorded = ledger.recorded(id).ok_or("it stands")?;
    assert!(!recorded.settles.contains("lies open"), "{recorded:?}");
    let anybody = Reader::anybody(Build::compiled().closed_tasks()?);
    let question = anybody.question(recorded).ok_or("a question")?;
    assert!(
        question.is_err() || question.is_ok_and(|text| !text.contains("key")),
        "the quoted words"
    );
    let members = "T-0008".parse()?;
    let members = Reader::members(&members, Build::compiled().closed_tasks()?);
    assert_eq!(members.question(recorded), Some(Ok(put.text)));
    Ok(())
}

/// An answer that replaces a decision does to the notes on that one what `co decision add` does. Break: leave them as they are.
#[test]
fn an_answer_sends_the_notes_on_what_it_replaces_back() -> Result<(), Box<dyn Error>> {
    let folder = TaskFolder::open();
    let task = folder.create("The menu", &session("local_manager"));
    std::fs::write(folder.root().join(&task.id).join("plan.md"), PLAN)?;
    let settings = settings(StaffLimits::default());
    let approvals = &settings.now().config.approvals;
    let store = folder.shared();
    let decides = LedgerDecides {
        store: Arc::clone(store),
        settings,
        build: Build::compiled(),
    };
    let about: About = format!("{}/Menu", task.id).parse()?;
    let decide = |said: &Said, replaces| {
        let answer = OwnersAnswer {
            about: &about,
            settles: "Only the drinks go live.",
            put: None,
            replaces,
            chosen: false,
            difference: None,
            said,
        };
        decides.decide(&answer)
    };
    let first = decide(&answer(1), None)?;
    let form = Form {
        text: "Only drinks are on the menu.".parse()?,
        needed: Needed::Topic(Topic::when("You add a dish.")),
        program: None,
        without: Without::Said { id: first },
        source: Source::Decision { id: first },
        touches: Vec::new(),
        roles: Vec::new(),
        repositories: Vec::new(),
        learned_in: None,
    };
    let signature = Signature {
        by: "reader",
        at: "2026-12-18T12:00:00+00:00".parse()?,
    };
    let mut ids = Vec::new();
    for by in ["ada", JUDGE] {
        let form = form.clone().checked(approvals)?;
        let (added, line) = Notes::of(&**store)?.add(form, by, None, signature.at)?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "note"))?;
        let moving = Moving {
            to: Move::Live {
                topic: None,
                found: None,
                text: None,
            },
            because: "read",
        };
        let notes = Notes::of(&**store)?;
        let (_, line) = notes.move_to(added.note.id, moving, signature, approvals)?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "note"))?;
        ids.push(added.note.id);
    }
    decide(&answer(2), Some(first))?;
    let notes = Notes::of(&**store)?;
    let states: Vec<State> = ids
        .iter()
        .map(|id| notes.note(*id).map(|standing| standing.state))
        .collect::<Result<_, _>>()?;
    let over = State::Ended(End::Moved(Ending::Overturned));
    assert_eq!(states, [State::Waiting, over]);

    // A damaged line of the notes keeps no answer of the owner's out of the ledger.
    let torn = ["{torn".to_owned()];
    store.write(|write| write.add_lines("notes", &torn, "note"))?;
    let last = decide(&answer(3), None)?;
    let next = decide(&answer(4), Some(last))?;
    assert_eq!(
        Ledger::of(&**store)?.recorded(next).map(|next| next.id),
        Some(next)
    );
    Ok(())
}

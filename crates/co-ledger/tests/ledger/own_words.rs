//! What a reader gets of the owner's texts behind a decision, and the one block that puts them before whoever works on a row.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    error::Error,
};

use co_core::{
    Build,
    company::OWNER,
};
use co_fixtures::tasks::{
    TaskFolder,
    session,
};
use co_ledger::{
    Projects,
    Signature,
    decisions::{
        Draft,
        Ends,
        Kept,
        Ledger,
        Level,
        Message,
        Moment,
        OwnerAsked,
        Piece,
        Reach,
        Reader,
        RowName,
        Source,
        Texts,
        Tie,
    },
};
use co_store::{
    stamp::UtcDay as _,
    store::{
        ReadStore,
        StoreError,
    },
    task::Tasks,
};

use crate::decisions::approvals;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const PLAN: &str = "| task | owner | state |\n|---|---|---|\n| Tea | dev-1 | open |\n| Cake | dev-2 | open |\n";

/// A company with T-0001, whose rows are [`PLAN`], and T-0008, whose texts stay with its members: `local_keeper` is one.
struct Shop {
    folder: TaskFolder,
}

/// The message `n` with `text`.
fn message(n: u32, text: &str) -> Outcome<Message> {
    Ok(Message {
        id: format!("0a1b2c3d-0000-4000-8000-{n:012}").parse()?,
        session: "5e6f7a8b-9c0d-4e1f-8a2b-3c4d5e6f7a8b".to_owned(),
        at: format!("2026-12-17T09:{n:02}:00+00:00").parse()?,
        text: text.to_owned(),
        kept: Vec::new(),
    })
}

impl Shop {
    fn open() -> Outcome<Shop> {
        let folder = TaskFolder::open();
        folder.staffed();
        folder.create_up_to("T-0008", "Sealed", &session("local_keeper"));
        std::fs::write(folder.root().join("T-0001/plan.md"), PLAN)?;
        Ok(Shop { folder })
    }

    /// Records a decision of `task` on `words` of `message`, for `level`.
    fn decide(
        &self,
        task: &str,
        (message, words): (&Message, &str),
        level: Level,
    ) -> Outcome<String> {
        self.decide_with(task, (message, words), level, |draft| draft)
    }

    fn decide_with(
        &self,
        task: &str,
        (message, words): (&Message, &str),
        level: Level,
        with: impl FnOnce(Draft) -> Draft,
    ) -> Outcome<String> {
        let ends = match &level {
            Level::Task { .. } => Ends::Task,
            _ => Ends::Replaced,
        };
        let reach = Reach::of(level, ends)?;
        let draft = Draft {
            said: message.at.into(),
            words: words.to_owned(),
            settles: format!("on {words}"),
            task: Some(task.to_owned()),
            source: "chat:1".parse()?,
            supersedes: None,
            owes_word: false,
            reach: Some(reach),
            keeps: None,
            wanted: None,
            word: None,
            message: Some(message.id.clone()),
            question: None,
        };
        let store = self.folder.store();
        let checked = with(draft).checked(&approvals(), store)?;
        let ledger = Ledger::of(store)?;
        let (decision, line) =
            ledger.add(checked, "2026-12-17T10:00:00+00:00".parse()?)?;
        let lines: Vec<_> = ledger.keep(message).into_iter().chain([line]).collect();
        store.write(|write| write.add_rows(&lines, "a decision"))?;
        Ok(decision.id.to_string())
    }

    /// What the member `local_<key>` may have of the texts behind `decision`.
    fn texts(&self, key: &str, decision: &str) -> Outcome<Texts> {
        let store = self.folder.store();
        let ledger = Ledger::of(store)?;
        let decision = ledger
            .recorded(decision.parse()?)
            .ok_or("no such decision")?;
        let session = session(&format!("local_{key}"));
        let reader =
            Reader::member(store.reading(), &session, Build::compiled().closed_tasks()?);
        Ok(ledger.texts(decision, store, &reader))
    }

    /// The block for `rows` of T-0001, for a conversation that has `has`, with `room`.
    fn told(
        &self,
        rows: &[&str],
        has: &BTreeSet<String>,
        room: usize,
    ) -> Outcome<(String, Vec<String>)> {
        let store = self.folder.store();
        let task = store.load("T-0001")?;
        let ledger = Ledger::of(store)?;
        let moment = Moment::at(store, store.now().utc_day());
        let projects = Projects::of(&Build::compiled())?;
        let holding = ledger.holding(&task, &projects, &moment);
        let rows: Vec<RowName> = rows
            .iter()
            .map(|row| row.parse())
            .collect::<Result<_, _>>()?;
        let piece = Piece {
            task: &task,
            rows: &rows,
            features: &BTreeSet::new(),
        };
        let reader = Reader::anybody(Build::compiled().closed_tasks()?);
        let words = ledger.own_words(piece, (&holding, &moment), store, &reader);
        let told = words.told(has, room);
        Ok((told.to_string(), told.bodies()))
    }
}

/// For `rows` of `task`, all of it without one.
fn of_task(task: &str, rows: &[&str]) -> Outcome<Level> {
    Ok(Level::Task {
        task: task.parse()?,
        rows: rows
            .iter()
            .map(|row| row.parse())
            .collect::<Result<_, _>>()?,
    })
}

/// A decision of a closed task for the whole company gives others its own words alone, and its members all. Breaks: ask whose
/// the decision is for in place of where it was recorded; let an open task's decision on the same message free it; or leave
/// out the question.
#[test]
fn the_rest_of_a_closed_tasks_message_stays_with_its_members() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Lock the door. The key is under the mat.")?;
    let asked = |draft| Draft {
        question: Some(OwnerAsked {
            item: Some(7),
            task: Some("T-0008".parse().expect("a task")),
            text: "Who has the key?".to_owned(),
            kept: Vec::new(),
        }),
        ..draft
    };
    shop.decide_with("T-0008", (&said, "Lock the door."), Level::Company, asked)?;
    shop.decide("T-0001", (&said, "Lock the door."), Level::Company)?;
    for decision in ["P-0001", "P-0002"] {
        let other = shop.texts("developer", decision)?;
        assert_eq!(
            (other.text.as_str(), &other.question),
            ("Lock the door.", &None)
        );
        assert_eq!(
            other.to_string(),
            "the rest stays with the members of T-0008"
        );
    }
    let member = shop.texts("keeper", "P-0001")?;
    assert_eq!((member.text, member.kept_by), (said.text, None));
    assert_eq!(member.question.as_deref(), Some("Who has the key?"));
    Ok(())
}

/// Breaks: show the marked words to everybody, or to nobody; or show a text that names a closed task without a mark, as one
/// kept before the task was closed does.
#[test]
fn a_marked_part_of_an_open_tasks_message_is_hidden_from_others_alone() -> Outcome {
    let shop = Shop::open()?;
    let sealed = "T-0008 pays in gold.";
    let mut said = message(1, &format!("Sell tea. {sealed} Sell cake."))?;
    let task = "T-0008".parse()?;
    said.kept.extend(Kept::of(&task, sealed, &said.text));
    shop.decide("T-0001", (&said, "Sell tea."), Level::Company)?;
    let other = shop.texts("developer", "P-0001")?.text;
    assert!(
        other.starts_with("Sell tea. [left out") && other.ends_with("Sell cake."),
        "{other}"
    );
    assert!(!other.contains("gold"), "{other}");
    assert_eq!(shop.texts("keeper", "P-0001")?.text, said.text);

    let unmarked = message(2, "Sell milk. T-0008 waits.")?;
    let id = shop.decide("T-0001", (&unmarked, "Sell milk."), Level::Company)?;
    assert_eq!(shop.texts("developer", &id)?.text, "Sell milk.");
    Ok(())
}

/// The order that names the row comes first, its part marked; one for the whole task comes whole without a mark; one for
/// another row does not come. What was replaced says so. Breaks: leave out the whole task's, print a message twice, also for two rows, mark
/// all of it, or show a replaced part as one that holds.
#[test]
fn a_row_reads_each_message_once_and_whole() -> Outcome {
    let shop = Shop::open()?;
    let whole = message(1, "Be quick.\nAnd be kind.")?;
    let tea = message(2, "Sell tea at noon. Sell cake at one. Open at six.")?;
    shop.decide("T-0001", (&whole, "Be quick."), of_task("T-0001", &[])?)?;
    shop.decide(
        "T-0001",
        (&tea, "Open at six."),
        of_task("T-0001", &["Tea"])?,
    )?;
    shop.decide(
        "T-0001",
        (&tea, "Sell tea at noon."),
        of_task("T-0001", &["Tea"])?,
    )?;
    shop.decide(
        "T-0001",
        (&tea, "Sell cake at one."),
        of_task("T-0001", &["Cake"])?,
    )?;
    let seven = message(3, "Open at seven.")?;
    let replaces = Some("P-0002".parse()?);
    shop.decide_with(
        "T-0001",
        (&seven, "Open at seven."),
        of_task("T-0001", &["Cake"])?,
        |draft| Draft {
            supersedes: replaces,
            ..draft
        },
    )?;
    let (told, _) = shop.told(&["Tea"], &BTreeSet::new(), usize::MAX)?;
    assert_eq!(told.matches("Sell cake at one.").count(), 1, "{told}");
    assert!(
        told.contains("> ⟪Sell tea at noon.⟫ Sell cake at one. Open at six.\n"),
        "{told}"
    );
    assert!(told.contains("> Be quick.\n  > And be kind.\n"), "{told}");
    assert!(told.find("Sell tea") < told.find("Be quick"), "{told}");
    assert!(
        told.contains("P-0002 on \"Open at six.\"") && told.contains("Over, "),
        "{told}"
    );
    assert!(!told.contains("seven"), "{told}");
    let (both, _) = shop.told(&["Tea", "Cake"], &BTreeSet::new(), usize::MAX)?;
    assert_eq!(both.matches("> Be quick.\n").count(), 1, "{both}");
    Ok(())
}

/// Breaks: print again what the conversation has, also the summary of an order for the whole task; drop the part to answer with
/// it; or lose a message that has no room, or a short one behind it.
#[test]
fn a_conversation_is_told_what_is_new_and_what_has_no_room() -> Outcome {
    let shop = Shop::open()?;
    let (tea, cake) = (
        message(1, "Sell tea. Smile.")?,
        message(2, &"Bake. ".repeat(200))?,
    );
    shop.decide("T-0001", (&tea, "Sell tea."), of_task("T-0001", &["Tea"])?)?;
    shop.decide("T-0001", (&cake, "Bake."), of_task("T-0001", &[])?)?;
    let (told, bodies) = shop.told(&["Tea"], &BTreeSet::new(), usize::MAX)?;
    assert!(told.contains("Smile."), "{told}");
    let (again, _) = shop.told(&["Tea"], &bodies.into_iter().collect(), usize::MAX)?;
    assert!(
        !again.contains("Smile.") && !again.contains("Bake. Bake."),
        "{again}"
    );
    assert!(
        again.contains("> ⟪Sell tea.⟫") && !again.contains("Summary P-0002"),
        "{again}"
    );
    assert!(
        again.contains("in this conversation already: P-0002\n"),
        "{again}"
    );
    let (short, _) = shop.told(&["Tea"], &BTreeSet::new(), 600)?;
    assert!(
        short.contains("Smile.") && short.contains("1 more had no room"),
        "{short}"
    );
    assert!(short.contains("`co decision show P-0002`"), "{short}");
    let small = message(3, "Open at six.")?;
    shop.decide("T-0001", (&small, "Open at six."), of_task("T-0001", &[])?)?;
    let (short, _) = shop.told(&["Tea"], &BTreeSet::new(), 900)?;
    assert!(
        short.contains("Open at six.") && short.contains("1 more had no room"),
        "{short}"
    );
    Ok(())
}

/// Breaks: print a pasted text whole among the owner's words; say nothing of what is left out; mark the same words in the pasted
/// text; or print as it is a character that nobody sees.
#[test]
fn what_was_pasted_stands_by_its_first_line() -> Outcome {
    let shop = Shop::open()?;
    let text = "<pasted_content id=\"1\">\nA long list\nSell this.\nof teas\n</pasted_content id=\"1\">\nSell this.\nNow\u{202e}.";
    let said = message(1, text)?;
    shop.decide(
        "T-0001",
        (&said, "Sell this."),
        of_task("T-0001", &["Tea"])?,
    )?;
    let (told, _) = shop.told(&["Tea"], &BTreeSet::new(), usize::MAX)?;
    assert!(
        told.contains("[pasted: A long list …]") && !told.contains("of teas"),
        "{told}"
    );
    assert!(told.contains("> ⟪Sell this.⟫\n"), "{told}");
    assert!(
        told.contains("> Now") && !told.contains('\u{202e}'),
        "{told}"
    );
    assert!(told.contains("`co decision show P-0001`"), "{told}");
    Ok(())
}

/// A store that remembers which files it was asked for.
struct Asked<'s> {
    store: &'s ReadStore,
    paths: RefCell<Vec<String>>,
}

impl Tasks for Asked<'_> {
    fn place(&self) -> String {
        self.store.place()
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.paths.borrow_mut().push(path.to_owned());
        self.store.read(path)
    }

    fn folders(&self) -> Result<BTreeSet<String>, StoreError> {
        self.store.folders()
    }

    fn parts(&self, task_id: &str) -> Result<Vec<String>, StoreError> {
        self.store.parts(task_id)
    }
}

/// Breaks: read the intake once more for each decision that cites it; or give one decision the line of another.
#[test]
fn an_intake_that_many_decisions_cite_is_read_once() -> Outcome {
    let shop = Shop::open()?;
    let lines: String = (0..3)
        .map(|n| format!("- **{OWNER}, 2026-12-17T09:0{n}Z, chat**: \"Sell {n}.\"\n"))
        .collect();
    std::fs::write(shop.folder.root().join("T-0001/intake.md"), lines)?;
    let store = shop.folder.store();
    for n in 0..3 {
        let said = message(n, &format!("Sell {n}."))?;
        let source =
            Source::intake("T-0001", usize::try_from(n)? + 1).ok_or("no line")?;
        shop.decide_with(
            "T-0001",
            (&said, &said.text),
            of_task("T-0001", &[])?,
            |draft| Draft {
                source,
                message: None,
                ..draft
            },
        )?;
    }
    let asked = Asked {
        store,
        paths: RefCell::default(),
    };
    let ledger = Ledger::of(store)?;
    let reader = Reader::anybody(Build::compiled().closed_tasks()?);
    for n in 0..3 {
        let id = format!("P-000{}", n + 1).parse()?;
        let decision = ledger.recorded(id).ok_or("no such decision")?;
        assert_eq!(
            ledger.texts(decision, &asked, &reader).text,
            format!("Sell {n}.")
        );
    }
    assert_eq!(*asked.paths.borrow(), ["T-0001/intake.md"]);
    Ok(())
}

/// Breaks: call a copied line proven or whole because its message was found; print what it lacks; or call a message less sure
/// once a copied decision stands on it beside one that was recorded from it.
#[test]
fn a_found_message_is_told_by_its_length_until_it_is_kept() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Sell tea at noon. Sell cake at one.")?;
    let copied = |draft| Draft {
        message: None,
        ..draft
    };
    let level = || of_task("T-0001", &["Tea"]);
    shop.decide_with("T-0001", (&said, "Sell tea at noon."), level()?, copied)?;
    // The helper keeps each message that it records a decision on.
    let store = shop.folder.store();
    let log = shop.folder.root().join("decisions/events.jsonl");
    let lines = std::fs::read_to_string(&log)?;
    let lines = lines.lines().filter(|line| !line.contains("\"message\","));
    std::fs::write(
        &log,
        lines.map(|line| format!("{line}\n")).collect::<String>(),
    )?;
    let signature = Signature {
        by: "manager",
        at: said.at,
    };
    let tie = Tie::of(&said, &["Sell tea at noon.".to_owned()]);
    let line = Ledger::of(store)?.tie("P-0001".parse()?, tie, signature);
    let lines = [line.ok_or("a copy")?];
    store.write(|write| write.add_rows(&lines, "a tie"))?;

    let (told, _) = shop.told(&["Tea"], &BTreeSet::new(), usize::MAX)?;
    let head = format!(
        "found by day and words, and {OWNER} typed 17 characters more, `#task/T-0001/said/{}` on the page, a copied line",
        said.id
    );
    assert!(told.contains(&head), "{told}");
    assert!(!told.contains("Sell cake"), "{told}");

    shop.decide("T-0001", (&said, "Sell cake at one."), level()?)?;
    let (told, _) = shop.told(&["Tea"], &BTreeSet::new(), usize::MAX)?;
    assert!(told.contains("typed in the manager's chat"), "{told}");
    assert!(!told.contains("found by day"), "{told}");
    assert_eq!(told.matches("Summary").count(), 2, "{told}");
    Ok(())
}

/// Breaks: leave what was pasted between two copied halves without a mark; or take a copy that is as long as the message for all
/// of it.
#[test]
fn what_a_copy_lacks_is_marked_and_counted_by_its_words() -> Outcome {
    let pasted = "<pasted_content id=\"1\">\nBurn the shop.\n</pasted_content id=\"1\">";
    let between = message(1, &format!("Look at this: {pasted} and mend it."))?;
    let copy = ["Look at this: and mend it.".to_owned()];
    assert_eq!(
        between.beyond(&copy),
        format!("Look at this: ⟪{pasted}⟫ and mend it.")
    );
    assert_eq!(Tie::of(&between, &copy).longer, 0);

    let said = message(2, "Sell tea. Never on Sunday.")?;
    let joined = ["Sell tea. Sell cake at one, and milk at two.".to_owned()];
    assert_eq!(said.beyond(&joined), "Sell tea. ⟪Never on Sunday.⟫");
    assert_eq!(Tie::of(&said, &joined).longer, "Never on Sunday.".len());
    Ok(())
}

/// Breaks: ask of a message that is kept only where its decisions were recorded, and not whose line they cite.
#[test]
fn a_message_stays_with_the_closed_task_whose_line_a_decision_cites() -> Outcome {
    let shop = Shop::open()?;
    let said = message(1, "Lock the door. The key is under the mat.")?;
    let line = "- **Owner, 2026-12-17T09:01Z, chat**: \"Lock the door.\"\n";
    std::fs::write(shop.folder.root().join("T-0008/intake.md"), line)?;
    let cites = ".tasks/T-0008/intake.md:1".parse()?;
    let of_sealed = |draft| Draft {
        source: cites,
        ..draft
    };
    shop.decide_with(
        "T-0001",
        (&said, "Lock the door."),
        Level::Company,
        of_sealed,
    )?;
    let other = shop.texts("developer", "P-0001")?;
    assert_eq!(other.text, "Lock the door.");
    assert_eq!(shop.texts("keeper", "P-0001")?.text, said.text);
    Ok(())
}

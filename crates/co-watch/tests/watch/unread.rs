//! The unread rows duty: which row is read when, and who hears what was found.

use std::{
    error::Error,
    fs,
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
    DecisionId,
    Refusal,
    StaffLimits,
};
use co_fixtures::settings::configured;
use co_ledger::decisions::{
    Claim,
    HeldRow,
    Ledger,
    RowText,
};
use co_messages::messages::record::Sent;
use co_store::{
    order::Subtask,
    store::Store,
    task::Tasks as _,
};
use co_watch::{
    duty::{
        Duty as _,
        Passed,
    },
    unread::{
        ComparesRows,
        UnreadRows,
    },
};

use crate::duties::Desk;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The staffed task (co-fixtures' `TaskFolder::staffed`).
const TASK: &str = "T-0001";
const LEAD: &str = "local_team-lead";
const WRITER: &str = "local_writer";
const NOW: &str = "2026-12-18T10:00:00Z";
const HEAD: &str = "| task | owner | feature | what | gives | points | state |\n|---|---|---|---|---|---|---|\n";

/// A reader that finds of each row what a test laid down, or gives no answer, and writes that down.
struct Scripted {
    store: Arc<Store>,
    finds: Result<Vec<Claim>, String>,
    asked: Mutex<Vec<String>>,
}

impl ComparesRows for Scripted {
    fn compare(&self, row: &Subtask, order: DecisionId) -> Result<(), Refusal> {
        self.asked.lock().expect("the asks").push(row.to_string());
        let approvals = Config::load(&Build::compiled())
            .expect("settings")
            .approvals;
        let plan = self.store.plan(row.task.as_str()).expect("the plan");
        let held = plan.one_row(&row.row).expect("the row");
        let ledger = Ledger::of(&*self.store)?;
        let held = ledger.compared(
            HeldRow {
                order: ledger.recorded(order).expect("the order"),
                typed: "Ring it.",
                row: RowText::of(&row.task, &held),
                claims: self.finds.as_deref().map_err(Clone::clone),
                at: At::from(NOW.parse::<jiff::Timestamp>().expect("a moment")),
            },
            &approvals,
        );
        let line = held.line();
        self.store
            .write(|write| write.add_rows(slice::from_ref(&line), "read"))
            .expect("a write");
        Ok(())
    }
}

struct Case {
    desk: Desk,
    reads: Arc<Scripted>,
    /// Whether rows rest for the word on an order.
    asks_word: bool,
}

impl Case {
    /// An order on bells, on which `writer` gave the word, and a plan with `rows` and a reader that `finds`.
    fn open(rows: &str, finds: Result<&str, &str>) -> Outcome<Case> {
        let desk = Desk::new();
        desk.hire(WRITER, "writer", "team-lead");
        fs::write(
            desk.store.root().join(TASK).join("plan.md"),
            format!("{HEAD}{rows}"),
        )?;
        let log = desk.store.root().join("decisions");
        fs::create_dir_all(&log)?;
        let order = r#"{"v":1,"kind":"added","id":"P-0001","at":"2026-12-17T10:00:00+00:00","said":"2026-12-17","words":"Ring it.","settles":"It rings","task":"T-0001","source":"chat:1","supersedes":"","owes_word":true,"wanted":{"features":["T-0001/Bell"]}}"#;
        let word = r#"{"v":1,"kind":"said","order":"P-0001","by":"writer","at":"2026-12-17T11:00:00+00:00"}"#;
        fs::write(log.join("events.jsonl"), format!("{order}\n{word}\n"))?;
        let claim = |otherwise: &str| {
            vec![Claim {
                sentence: "Ring it.".to_owned(),
                otherwise: otherwise.to_owned(),
            }]
        };
        let reads = Scripted {
            store: Arc::clone(&desk.store),
            finds: finds.map(claim).map_err(str::to_owned),
            asked: Mutex::default(),
        };
        Ok(Case {
            desk,
            reads: Arc::new(reads),
            asks_word: true,
        })
    }

    /// A pass: which rows were read, what was sent, and whether another follows at once.
    fn pass(&self) -> Outcome<(Vec<String>, Vec<Sent>, bool)> {
        let mut config = Config::load(&Build::compiled())?;
        config.routing.asks_word = self.asks_word;
        let mut duty = UnreadRows {
            store: Arc::clone(self.desk.store.reading()),
            staff: Arc::clone(&self.desk.staff),
            settings: configured(config, StaffLimits::default()),
            build: Build::compiled(),
            room: Arc::clone(&self.desk.room),
            reads: Arc::clone(&self.reads) as Arc<_>,
            due: None,
        };
        self.desk.at(NOW);
        let passed = self.desk.duties.turn(&mut duty);
        let Passed::Told(ids) = passed else {
            return Err(format!("the pass did not run: {passed:?}").into());
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        let asked = self
            .reads
            .asked
            .lock()
            .expect("the asks")
            .drain(..)
            .collect();
        let again = duty.next(NOW.parse()?).is_some();
        Ok((asked, sent.collect(), again))
    }
}

const LARGE: &str = "| Bell | free (developer) | Bell | hums | a bell | 8 | open |\n\
                     | Small | free (developer) | Bell | hums | a bell | 1 | open |\n\
                     | Tower | free (developer) | Bell | hums | a bell | 13 | open |\n";

/// Breaks: read a small row, or several in one pass; read one twice; or tell the writer of a finding twice, or not at all.
#[test]
fn each_large_row_is_read_once_and_its_writer_hears_what_was_found() -> Outcome {
    let case = Case::open(LARGE, Ok("it hums"))?;
    for (row, finding, again) in [
        ("T-0001/Bell", "P-0001/f1", true),
        ("T-0001/Tower", "P-0001/f2", false),
    ] {
        let (asked, sent, more) = case.pass()?;
        assert_eq!((asked, more), (vec![row.to_owned()], again));
        let [sent] = sent.as_slice() else {
            return Err(format!("one message: {sent:?}").into());
        };
        assert_eq!(sent.to, [WRITER]);
        assert!(!sent.notice, "the row rests for its answer");
        assert!(
            sent.text.contains(row) && sent.text.contains(finding),
            "{}",
            sent.text
        );
        assert!(!sent.text.contains("Ring it."), "{}", sent.text);
    }
    let (asked, sent, more) = case.pass()?;
    assert_eq!((asked.len(), sent.len(), more), (0, 0, false));
    Ok(())
}

/// Breaks: keep to itself that nobody held a row against the words; or try it again at each pass.
#[test]
fn the_lead_hears_of_a_row_that_nobody_read() -> Outcome {
    let bell = LARGE.lines().next().ok_or("a row")?;
    let case = Case::open(&format!("{bell}\n"), Err("no answer in 60 s"))?;
    let (_, sent, _) = case.pass()?;
    let [sent] = sent.as_slice() else {
        return Err(format!("one message: {sent:?}").into());
    };
    assert_eq!(sent.to, [LEAD]);
    assert!(sent.notice && sent.text.contains("no answer in 60 s"));
    let (asked, sent, _) = case.pass()?;
    assert_eq!((asked.len(), sent.len()), (0, 0));
    Ok(())
}

/// Breaks: pay for a reading where the settings rest no row for the word on an order.
#[test]
fn nothing_is_read_where_no_word_is_asked_for() -> Outcome {
    let case = Case {
        asks_word: false,
        ..Case::open(LARGE, Ok("it hums"))?
    };
    assert_eq!(case.pass()?.0, [""; 0]);
    Ok(())
}

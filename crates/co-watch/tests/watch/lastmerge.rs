//! The last merges: which rows they end and when, and what the builder and the lead hear of them.

use std::{
    collections::BTreeSet,
    fs,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Body,
    ChangeName,
    Finished,
    LookGiven,
    LookLater,
    LookOpened,
    PrOutside,
    PrRow,
    PrSettled,
    PrState,
    PrTagged,
    Refusal,
    Routing,
    ScopePlaces,
    TakeSaid,
    Taken,
    TaskId,
};
use co_fixtures::{
    cost::Cost,
    github::FakeGitHub,
    pr,
    settings::nobody,
    staff,
    tasks::{
        AT,
        URL,
        linked,
        pull,
        session,
    },
};
use co_ledger::{
    Reminders,
    reminders::Look,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        record::{
            Matter,
            Sent,
            Teller,
            Wake,
        },
    },
};
use co_store::{
    order::Subtask,
    roster::{
        Change,
        Except,
    },
    steps::{
        StepRow,
        StepText,
    },
    store::{
        Store,
        Writer,
    },
    task::{
        LoadError,
        NoCarry,
        Task,
        Tasks as _,
    },
};
use co_watch::{
    duty::{
        Duty as _,
        Passed,
        Tell,
    },
    lastmerge::{
        LastMerge,
        LastMergeTold,
        RowEnds,
    },
};

use crate::duties::Desk;

/// The staffed task (co-fixtures' `TaskFolder::staffed`).
const TASK: &str = "T-0001";
const PEER: &str = "local_peer";
const NOW: &str = "2026-12-17T10:05:00Z";
/// Another request of the task.
const OTHER: &str = pr!(10);
const TAKEN: &str = "| Menu: the page | dry-peer (took; was free (developer)) | | open |";

/// Writes the ends into the desk's task.
#[derive(Clone)]
struct Kept {
    store: Arc<Store>,
    routing: Routing,
    /// Whether the store takes no end now.
    full: Arc<Mutex<bool>>,
    /// What the end of a row tells its builder; empty where a test leaves that out.
    word: Arc<Mutex<String>>,
    /// Whether a merged design leaves its row one piece; none while GitHub does not answer.
    whole: Arc<Mutex<Option<bool>>>,
}

impl RowEnds for Kept {
    fn frees(&self, _: &Subtask) -> Result<bool, Refusal> {
        let whole = *self.whole.lock().unwrap();
        whole.ok_or_else(|| Refusal::new("GitHub is silent"))
    }

    fn end(
        &self,
        _: &TaskId,
        row: &str,
        requests: &BTreeSet<ChangeName>,
    ) -> Result<Vec<Tell>, Refusal> {
        if *self.full.lock().unwrap() {
            return Err(Refusal::new("the disk is full"));
        }
        let writer = Writer {
            session: &session(PEER),
            routing: &self.routing,
            carry: &mut NoCarry,
        };
        let end = Finished {
            row: row.to_owned(),
            results: requests.iter().map(ToString::to_string).collect(),
            dropped: None,
            seen: None,
            parts: Vec::new(),
            met: Vec::new(),
            beside: None,
            asked: Vec::new(),
        };
        let written = self.store.append(
            TASK,
            |_| Ok::<_, LoadError>(end.clone().into()),
            writer,
            None,
        );
        written.unwrap();
        let file = self.store.root().join(TASK).join("plan.md");
        let plan = fs::read_to_string(&file).unwrap();
        let row = format!("| {row}:");
        let lines = plan.lines().map(|line| match line.starts_with(&row) {
            true => line.replace("| open |", "| done |") + "\n",
            false => format!("{line}\n"),
        });
        fs::write(&file, lines.collect::<String>()).unwrap();
        let word = self.word.lock().unwrap().clone();
        let tells = (!word.is_empty()).then(|| Tell::notice(PEER, word, Wake::Ride));
        Ok(tells.into_iter().collect())
    }
}

/// A desk whose peer took the row `Menu`, and the duty over it.
struct Case {
    desk: Desk,
    kept: Kept,
    duty: LastMerge<Kept>,
}

impl Case {
    fn new() -> Case {
        let desk = Desk::planned(&[]);
        desk.at(NOW);
        desk.tasks.clock().set(NOW.parse().unwrap());
        desk.hire(PEER, "dry-peer", "developer");
        let kept = Kept {
            store: Arc::new(
                Store::folder(desk.store.root()).with_clock(desk.tasks.clock().clone()),
            ),
            routing: desk.tasks.routing().clone(),
            full: Arc::default(),
            word: Arc::default(),
            whole: Arc::new(Mutex::new(Some(false))),
        };
        let duty = Case::duty(&desk, &kept);
        let case = Case { desk, kept, duty };
        case.plan(TAKEN);
        case.takes();
        case
    }

    /// The row with its one request merged.
    fn merged() -> Case {
        let case = Case::new();
        case.links(URL);
        case.settles(URL, PrState::Merged);
        case
    }

    fn duty(desk: &Desk, kept: &Kept) -> LastMerge<Kept> {
        let store = desk.store.reading();
        let staff = Arc::new(KeptStaff::of(Arc::clone(store)));
        LastMerge::new(staff, desk.duties.sends.clone(), kept.clone())
    }

    fn plan(&self, row: &str) {
        let text =
            format!("| task | owner | after | state |\n|---|---|---|---|\n{row}\n");
        fs::write(self.desk.store.root().join(TASK).join("plan.md"), text).unwrap();
    }

    fn takes(&self) {
        self.takes_row("Menu", PEER, "dry-peer");
    }

    /// The peer has `Menu`, the review of [`URL`], which someone outside opened; the owner's stop excepts another row.
    fn reviews_outside() -> Case {
        let case = Case::new();
        let row = format!(
            "| Menu. {URL} | dry-peer (took; was free (developer)) | review {URL} | open |"
        );
        let plan =
            format!("| task | owner | files | state |\n|---|---|---|---|\n{row}\n");
        fs::write(case.desk.store.root().join(TASK).join("plan.md"), plan).unwrap();
        case.log(PrOutside {
            url: pull(URL),
            author: "grace".to_owned(),
        });
        case.takes();
        case.links(OTHER);
        case.stops();
        case
    }

    /// The owner's stop of all work but that of the row `Door`.
    fn stops(&self) {
        let held = Change::Held {
            at: AT.parse().unwrap(),
            entry: "stop".to_owned(),
            words: "stop".to_owned(),
            except: Except::from([format!("{TASK}/Door")]),
        };
        self.desk.roster(held, "held");
    }

    /// `name`, whose session is `member`, takes `row`.
    fn takes_row(&self, row: &str, member: &str, name: &str) {
        self.log(Taken {
            role: "developer".to_owned(),
            member: member.to_owned(),
            name: name.to_owned(),
            row: row.to_owned(),
            repos: vec!["acme/company".to_owned()],
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        });
    }

    /// The peer links `url` for its row.
    fn links(&self, url: &str) {
        self.links_row(url, "Menu");
    }

    fn links_row(&self, url: &str, row: &str) {
        self.log(linked(url));
        self.log(PrRow {
            url: pull(url).into(),
            row: row.to_owned(),
            beside: Vec::new(),
        });
    }

    fn settles(&self, url: &str, state: PrState) {
        self.log(PrSettled {
            url: pull(url).into(),
            state,
        });
    }

    fn log(&self, body: impl Into<Body>) {
        self.desk
            .tasks
            .append(TASK, &session(PEER), body.into(), None)
            .unwrap();
    }

    /// One turn: what it sent.
    fn sends(&mut self) -> Vec<Sent> {
        let Passed::Told(ids) = self.desk.duties.turn(&mut self.duty) else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        sent.collect()
    }

    /// One turn: whom it asked, and what.
    fn told(&mut self) -> Vec<(String, String)> {
        let sent = self.sends().into_iter();
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }

    /// What it keeps reads as the version before wrote it, which read no design.
    fn forgets_looks(&self) {
        let name = LastMerge::<Kept>::NAME;
        let kept = self
            .desk
            .state
            .path()
            .join(format!("watch-told/{name}.json"));
        let text = fs::read_to_string(kept).unwrap();
        let before = text.replace(",\"rows_read\":true", "");
        assert_ne!(before, text, "what was said is kept");
        self.desk.saved(name, &before);
    }

    /// The peer's open asks.
    fn open(&self) -> usize {
        self.desk
            .room
            .read(|mailroom| mailroom.inbox(PEER).queue().count())
    }

    fn task(&self) -> Task {
        self.desk.store.load(TASK).unwrap()
    }

    /// How often `row` was ended.
    fn ends(&self, row: &str) -> usize {
        let task = self.task();
        let ends = task
            .events
            .iter()
            .filter(|event| matches!(&event.body, Body::Finished(end) if end.row == row));
        ends.count()
    }

    /// Whether `Menu` was ended.
    fn ended(&self) -> bool {
        self.ends("Menu") > 0
    }
}

/// Three rows, each with its request.
const ROWS: [(&str, &str); 3] = [("Menu", URL), ("Fee", pr!(10)), ("Till", pr!(11))];

impl Case {
    /// The rows `ROWS` of the peer, each with its one request merged.
    fn three() -> Case {
        let case = Case::new();
        let rows = ROWS.map(|(row, _)| {
            format!(
                "| {row}: the page | dry-peer (took; was free (developer)) | | open |"
            )
        });
        case.plan(&rows.join("\n"));
        for (row, url) in ROWS {
            case.takes_row(row, PEER, "dry-peer");
            case.links_row(url, row);
            case.settles(url, PrState::Merged);
        }
        case
    }

    /// `by` sets a later look at `row`, for 19 December.
    fn looks_later(&self, by: &str, row: &str) {
        let look = Look {
            row: format!("{TASK}/{row}").parse().unwrap(),
            by: by.to_owned(),
            role: "developer".to_owned(),
        };
        let day = "2026-12-19".parse().unwrap();
        let at = AT.parse().unwrap();
        let store = &self.desk.store;
        let written = store.write(|write| {
            let (_, line) = Reminders::of(write)
                .unwrap()
                .add_look(day, "a guest reads it", look.clone(), at)
                .unwrap();
            write.add_rows(&[line], "reminder")
        });
        written.unwrap();
    }

    /// The row's steps are `list`, the first `done` of them marked.
    fn steps(&self, list: &[&str], done: usize) {
        self.steps_of(&["Menu"], list, done);
    }

    /// The steps of each of `rows` are `list`, the first `done` of them marked.
    fn steps_of(&self, rows: &[&str], list: &[&str], done: usize) {
        let lines: String = rows
            .iter()
            .flat_map(|row| Case::step_lines(row, list, done))
            .map(|line| serde_json::to_string(&line).unwrap() + "\n")
            .collect();
        fs::write(self.desk.store.root().join(TASK).join("steps.jsonl"), lines).unwrap();
    }

    fn step_lines(row: &str, list: &[&str], done: usize) -> Vec<StepRow> {
        let at = AT.parse().unwrap();
        let steps: Vec<StepText> =
            list.iter().map(|step| step.parse().unwrap()).collect();
        let marks = steps
            .iter()
            .take(done)
            .map(|step| StepRow::done(at, PEER, row, step));
        let marks: Vec<StepRow> = marks.collect();
        let written = StepRow::written(at, PEER, row, steps.try_into().unwrap());
        [written].into_iter().chain(marks).collect()
    }
}

/// Breaks: end a row while another request of it is open; end it at each pass; or leave out what merged.
#[test]
fn a_row_ends_once_its_last_request_is_merged() {
    let mut case = Case::new();
    case.links(URL);
    case.links(OTHER);
    case.settles(URL, PrState::Merged);
    assert_eq!((case.told(), case.ended()), (vec![], false));
    case.settles(OTHER, PrState::Merged);
    assert_eq!((case.told(), case.ended()), (vec![], true));
    assert_eq!(
        case.task().ended_with("Menu"),
        BTreeSet::from([pull(URL).into(), pull(OTHER).into()])
    );
    case.told();
    assert_eq!(case.ends("Menu"), 1);
}

/// A row stands open beside the merges that it ended with. Breaks: end it with those again; or leave it open for good.
#[test]
fn a_row_that_is_open_again_waits_for_a_new_merge() {
    let mut case = Case::merged();
    case.told();
    case.plan(TAKEN);
    case.told();
    assert_eq!(case.ends("Menu"), 1);
    case.links(OTHER);
    case.settles(OTHER, PrState::Merged);
    case.told();
    assert_eq!(case.ends("Menu"), 2);
}

/// Break: end at each pass a row whose table has no column that says it is over.
#[test]
fn a_row_of_a_table_without_a_state_is_left_alone() {
    let mut case = Case::merged();
    let plan = "| task | owner | after |\n|---|---|---|\n\
                | Menu: the page | dry-peer (took; was free (developer)) | |\n";
    fs::write(case.desk.store.root().join(TASK).join("plan.md"), plan).unwrap();
    assert_eq!((case.told(), case.ended()), (vec![], false));
}

/// A store and a record of a version that had a member look at each merged row. Breaks: give a look to somebody, remind who
/// has it, or keep the ask of it open; or leave a row open that stood merged beside its look.
#[test]
fn the_looks_of_an_earlier_version_are_told_of_to_nobody() {
    for done in [false, true] {
        let mut case = Case::merged();
        case.desk.hire("local_dev-2", "dev-2", "developer");
        case.log(LookOpened {
            row: "Menu".to_owned(),
            requests: BTreeSet::from([pull(URL).into()]).into(),
        });
        case.log(LookGiven {
            row: "Menu".to_owned(),
            member: "local_dev-2".to_owned(),
            name: "dev-2".to_owned(),
        });
        if done {
            case.plan(&TAKEN.replace("| open |", "| done |"));
        }
        let ask = "Look whether it works.";
        let sends = &case.desk.duties.sends;
        sends.ask("local_dev-2", ask, &[], Wake::Now).unwrap();
        let record = format!(
            r#"{{"offered":{{"looks":["{TASK}/Menu"],"heard":{{"local_dev-2":"{AT}"}}}},
                "{TASK}":{{"Menu":{{"merged":["{URL}"],"text":"{ask}","told":"{AT}","reminded":"{AT}"}}}}}}"#
        );
        let mut told: LastMergeTold = serde_json::from_str(&record).unwrap();
        for at in [NOW, "2026-12-17T12:05:00Z", "2026-12-19T12:05:00Z"] {
            let tells = case.duty.pass(&mut told, at.parse().unwrap()).unwrap();
            assert!(tells.is_empty(), "{done}, {at}: {tells:?}");
        }
        let asks = |mailroom: &Mailroom| mailroom.inbox("local_dev-2").queue().count();
        assert_eq!(
            case.desk.room.read(asks),
            0,
            "{done}: its ask is taken back"
        );
        assert_eq!(case.ended(), !done);
    }
}

/// Makes the request at `url` a design of its row.
pub(crate) fn designs(url: &str) -> PrTagged {
    PrTagged {
        url: pull(url).into(),
        importance: "design:architect".to_owned(),
        groups: vec![vec!["architect".to_owned()]],
        holds: ScopePlaces::default(),
        without: Vec::new(),
    }
}

/// Breaks: tell of a design that is not merged; tell again at each pass; keep the ask once the row is over; or end a row
/// with the merge of its design.
#[test]
fn a_merged_design_is_told_to_the_team_lead_once_until_its_row_ends() {
    let row = |state: &str| format!("| Menu: the page | free (developer) | | {state} |");
    let mut case = Case::new();
    case.plan(&row("open"));
    case.links(URL);
    case.log(designs(URL));
    assert_eq!(case.told(), []);
    case.settles(URL, PrState::Merged);
    let told = case.told();
    let [(to, text)] = told.as_slice() else {
        panic!("one ask: {told:?}")
    };
    assert_eq!(Some(to.as_str()), case.task().lead(&nobody()));
    let command = format!("bin/co plan split {TASK}/Menu");
    assert!(text.contains(&command) && text.contains(URL), "{text}");
    assert_eq!(case.told(), []);
    assert!(!case.ended());
    let open = |case: &Case| {
        let reads = |mailroom: &Mailroom| mailroom.inbox(to).queue().count();
        case.desk.room.read(reads)
    };
    assert_eq!(open(&case), 1);
    case.plan(&row("dropped"));
    assert_eq!(case.told(), []);
    assert_eq!(open(&case), 0);
}

/// Breaks: ask the lead to split a row whose design lists no rows; tell of it at each pass; or give up where GitHub is silent.
#[test]
fn a_row_whose_design_lists_none_is_free_and_its_lead_has_nothing_to_do() {
    let mut case = Case::new();
    case.plan("| Menu: the page | free (developer) | | open |");
    case.links(URL);
    case.log(designs(URL));
    *case.kept.whole.lock().unwrap() = None;
    case.settles(URL, PrState::Merged);
    assert_eq!(case.told(), [], "nobody knows yet");
    *case.kept.whole.lock().unwrap() = Some(true);
    let told = case.told();
    let [(to, text)] = told.as_slice() else {
        panic!("one notice: {told:?}")
    };
    assert!(text.contains("free as one piece"), "{text}");
    assert!(!text.contains("co plan split"), "{text}");
    let asks = |mailroom: &Mailroom| mailroom.inbox(to).queue().count();
    assert_eq!(case.desk.room.read(asks), 0);
    assert_eq!(case.told(), []);
}

/// Breaks: take what the version before said of a merged design, which looked for no rows, for an answer on them; or forget it
/// where GitHub is silent, and the lead reads the same ask twice.
#[test]
fn a_row_whose_design_merged_before_this_version_is_free_too() {
    let mut case = Case::new();
    case.plan("| Menu: the page | free (developer) | | open |");
    case.links(URL);
    case.log(designs(URL));
    case.settles(URL, PrState::Merged);
    assert_eq!(case.told().len(), 1);
    case.forgets_looks();
    *case.kept.whole.lock().unwrap() = None;
    assert_eq!(case.told(), [], "nobody knows yet");
    *case.kept.whole.lock().unwrap() = Some(false);
    assert_eq!(case.told(), [], "the same word goes out once");

    *case.kept.whole.lock().unwrap() = Some(true);
    assert_eq!(case.told(), [], "it was looked at");
    case.forgets_looks();
    let told = case.told();
    assert!(
        told.iter()
            .any(|(_, text)| text.contains("free as one piece")),
        "{told:?}"
    );
}

/// Breaks: tell of a design whose row the owner's stop holds while others go on; or never, once he lifts it.
#[test]
fn a_design_of_a_held_row_is_told_once_the_stop_ends() {
    let mut case = Case::new();
    case.plan("| Menu: the page | free (developer) | | open |");
    case.links(URL);
    case.log(designs(URL));
    case.stops();
    case.settles(URL, PrState::Merged);
    assert_eq!(case.told(), []);
    let lifted = Change::Lifted {
        at: AT.parse().unwrap(),
        entry: "lift".to_owned(),
        words: "go on".to_owned(),
        stops: None,
    };
    case.desk.roster(lifted, "lifted");
    assert_eq!(case.told().len(), 1);
}

/// Break: hold the review of a request from outside with the rest, though it goes on under a stop that excepts a row.
#[test]
fn the_review_of_a_request_from_outside_ends_under_a_stop_that_excepts_a_row() {
    let mut merges = Case::reviews_outside();
    merges.settles(OTHER, PrState::Merged);
    merges.told();
    assert!(merges.ended(), "its last merge ends it");

    let mut designed = Case::reviews_outside();
    designed.log(designs(OTHER));
    designed.settles(OTHER, PrState::Merged);
    let told = designed.told();
    assert!(
        told.iter()
            .any(|(_, text)| text.contains("bin/co plan split")),
        "{told:?}"
    );
}

/// Break: name the design whose link is the last one.
#[test]
fn of_two_merged_designs_the_lead_hears_the_later_one() {
    let earlier_link = pr!(3);
    let mut case = Case::new();
    case.plan("| Menu: the page | free (developer) | | open |");
    for url in [URL, earlier_link] {
        case.links(url);
        case.log(designs(url));
        case.settles(url, PrState::Merged);
    }
    let told = case.told();
    let [(_, text)] = told.as_slice() else {
        panic!("one ask: {told:?}")
    };
    assert!(text.contains(earlier_link), "{text}");
}

/// Break: name the design that ended last, merged or not.
#[test]
fn a_closed_design_is_not_told_for_the_merged_one() {
    let mut case = Case::new();
    case.plan("| Menu: the page | free (developer) | | open |");
    for (url, state) in [(URL, PrState::Merged), (OTHER, PrState::Closed)] {
        case.links(url);
        case.log(designs(url));
        case.settles(url, state);
    }
    let told = case.told();
    let [(_, text)] = told.as_slice() else {
        panic!("one ask: {told:?}")
    };
    assert!(text.contains(URL) && !text.contains(OTHER), "{text}");
}

/// The daemon was down at the merge. Break: end rows only by merges that the duty saw come.
#[test]
fn a_merge_that_the_daemon_did_not_see_ends_its_row_after_the_next_start() {
    let mut case = Case::new();
    case.links(URL);
    assert_eq!(case.told(), []);
    case.settles(URL, PrState::Merged);
    case.duty = Case::duty(&case.desk, &case.kept);
    case.told();
    assert!(case.ended());
}

/// Breaks: end a row whose work is not in, or merged before the take; that a person holds, that nobody took or that is over.
#[test]
fn only_a_merge_since_the_take_ends_an_open_row() {
    let mut case = Case::new();
    case.links(URL);
    case.settles(URL, PrState::Closed);
    case.told();
    assert!(!case.ended(), "it closed unmerged");
    for row in [
        "| Menu: the page | dry-peer (took; was free (developer)) | | held (the printer) |",
        "| Menu: the page | free (developer) | | open |",
        "| Menu: the page | dry-peer (took; was free (developer)) | | done |",
    ] {
        let mut case = Case::merged();
        case.plan(row);
        case.told();
        assert!(!case.ended(), "{row}");
    }
    let mut case = Case::merged();
    let clock = case.desk.tasks.clock();
    clock.set("2026-12-17T11:00:00Z".parse().unwrap());
    case.takes();
    case.told();
    assert!(!case.ended(), "whoever took it again goes on from there");
}

/// Breaks: ask a builder who has nothing left to build; ask twice; let the row wait for an answer for ever; or hold the
/// builder's turn until it answers.
#[test]
fn a_builder_with_an_open_step_is_asked_once_and_ten_minutes_are_a_no() {
    let mut case = Case::merged();
    case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
    let text = format!(
        "Each request linked for your row `Menu` of T-0001 is merged:\n- {URL}\nIs more to come there? This step is open: \
         Print it\nYes: `bin/co look later T-0001 Menu \"<what comes>\"`, and the row stays yours.\nNo answer in \
         ten minutes is a no: the row is done then."
    );
    assert_eq!(case.told(), [(PEER.to_owned(), text)]);
    case.desk.at("2026-12-17T10:14:00Z");
    assert_eq!(
        (case.told(), case.open(), case.ended()),
        (vec![], 0, false),
        "it holds up no turn of its builder"
    );
    case.desk.at("2026-12-17T10:15:00Z");
    assert_eq!((case.told(), case.open(), case.ended()), (vec![], 0, true));
}

/// Breaks: end the row at once, and what waits for it is offered though it is built; ask about a row that somebody took, that
/// is over or that waits for another; ask again; wait for an answer for ever; or leave it out where a later look is set.
#[test]
fn a_builder_is_asked_which_waiting_rows_it_built() {
    for set in [false, true] {
        let mut case = Case::merged();
        case.plan(&format!(
            "{TAKEN}\n| Door: the door | free (developer) | Menu | open |\n\
             | Bell: the bell | only dry-peer | Core, Menu | open |\n\
             | Lamp: the lamp | dev-2 (took; was free (developer)) | Menu | open |\n\
             | Roof: the roof | free (developer) | Menu | dropped |\n\
             | Core: the core | free (developer) | | open |"
        ));
        if set {
            case.looks_later("dry-peer", "Menu");
        }
        let text = format!(
            "Each request linked for your row `Menu` of T-0001 is merged:\n- {URL}\nHave they built one of these too, which \
             wait for it? T-0001/Door, T-0001/Bell\nYes: `bin/co look built T-0001 Menu <row>...` with each that is built \
             whole. It ends with your requests, and nobody begins it.\nNo answer in ten minutes is a no: the row is \
             done then."
        );
        assert_eq!(case.told(), [(PEER.to_owned(), text)]);
        case.desk.at("2026-12-17T10:14:00Z");
        assert_eq!((case.told(), case.ended()), (vec![], false), "{set}");
        case.desk.at("2026-12-17T10:15:00Z");
        assert_eq!((case.told(), case.ended()), (vec![], true), "{set}");
    }
}

/// Break: leave the duty or the row out of the question.
#[test]
fn the_question_names_the_duty_and_the_row() {
    let menu = Teller {
        duty: "last-merge".to_owned(),
        of: Some(Matter::Row(format!("{TASK}/Menu").parse().unwrap())),
    };
    let mut case = Case::merged();
    case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
    let sent = case.sends().into_iter();
    let tellers: Vec<_> = sent.map(|sent| sent.teller).collect();
    assert_eq!(tellers, [Some(menu)]);
}

/// Breaks: ask a builder all the same; or heed only a later look that the builder set itself.
#[test]
fn a_builder_is_not_asked_where_anybody_set_a_later_look() {
    for by in ["dry-peer", "dev-2"] {
        let mut case = Case::merged();
        case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
        case.looks_later(by, "Menu");
        assert_eq!((case.told(), case.ended()), (vec![], true), "{by}");
    }
}

/// Break: forget that the builder was asked when the end can't be written, and each such pass asks again.
#[test]
fn an_end_that_was_not_written_comes_with_the_next_pass_and_no_second_question() {
    let mut case = Case::merged();
    case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
    assert_eq!(case.told().len(), 1);
    *case.kept.full.lock().unwrap() = true;
    case.desk.at("2026-12-17T10:15:00Z");
    assert_eq!((case.told(), case.ended()), (vec![], false));
    *case.kept.full.lock().unwrap() = false;
    case.desk.at("2026-12-17T10:16:00Z");
    assert_eq!((case.told(), case.open(), case.ended()), (vec![], 0, true));
}

/// Breaks: end the row all the same; ask at each pass; or never ask again, and a row whose builder forgot it is lost.
#[test]
fn a_row_with_more_to_come_stays_its_builders_for_a_day() {
    let mut case = Case::merged();
    case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
    assert_eq!(case.told().len(), 1);
    let clock = case.desk.tasks.clock();
    clock.set("2026-12-17T10:06:00Z".parse().unwrap());
    case.log(LookLater {
        row: "Menu".to_owned(),
        requests: BTreeSet::from([pull(URL).into()]).into(),
        comes: "the printer".to_owned(),
    });
    for at in ["2026-12-17T10:20:00Z", "2026-12-18T10:05:00Z"] {
        case.desk.at(at);
        assert_eq!((case.told(), case.open(), case.ended()), (vec![], 0, false));
    }
    case.desk.at("2026-12-18T10:06:00Z");
    assert_eq!(case.told().len(), 1, "a day without a further merge");
    case.links(OTHER);
    case.settles(OTHER, PrState::Merged);
    case.steps(&["Write the page", "Print it", "live: the page is seen"], 2);
    case.told();
    assert!(case.ended(), "the next merge ends the word");
}

/// Breaks: ask of several rows in one message, which can lie at one of them alone; or take the question back while another row
/// waits for its answer.
#[test]
fn each_row_of_a_builder_has_its_own_question() {
    let mut case = Case::three();
    let rows = ROWS.map(|(row, _)| row);
    case.steps_of(&rows, &["Write the page", "live: the page is seen"], 0);
    let told = case.told();
    assert_eq!(told.len(), rows.len());
    for row in rows {
        let answer = format!("`bin/co look later T-0001 {row} ");
        let asks = told.iter().filter(|(_, text)| text.contains(&answer));
        assert_eq!(asks.count(), 1, "{told:?}");
    }
    let clock = case.desk.tasks.clock();
    clock.set("2026-12-17T10:06:00Z".parse().unwrap());
    case.log(LookLater {
        row: "Menu".to_owned(),
        requests: BTreeSet::from([pull(URL).into()]).into(),
        comes: "the printer".to_owned(),
    });
    case.desk.at("2026-12-17T10:07:00Z");
    assert_eq!(case.told(), []);
    case.desk.at("2026-12-17T10:15:00Z");
    assert_eq!(case.told(), []);
    assert_eq!(rows.map(|row| case.ends(row)), [0, 1, 1]);
}

/// Break: forget the asks that stand open since an earlier version.
#[test]
fn what_an_earlier_version_said_of_a_row_is_read() {
    let line =
        r#"{"T-0001":{"Menu":{"member":"dry-peer","merged":[],"text":"Is it live?"}}}"#;
    let told: LastMergeTold = serde_json::from_str(line).unwrap();
    let kept = serde_json::to_string(&told).unwrap();
    assert_eq!(serde_json::from_str::<LastMergeTold>(&kept).unwrap(), told);
    assert!(kept.contains("Is it live?"), "{kept}");
}

/// Breaks: drop what the end of a row tells its builder; or tell it at the next pass again.
#[test]
fn the_pass_that_ends_a_row_tells_its_builder_and_the_next_one_does_not() {
    let mut case = Case::merged();
    *case.kept.word.lock().unwrap() = "row Menu done.".to_owned();
    assert_eq!(
        case.told(),
        [(PEER.to_owned(), "row Menu done.".to_owned())]
    );
    assert_eq!(case.told(), []);
}

/// Break: end the row while no word for a worker can go out, and its builder never hears that it ended.
#[test]
fn a_row_ends_once_its_builder_can_hear_so() {
    let mut case = Case::merged();
    *case.kept.word.lock().unwrap() = "row Menu done.".to_owned();
    let duties = case.desk.exchanging(&[PEER]);
    assert_eq!(duties.turn(&mut case.duty), Passed::Unheard);
    assert!(!case.ended());
    case.desk.works(&[], &[]);
    let told = duties.turn(&mut case.duty);
    assert!(
        matches!(&told, Passed::Told(ids) if ids.len() == 1),
        "{told:?}"
    );
    assert!(case.ended());
}

/// Break: read the steps again while there is nothing to say.
#[test]
fn a_pass_with_nothing_to_say_reads_no_steps() {
    let mut case = Case::merged();
    case.steps(&["Write the page", "live: the page is seen"], 1);
    case.told();
    // The end that the first pass wrote is read once.
    case.told();
    let (told, cost) = Cost::of(&FakeGitHub::new(), || case.told());
    assert_eq!((told, cost.used.files), (vec![], 0));
}

/// Breaks: let the time run while the builder is on another row, and it ends unheard as done; ask them by name, and their chat
/// reads it at the other row; end the row as soon as they are back; wait for them for ever; or end it with no word of the open
/// step, which nobody then misses.
#[test]
fn the_question_waits_at_its_row_for_a_builder_that_is_on_another_one() {
    let menu = "developer/work/T-0001/Menu";
    let till = "developer/work/T-0001/Till";
    let runs = |case: &Case, row: &str| {
        case.desk
            .works(&[(menu, PEER), (till, PEER)], &[(row, PEER)]);
    };
    for comes_back in [true, false] {
        let mut case = Case::merged();
        *case.kept.word.lock().unwrap() = "It is done.".to_owned();
        case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
        runs(&case, till);
        let to: Vec<String> = case.told().into_iter().map(|(to, _)| to).collect();
        assert_eq!(to, [menu]);
        let mut at = |clock: &str| {
            case.desk.at(&format!("2026-12-17T{clock}:00Z"));
            assert_eq!(case.told(), []);
            case.ended()
        };
        assert!(!at("10:15") && !at("10:50"));
        if comes_back {
            runs(&case, menu);
            case.desk.at("2026-12-17T10:55:00Z");
            assert_eq!((case.told(), case.ended()), (vec![], false));
            case.desk.at("2026-12-17T11:00:00Z");
        } else {
            case.desk.at("2026-12-17T11:05:00Z");
        }
        let open = match comes_back {
            true => "",
            false => {
                "\nIts builder went on to something else and did not say whether more is to come. This step is open: Print it\n\
                 Is it missing? `bin/co look fails T-0001 Menu \"<what is missing>\"` frees the row again."
            }
        };
        let said: Vec<String> = case.told().into_iter().map(|(_, text)| text).collect();
        assert_eq!(said, [format!("It is done.{open}")]);
        assert!(case.ended(), "{comes_back}");
    }
}

/// Break: tell nobody of a merged design while the task's lead and manager rest.
#[test]
fn a_merged_design_is_told_to_a_manager_while_nobody_of_the_task_is_at_work() {
    let mut case = Case::new();
    case.desk.hire("local_second", "second", "manager");
    for (session, role) in [
        ("local_team-lead", "team-lead"),
        ("local_manager", "manager"),
    ] {
        let name = format!("first-{role}");
        case.desk.hire(session, &name, role);
        let rest = staff::rest(&name, "2026-12-17T10:00:00+00:00");
        case.desk.roster(Change::Rest(rest), "staff rest");
    }
    case.plan("| Menu: the page | free (developer) | | open |");
    case.links(URL);
    case.log(designs(URL));
    case.settles(URL, PrState::Merged);
    let to: Vec<String> = case.told().into_iter().map(|(to, _)| to).collect();
    assert_eq!(to, ["local_manager local_second"]);
}

//! The last looks: which merged rows get one, whom it is offered to and when, and what silences it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Body,
    Found,
    LookEnded,
    LookGiven,
    LookLater,
    LookOpened,
    LookTaken,
    LookWaits,
    PrLook,
    PrOutside,
    PrRow,
    PrSettled,
    PrState,
    PrTagged,
    Refusal,
    Routing,
    ScopePlaces,
    SeenOnce,
    TakeSaid,
    Taken,
    TaskId,
    company::PROGRAM_REPOSITORY,
};
use co_fixtures::{
    cost::Cost,
    github::FakeGitHub,
    pr,
    settings::nobody,
    tasks::{
        AT,
        URL,
        commit_id,
        linked,
        pull,
        session,
    },
};
use co_github::{
    Settlement,
    Title,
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
        Member,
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
        Looker,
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
        Looks,
        RipeLooks,
    },
};

use crate::{
    duties::Desk,
    program::Programs,
};

/// The staffed task (co-fixtures' `TaskFolder::staffed`).
const TASK: &str = "T-0001";
const PEER: &str = "local_peer";
const NOW: &str = "2026-12-17T10:05:00Z";
/// Another request of the task.
const OTHER: &str = pr!(10);
const TAKEN: &str = "| Menu: the page | dry-peer (took; was free (developer)) | | open |";

/// Writes the looks into the desk's task, and tells of the members that a test put at rest.
#[derive(Clone)]
struct Kept {
    store: Arc<Store>,
    routing: Routing,
    at_rest: Arc<Mutex<Vec<Member>>>,
    /// How often it was asked who is at rest.
    asked: Arc<Mutex<usize>>,
    /// Whether the log takes no look now.
    full: Arc<Mutex<bool>>,
    /// The looks that found nobody at rest.
    ripe: Arc<RipeLooks>,
    /// What the end of a row tells its builder; empty where a test leaves that out.
    word: Arc<Mutex<String>>,
}

impl Kept {
    fn append(&self, body: impl Into<Body>) {
        let writer = Writer {
            session: &session(PEER),
            routing: &self.routing,
            carry: &mut NoCarry,
        };
        let body = body.into();
        let written =
            self.store
                .append(TASK, |_| Ok::<_, LoadError>(body.clone()), writer, None);
        written.unwrap();
    }
}

impl Looks for Kept {
    fn open(&self, _: &TaskId, opened: LookOpened) -> Result<Vec<Tell>, Refusal> {
        if *self.full.lock().unwrap() {
            return Err(Refusal::new("the disk is full"));
        }
        let task = self.store.load(TASK).unwrap();
        let requests = opened
            .requests
            .of(&task)
            .map(|request| request.first().into_owned())
            .collect();
        if let Some(opened) = task.opens_look(&opened.row, requests) {
            self.append(opened);
        }
        let file = self.store.root().join(TASK).join("plan.md");
        let plan = fs::read_to_string(&file).unwrap();
        let row = format!("| {}:", opened.row);
        let lines = plan.lines().map(|line| match line.starts_with(&row) {
            true => line.replace("| open |", "| done |") + "\n",
            false => format!("{line}\n"),
        });
        let now = lines.collect::<String>();
        let word = self.word.lock().unwrap().clone();
        let tells = (now != plan && !word.is_empty())
            .then(|| Tell::notice(PEER, word, Wake::Ride));
        fs::write(&file, now).unwrap();
        Ok(tells.into_iter().collect())
    }

    fn close(&self, _: &TaskId, row: &str, seen: String) -> Result<(), Refusal> {
        self.append(LookEnded {
            row: row.to_owned(),
            found: Found::Works(seen),
            shown: Vec::new(),
            unsaid: Vec::new(),
        });
        Ok(())
    }

    fn give(
        &self,
        _: &TaskId,
        row: &str,
        member: &Member,
        _: Option<&Looker>,
    ) -> Result<Looker, Refusal> {
        if *self.full.lock().unwrap() {
            return Err(Refusal::new("the disk is full"));
        }
        self.append(LookGiven {
            row: row.to_owned(),
            member: member.session.clone(),
            name: member.name.clone(),
        });
        let task = self.store.load(TASK).unwrap();
        let look = task.open_look(row).expect("the look");
        Ok(look.holder.clone().expect("who has it"))
    }

    fn at_rest(&self) -> Result<Vec<Member>, Refusal> {
        *self.asked.lock().unwrap() += 1;
        Ok(self.at_rest.lock().unwrap().clone())
    }
}

/// A desk whose peer took the row `Menu`, and the duty over it.
struct Case {
    desk: Desk,
    kept: Kept,
    duty: LastMerge<FakeGitHub, Kept>,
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
            at_rest: Arc::default(),
            asked: Arc::default(),
            full: Arc::default(),
            ripe: Arc::default(),
            word: Arc::default(),
        };
        let duty = Case::duty(&desk, &kept, FakeGitHub::new(), Arc::default());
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

    fn duty(
        desk: &Desk,
        kept: &Kept,
        github: impl Into<Arc<FakeGitHub>>,
        serving: Arc<Programs>,
    ) -> LastMerge<FakeGitHub, Kept> {
        let store = desk.store.reading();
        let staff = Arc::new(KeptStaff::of(Arc::clone(store)));
        let sends = desk.duties.sends.clone();
        LastMerge::new(staff, sends, github.into(), serving, kept.clone())
            .leaving(Arc::clone(&kept.ripe))
    }

    /// A program built at `program` serves, on a GitHub where request `url` merged as `merge`, a commit that the
    /// program's history holds where `holds` says so.
    fn serves(&mut self, program: &str, url: &str, merge: Option<&str>, holds: bool) {
        self.served_by(Case::telling(program, url, merge, holds), url, program);
    }

    /// The program built at `program` of the repository of `url` serves, on `github`.
    fn served_by(&mut self, github: FakeGitHub, url: &str, program: &str) {
        let (github, serving) = (Arc::new(github), Arc::new(Programs::default()));
        serving.puts(&github, &pull(url).repo, program);
        self.duty = Case::duty(&self.desk, &self.kept, github, serving);
    }

    /// The GitHub that [`Case::serves`] asks.
    fn telling(program: &str, url: &str, merge: Option<&str>, holds: bool) -> FakeGitHub {
        let mut github = FakeGitHub::new();
        let settled = Settlement {
            state: PrState::Merged,
            title: Title {
                text: "The page".to_owned(),
                outside: false,
            },
            at: None,
            by: String::new(),
            base: "main".to_owned(),
            branch: "page".to_owned(),
            fork: false,
            head: commit_id("ee"),
            commit: merge.map(commit_id),
        };
        github.settled.insert(url.to_owned(), settled);
        if let Some(merge) = merge {
            let asked = (
                pull(url).repo.to_string(),
                commit_id(merge).to_string(),
                program.to_owned(),
            );
            match holds {
                true => github.holds.insert(asked),
                false => github.lacks.insert(asked),
            };
        }
        github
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
            "| Menu. {URL} | dry-peer (took; was free (developer)) | none, a review | open |"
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

    /// The peer's open asks.
    fn open(&self) -> usize {
        self.desk
            .room
            .read(|mailroom| mailroom.inbox(PEER).queue().count())
    }

    /// The members `at_rest`, each by its name and role, on the staff and at rest.
    fn rest(&self, at_rest: &[(&str, &str)]) {
        let staff = self.desk.store.reading().roster().unwrap();
        for (name, role) in at_rest
            .iter()
            .filter(|(name, _)| staff.member(name).is_none())
        {
            self.desk.hire(&format!("local_{name}"), name, role);
        }
        let roster = self.desk.store.reading().roster().unwrap();
        let rests = |one: &&Member| at_rest.iter().any(|(name, _)| one.name == *name);
        *self.kept.at_rest.lock().unwrap() =
            roster.members().iter().filter(rests).cloned().collect();
    }

    fn task(&self) -> Task {
        self.desk.store.load(TASK).unwrap()
    }

    /// Whether the look at `Menu` is open.
    fn looked(&self) -> bool {
        self.task().open_look("Menu").is_some()
    }

    /// Whom one turn told, in order.
    fn hearers(&mut self) -> Vec<String> {
        self.told().into_iter().map(|(to, _)| to).collect()
    }

    /// Who has the look at `row`.
    fn looker(&self, row: &str) -> Option<String> {
        let task = self.task();
        Some(task.open_look(row)?.holder.as_ref()?.name.clone())
    }

    /// `name` of the staff takes the look now.
    fn taken(&self, name: &str) {
        self.desk.hire(&format!("local_{name}"), name, "developer");
        let taken = LookTaken {
            row: "Menu".to_owned(),
            name: name.to_owned(),
        };
        let by = session(&format!("local_{name}"));
        self.desk
            .tasks
            .append(TASK, &by, taken.into(), None)
            .unwrap();
    }
}

/// Three rows, each with its request.
const ROWS: [(&str, &str); 3] = [("Menu", URL), ("Fee", pr!(10)), ("Till", pr!(11))];

/// A request of co's own code.
fn program() -> String {
    format!("https://github.com/{PROGRAM_REPOSITORY}/pull/7")
}

impl Case {
    /// The row with a request of co's own code, merged and held by the program that serves.
    fn live(row: &str) -> Case {
        let url = &program();
        let mut case = Case::new();
        case.plan(row);
        case.links(url);
        case.settles(url, PrState::Merged);
        case.serves("bb", url, Some("cc"), true);
        case
    }

    /// The rows `ROWS`, each with its one request merged, the last one built by `last`.
    fn three(last: (&str, &str)) -> Case {
        let case = Case::new();
        let peer = (PEER, "dry-peer");
        let built: Vec<_> = ROWS.into_iter().zip([peer, peer, last]).collect();
        let rows = built.iter().map(|((row, _), (_, name))| {
            format!("| {row}: the page | {name} (took; was free (developer)) | | open |")
        });
        case.plan(&rows.collect::<Vec<_>>().join("\n"));
        for ((row, url), (member, name)) in built {
            case.takes_row(row, member, name);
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

/// Breaks: open a look while another request of the row is open; open one at each pass; or leave out what merged.
#[test]
fn the_last_merge_of_a_row_opens_its_look_once() {
    let mut case = Case::new();
    case.links(URL);
    case.links(OTHER);
    case.settles(URL, PrState::Merged);
    assert_eq!(case.told(), []);
    assert!(!case.looked(), "one request is open");
    case.settles(OTHER, PrState::Merged);
    assert_eq!(
        case.told(),
        [],
        "nobody is at rest, and its builder hears nothing"
    );
    let look = case.task().open_look("Menu").cloned().expect("a look");
    assert_eq!(
        look.requests,
        BTreeSet::from([pull(URL).into(), pull(OTHER).into()])
    );
    let events = case.task().events.len();
    case.told();
    assert_eq!(case.task().events.len(), events);
}

/// Makes the request at `url` a design of its row.
fn designs(url: &str) -> PrTagged {
    PrTagged {
        url: pull(url).into(),
        importance: "design:architect".to_owned(),
        groups: vec![vec!["architect".to_owned()]],
        holds: ScopePlaces::default(),
    }
}

/// Breaks: tell of a design that is not merged; tell again at each pass; keep the ask once the row is over; or open a look
/// at a row for the merge of its design.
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
    assert!(!case.looked());
    let open = |case: &Case| {
        let reads = |mailroom: &Mailroom| mailroom.inbox(to).queue().count();
        case.desk.room.read(reads)
    };
    assert_eq!(open(&case), 1);
    case.plan(&row("dropped"));
    assert_eq!(case.told(), []);
    assert_eq!(open(&case), 0);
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
    assert!(merges.looked(), "its last merge opens the look");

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

/// The daemon was down at the merge. Break: open looks only for merges that the duty saw come.
#[test]
fn a_merge_that_the_daemon_did_not_see_has_its_look_after_the_next_start() {
    let mut case = Case::new();
    case.links(URL);
    assert_eq!(case.told(), []);
    case.settles(URL, PrState::Merged);
    case.duty = Case::duty(&case.desk, &case.kept, FakeGitHub::new(), Arc::default());
    case.told();
    assert!(case.looked());
}

/// Breaks: look at work that is not in, that merged before the take, that a person holds or that nobody took.
#[test]
fn only_a_merge_since_the_take_of_an_open_row_has_a_look() {
    let mut case = Case::new();
    case.links(URL);
    case.settles(URL, PrState::Closed);
    case.told();
    assert!(!case.looked(), "it closed unmerged");
    for row in [
        "| Menu: the page | dry-peer (took; was free (developer)) | | held (the printer) |",
        "| Menu: the page | free (developer) | | open |",
        "| Menu: the page | dry-peer (took; was free (developer)) | | done |",
    ] {
        let mut case = Case::merged();
        case.plan(row);
        case.told();
        assert!(!case.looked(), "{row}");
    }
    let mut case = Case::merged();
    let clock = case.desk.tasks.clock();
    clock.set("2026-12-17T11:00:00Z".parse().unwrap());
    case.takes();
    case.told();
    assert!(!case.looked(), "whoever took it again goes on from there");
}

/// Breaks: ask a builder who has nothing left to build; ask twice; let the row wait for an answer for ever; or hold the
/// builder's turn until it answers.
#[test]
fn a_builder_with_an_open_step_is_asked_once_and_ten_minutes_are_a_no() {
    let mut case = Case::merged();
    case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
    let text = format!(
        "Each request linked for your row `Menu` of T-0001 is merged:\n- {URL}\nIs more to come there? This step is open: \
         Print it\nYes: `bin/co look later T-0001 Menu \"<what comes>\"`, and the row stays yours.\nNo answer for a \
         row in ten minutes is a no: you are done with it, and somebody else looks whether it works."
    );
    assert_eq!(case.told(), [(PEER.to_owned(), text)]);
    case.desk.at("2026-12-17T10:14:00Z");
    assert_eq!(
        (case.told(), case.open(), case.looked()),
        (vec![], 0, false),
        "it holds up no turn of its builder"
    );
    case.desk.at("2026-12-17T10:15:00Z");
    assert_eq!((case.told(), case.open(), case.looked()), (vec![], 0, true));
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
             whole. It ends with your requests, and nobody begins it.\nNo answer for a row in ten minutes is a no: you are \
             done with it, and somebody else looks whether it works."
        );
        assert_eq!(case.told(), [(PEER.to_owned(), text)]);
        case.desk.at("2026-12-17T10:14:00Z");
        assert_eq!((case.told(), case.looked()), (vec![], false), "{set}");
        case.desk.at("2026-12-17T10:15:00Z");
        assert_eq!((case.told(), case.looked()), (vec![], true), "{set}");
    }
}

/// Break: leave the row out of the question, of the word that a look is given, or of its reminder.
#[test]
fn what_is_told_of_a_row_names_the_duty_and_the_row() {
    let menu = Teller {
        duty: "last-merge".to_owned(),
        of: Some(Matter::Row(format!("{TASK}/Menu").parse().unwrap())),
    };
    let tellers = |case: &mut Case| {
        let sent = case.sends().into_iter();
        sent.map(|sent| sent.teller).collect::<Vec<_>>()
    };
    let mut asked = Case::merged();
    asked.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
    assert_eq!(tellers(&mut asked), [Some(menu.clone())], "the question");

    let mut looks = Case::merged();
    looks.desk.tasks.clock().set(NOW.parse().unwrap());
    looks.rest(&[("dev-2", "developer")]);
    looks.told();
    assert_eq!(tellers(&mut looks), [Some(menu.clone())], "the look");
    looks.desk.at("2026-12-17T11:05:00Z");
    assert_eq!(tellers(&mut looks), [Some(menu)], "its reminder");
}

/// Breaks: ask a builder all the same; or heed only a later look that the builder set itself.
#[test]
fn a_builder_is_not_asked_where_anybody_set_a_later_look() {
    for by in ["dry-peer", "dev-2"] {
        let mut case = Case::merged();
        case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
        case.looks_later(by, "Menu");
        assert_eq!((case.told(), case.looked()), (vec![], true), "{by}");
    }
}

/// Break: forget that the builder was asked when the look can't be written, and each such pass asks again.
#[test]
fn a_look_that_was_not_written_opens_at_the_next_pass_without_a_second_question() {
    let mut case = Case::merged();
    case.steps(&["Write the page", "Print it", "live: the page is seen"], 1);
    assert_eq!(case.told().len(), 1);
    *case.kept.full.lock().unwrap() = true;
    case.desk.at("2026-12-17T10:15:00Z");
    assert_eq!((case.told(), case.looked()), (vec![], false));
    *case.kept.full.lock().unwrap() = false;
    case.desk.at("2026-12-17T10:16:00Z");
    assert_eq!((case.told(), case.open(), case.looked()), (vec![], 0, true));
}

/// Break: go by the row's last take alone, and who began the row gets its look.
#[test]
fn a_look_is_given_to_nobody_that_ever_took_the_row() {
    let mut case = Case::new();
    case.takes_row("Menu", "local_dev-3", "dev-3");
    case.takes();
    case.links(URL);
    case.settles(URL, PrState::Merged);
    case.rest(&[("dev-3", "developer")]);
    case.told();
    case.told();
    assert_eq!(case.looker("Menu"), None);
    let left = case.kept.ripe.free();
    let left: Vec<&str> = left.iter().map(|one| one.row.as_str()).collect();
    assert_eq!(left, ["Menu"], "it waits for who comes to rest");
    case.rest(&[("dev-2", "developer"), ("dev-3", "developer")]);
    case.told();
    assert_eq!(case.looker("Menu").as_deref(), Some("dev-2"));
    assert_eq!(case.kept.ripe.free(), []);
}

/// Breaks: open the look all the same; ask at each pass; or never ask again, and a row whose builder forgot it is lost.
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
        assert_eq!(
            (case.told(), case.open(), case.looked()),
            (vec![], 0, false)
        );
    }
    case.desk.at("2026-12-18T10:06:00Z");
    assert_eq!(case.told().len(), 1, "a day without a further merge");
    case.links(OTHER);
    case.settles(OTHER, PrState::Merged);
    case.steps(&["Write the page", "Print it", "live: the page is seen"], 2);
    case.told();
    assert!(case.looked(), "the next merge ends the word");
}

/// Breaks: give a look before the program holds the merge; give it to the builder, to a role that takes none, or to a
/// developer while a helper is at rest; leave a part out of the command that ends it; tell more than the one who has it, or tell them at each pass.
#[test]
fn a_ripe_look_is_given_to_one_who_helps_and_never_to_its_builder() {
    let url = &program();
    let mut case = Case::new();
    case.plan(&TAKEN.replace("the page", "the page opens. It prints."));
    case.links(url);
    case.settles(url, PrState::Merged);
    case.steps(&["Write the page", "live: the page is seen"], 1);
    case.rest(&[
        ("dry-peer", "developer"),
        ("rev-1", "reviewer"),
        ("dev-2", "developer"),
        ("rel-1", "release-operator"),
    ]);
    case.serves("aa", url, Some("cc"), false);
    case.told();
    assert_eq!((case.told(), case.looker("Menu")), (vec![], None));
    let asked = *case.kept.asked.lock().unwrap();
    assert_eq!(asked, 0, "nobody looks who is at rest");

    case.serves("bb", url, Some("cc"), true);
    let told = case.told();
    assert_eq!(case.looker("Menu").as_deref(), Some("rel-1"));
    let [(to, text)] = told.as_slice() else {
        panic!("{told:?}")
    };
    assert_eq!(to, "local_rel-1");
    let opens = "**A last look is yours: `Menu` of T-0001.** dry-peer built it, and what serves holds it.";
    assert!(text.starts_with(opens), "{text}");
    assert!(
        text.contains("  What to see: live: the page is seen\n"),
        "{text}"
    );
    assert!(text.contains("\n2. It prints.\n"), "{text}");
    let whole = "`bin/co look works T-0001 Menu \"<what, where, what it showed>\" --seen \"1=<what it showed>\" \
                 --seen \"2=<what it showed>\"` ends the look.";
    assert!(text.contains(whole), "{text}");
    assert_eq!(case.told(), []);
}

/// The page changes while the daemon runs, and an update may put the page before back. Breaks: offer the look before the page
/// that serves holds the merge; go on with what served at the daemon's start; or let a repository wait of which nothing is
/// known to serve.
#[test]
fn a_look_at_the_page_is_open_while_the_page_that_serves_holds_it() {
    let mut case = Case::merged();
    case.rest(&[("dev-2", "developer"), ("dev-3", "developer")]);
    let mut github = Case::telling("aa", URL, Some("cc"), false);
    let page = &pull(URL).repo;
    let newer = (
        page.to_string(),
        commit_id("cc").to_string(),
        "bb".to_owned(),
    );
    github.holds.insert(newer);
    let (github, serving) = (Arc::new(github), Arc::new(Programs::default()));
    serving.puts(&github, page, "aa");
    case.duty = Case::duty(
        &case.desk,
        &case.kept,
        Arc::clone(&github),
        Arc::clone(&serving),
    );
    case.told();
    assert_eq!(
        (case.told(), case.looked()),
        (vec![], true),
        "the older page"
    );
    serving.puts(&github, page, "bb");
    assert_eq!(case.told().len(), 1);
    assert_eq!(case.looker("Menu").as_deref(), Some("dev-2"));
    serving.puts(&github, page, "aa");
    case.desk.at("2026-12-17T14:00:00Z");
    assert_eq!(case.told(), [], "the older page is back");

    let mut unnamed = Case::merged();
    unnamed.rest(&[("dev-2", "developer")]);
    unnamed.serves("aa", &program(), Some("cc"), false);
    unnamed.told();
    unnamed.told();
    let looker = unnamed.looker("Menu");
    assert_eq!(
        looker.as_deref(),
        Some("dev-2"),
        "nothing tells what serves"
    );
}

/// The page's history does not read, or its settings, so that not even its repository is known. Breaks: end the pass, and
/// no look of any other repository opens; or offer the page's look on a guess.
#[test]
fn a_page_that_does_not_read_holds_up_no_look_at_co() {
    let own = &program();
    for settings_read in [true, false] {
        let mut case = Case::new();
        case.plan(&[TAKEN, &TAKEN.replace("Menu", "Fee")].join("\n"));
        case.takes_row("Fee", PEER, "dry-peer");
        for (url, row) in [(URL, "Menu"), (own, "Fee")] {
            case.links_row(url, row);
            case.settles(url, PrState::Merged);
        }
        case.rest(&[("dev-2", "developer")]);
        let mut github = Case::telling("bb", own, Some("cc"), true);
        // Of the page nobody tells what its commit holds.
        let page = github.settled[own].clone();
        github.settled.insert(URL.to_owned(), page);
        let (github, serving) = (Arc::new(github), Arc::new(Programs::default()));
        serving.puts(&github, &pull(own).repo, "bb");
        match settings_read {
            true => serving.puts(&github, &pull(URL).repo, "aa"),
            false => serving.unread(),
        }
        case.duty = Case::duty(&case.desk, &case.kept, github, serving);
        case.told();
        let told = case.told();
        let free = |row: &str| {
            told.iter()
                .any(|(_, text)| text.contains(&format!("yours: `{row}` of")))
        };
        assert_eq!(["Fee", "Menu"].map(free), [true, false], "{told:?}");
    }
}

/// Break: keep the developers waiting for helpers that are not there.
#[test]
fn a_developer_gets_a_look_at_once_where_nobody_helps() {
    let mut case = Case::merged();
    case.rest(&[("dev-2", "developer")]);
    case.told();
    let told = case.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, "local_dev-2");
}

/// Dev-3 built `Till`. Breaks: give one member two looks; take the newest first; or give them by the rows' names.
#[test]
fn each_member_at_rest_gets_one_look_the_oldest_first() {
    let mut case = Case::three(("local_dev-3", "dev-3"));
    let clock = case.desk.tasks.clock();
    for (minute, row, url) in [
        (1, "Till", ROWS[2].1),
        (2, "Menu", ROWS[0].1),
        (3, "Fee", ROWS[1].1),
    ] {
        clock.set(format!("2026-12-17T10:0{minute}:00Z").parse().unwrap());
        case.log(LookOpened {
            row: row.to_owned(),
            requests: BTreeSet::from([pull(url).into()]).into(),
        });
    }
    case.rest(&[("dev-2", "developer"), ("dev-3", "developer")]);
    case.told();
    let lookers = ["Till", "Menu", "Fee"].map(|row| case.looker(row));
    let names = lookers.each_ref().map(Option::as_deref);
    assert_eq!(names, [Some("dev-2"), Some("dev-3"), None]);
}

/// Breaks: leave a look with a member for ever; give it back to the one it left; say nothing to them, or leave their ask
/// open; or take it from them where nobody else is at rest.
#[test]
fn a_look_that_nobody_settled_in_an_hour_goes_to_the_next_at_rest() {
    let mut case = Case::merged();
    case.desk.tasks.clock().set(NOW.parse().unwrap());
    case.rest(&[("dev-2", "developer")]);
    case.told();
    assert_eq!(case.told().len(), 1);
    assert_eq!(case.looker("Menu").as_deref(), Some("dev-2"));
    let hour = "2026-12-17T11:05:00Z".parse().unwrap();
    assert_eq!(case.duty.next(NOW.parse().unwrap()), Some(hour));
    let open = |case: &Case, member: &str| {
        let queue = |mailroom: &Mailroom| mailroom.inbox(member).queue().count();
        case.desk.room.read(queue)
    };
    assert_eq!(open(&case, "local_dev-2"), 1);
    case.desk.at("2026-12-17T11:04:00Z");
    assert_eq!(case.told(), []);
    case.desk.at("2026-12-17T11:05:00Z");
    let told = case.told();
    assert!(
        told[0].1.contains("is yours since"),
        "nobody else: {told:?}"
    );
    assert_eq!(case.looker("Menu").as_deref(), Some("dev-2"));

    case.rest(&[("dev-2", "developer"), ("dev-3", "developer")]);
    let clock = case.desk.tasks.clock();
    clock.set("2026-12-17T11:06:00Z".parse().unwrap());
    case.desk.at("2026-12-17T11:06:00Z");
    let told = case.told();
    let [(to, text), (next, yours)] = told.as_slice() else {
        panic!("{told:?}")
    };
    assert_eq!(to, "local_dev-2");
    assert!(
        text.contains("left you") && text.contains("dev-3 has it now"),
        "{text}"
    );
    assert_eq!(case.looker("Menu").as_deref(), Some("dev-3"));
    assert_eq!(next, "local_dev-3");
    assert!(yours.starts_with("**A last look is yours: "), "{yours}");
    assert_eq!(case.told(), []);
    assert_eq!(
        (open(&case, "local_dev-2"), open(&case, "local_dev-3")),
        (0, 1)
    );
}

/// Breaks: remind a holder that was put to rest, which wakes it each hour; or wake it as another gets its look.
#[test]
fn who_was_put_to_rest_is_not_reminded_of_its_look() {
    let mut case = Case::merged();
    case.desk.tasks.clock().set(NOW.parse().unwrap());
    case.rest(&[("dev-2", "developer")]);
    case.told();
    assert_eq!(case.told().len(), 1);
    case.desk.rests("dev-2");
    case.rest(&[]);
    case.desk.at("2026-12-17T11:05:00Z");
    assert_eq!(case.told(), []);
    let hour = "2026-12-17T12:05:00Z".parse().unwrap();
    let next = case.duty.next("2026-12-17T11:05:00Z".parse().unwrap());
    assert_eq!(next, Some(hour));

    case.rest(&[("dev-3", "developer")]);
    case.desk.at("2026-12-17T12:05:00Z");
    let Passed::Told(ids) = case.desk.duties.turn(&mut case.duty) else {
        panic!("the turn did not run")
    };
    let sent: Vec<_> = ids.iter().map(|id| case.desk.room.logged(*id)).collect();
    let [left, next] = sent.as_slice() else {
        panic!("{sent:?}")
    };
    assert_eq!(
        (&*left.to, &*next.to),
        (
            &["local_dev-2".to_owned()][..],
            &["local_dev-3".to_owned()][..]
        )
    );
    assert!(left.text.contains("dev-3 has it now"), "{}", left.text);
    assert_eq!(left.wake, Some(Wake::Ride));
}

/// Break: take a look for told once it is given, and who has it hears nothing where the words did not go out.
#[test]
fn a_look_whose_words_did_not_go_out_is_told_at_the_next_pass_once() {
    let mut case = Case::merged();
    case.told();
    case.rest(&[("dev-2", "developer")]);
    let mut unsaved = LastMergeTold::default();
    let tells = case.duty.pass(&mut unsaved, NOW.parse().unwrap()).unwrap();
    assert_eq!(tells.len(), 1);
    assert_eq!(case.looker("Menu").as_deref(), Some("dev-2"));
    assert_eq!(case.hearers(), ["local_dev-2"]);
    assert_eq!(case.told(), []);
}

/// Break: tell of the looks alone that the pass itself gives, and who got one as their turn ended hears nothing.
#[test]
fn a_look_given_as_a_turn_ends_is_told_once() {
    let mut case = Case::merged();
    case.told();
    case.rest(&[("dev-2", "developer")]);
    let staff = case.desk.store.reading().roster().unwrap();
    let member = staff.member("dev-2").expect("dev-2");
    let task = TASK.parse().unwrap();
    case.kept.give(&task, "Menu", member, None).unwrap();
    assert_eq!(case.hearers(), ["local_dev-2"]);
    assert_eq!(case.told(), []);
}

/// Dev-2 lets the look go, and dev-3 takes it before the next pass. Break: leave dev-2's ask open.
#[test]
fn a_look_that_changed_hands_between_two_passes_leaves_no_ask_behind() {
    let mut case = Case::merged();
    case.rest(&[("dev-2", "developer")]);
    case.told();
    assert_eq!(case.told().len(), 1);
    let open = |case: &Case| {
        let queue = |mailroom: &Mailroom| mailroom.inbox("local_dev-2").queue().count();
        case.desk.room.read(queue)
    };
    assert_eq!(open(&case), 1);
    case.log(LookWaits {
        row: "Menu".to_owned(),
        on: "a guest".to_owned(),
        seen: Some(SeenOnce::Event("a guest comes".to_owned())),
        shown: Vec::new(),
    });
    let clock = case.desk.tasks.clock();
    clock.set("2026-12-17T10:10:00Z".parse().unwrap());
    case.desk.at("2026-12-17T10:10:00Z");
    case.taken("dev-3");
    assert_eq!((case.told(), open(&case)), (vec![], 0));
}

/// Breaks: give a look before it can be seen; forget it then; or go on for ever where only an event was named.
#[test]
fn a_look_that_waits_is_given_once_it_can_be_seen() {
    let event = SeenOnce::Event("a guest comes".to_owned());
    let at = SeenOnce::At("2026-12-17T12:00:00+00:00".parse().unwrap());
    for (seen, before, then) in [
        (at, "2026-12-17T11:59:00Z", "2026-12-17T12:00:00Z"),
        (event, "2026-12-18T10:04:00Z", "2026-12-18T10:05:00Z"),
    ] {
        let mut case = Case::merged();
        case.told();
        case.desk.tasks.clock().set(NOW.parse().unwrap());
        case.taken("dev-2");
        case.log(LookWaits {
            row: "Menu".to_owned(),
            on: "a guest".to_owned(),
            seen: Some(seen),
            shown: Vec::new(),
        });
        case.rest(&[("dev-3", "developer")]);
        for (moment, looker) in [(NOW, None), (before, None), (then, Some("dev-3"))] {
            case.desk.at(moment);
            case.told();
            assert_eq!(case.looker("Menu").as_deref(), looker, "{moment}");
        }
        case.desk.tasks.clock().set(then.parse().unwrap());
    }
}

/// Breaks: ask a builder once for each row; or take the question back while one of its rows waits for the answer.
#[test]
fn the_rows_of_one_builder_are_one_question() {
    let mut case = Case::three((PEER, "dry-peer"));
    let rows = ROWS.map(|(row, _)| row);
    case.steps_of(&rows, &["Write the page", "live: the page is seen"], 0);
    let told = case.told();
    assert_eq!(told.len(), 1);
    for row in rows {
        let answer = format!("`bin/co look later T-0001 {row} ");
        assert!(told[0].1.contains(&answer), "{told:?}");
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
    let open = rows.map(|row| case.task().open_look(row).is_some());
    assert_eq!(open, [false, true, true]);
}

/// What the version before reads of the looks that were free, none of it with a default.
#[derive(serde::Deserialize)]
struct Offered {
    looks: BTreeSet<Subtask>,
    heard: BTreeMap<String, At>,
}

/// Break: leave out what the version before reads, and after a way back its duty stands still.
#[test]
fn the_version_before_reads_the_record_of_this_one() {
    #[derive(serde::Deserialize)]
    struct Before {
        offered: Offered,
    }
    let mut case = Case::merged();
    case.rest(&[("dev-2", "developer")]);
    let mut told = LastMergeTold::default();
    for _ in 0..3 {
        case.duty.pass(&mut told, NOW.parse().unwrap()).unwrap();
    }
    let kept = serde_json::to_string(&told).unwrap();
    let Before { offered } = serde_json::from_str(&kept).unwrap();
    assert_eq!((offered.looks.len(), offered.heard.len()), (0, 1));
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

/// Break: show the row's last step where its builder said how to see it live.
#[test]
fn whoever_has_a_look_hears_how_to_see_it_in_the_builders_words() {
    let mut case = Case::merged();
    case.steps(&["Write the page", "live: the page is seen"], 1);
    case.log(PrLook {
        url: pull(URL).into(),
        row: "Menu".to_owned(),
        how: "open /menu".to_owned(),
        shows: "both dishes".to_owned(),
    });
    case.rest(&[("dev-2", "developer")]);
    case.told();
    let told = case.told();
    assert_eq!(told.len(), 1);
    let words = "  How to see it: open /menu\n  It has to show: both dishes\n";
    assert!(told[0].1.contains(words), "{told:?}");
    assert!(!told[0].1.contains("live: the page"), "{told:?}");
}

/// Breaks: leave a row open that stood merged before a merge ended a row; do it at each pass; or forget the look at a done
/// row.
#[test]
fn a_row_that_stands_merged_is_done_once_and_its_look_is_given() {
    let mut case = Case::merged();
    case.log(LookOpened {
        row: "Menu".to_owned(),
        requests: BTreeSet::from([pull(URL).into()]).into(),
    });
    let open = |case: &Case| {
        let plan = case.desk.store.plan(TASK).unwrap();
        plan.open_row("Menu").is_some()
    };
    assert!(open(&case));
    case.told();
    assert!(!open(&case));
    case.rest(&[("dev-3", "developer")]);
    let told = case.told();
    let ends = case.task().events.len();
    let look = case.task().open_look("Menu").cloned().expect("the look");
    assert_eq!(look.holder.map(|one| one.name).as_deref(), Some("dev-3"));
    assert_eq!(told.len(), 1);
    assert!(told[0].1.contains("Menu"), "{told:?}");
    assert_eq!(case.told(), []);
    assert_eq!(case.task().events.len(), ends);
}

/// Breaks: drop what the end of a row tells its builder, where the pass opens the look or where one stands open; or tell it
/// at the next pass again.
#[test]
fn the_pass_that_ends_a_row_tells_its_builder_and_the_next_one_does_not() {
    for looked in [false, true] {
        let mut case = Case::merged();
        *case.kept.word.lock().unwrap() = "row Menu done.".to_owned();
        if looked {
            case.log(LookOpened {
                row: "Menu".to_owned(),
                requests: BTreeSet::from([pull(URL).into()]).into(),
            });
        }
        let word = (PEER.to_owned(), "row Menu done.".to_owned());
        assert_eq!(case.told(), [word], "{looked}");
        assert_eq!(case.told(), [], "{looked}");
    }
}

/// Breaks: remind at each pass; leave the reminder open after the look; or go on with one
/// whose holder left the staff.
#[test]
fn whoever_has_the_look_is_reminded_each_hour_until_it_ends() {
    let mut case = Case::merged();
    case.told();
    case.rest(&[("dev-3", "developer")]);
    let clock = case.desk.tasks.clock();
    clock.set(NOW.parse().unwrap());
    case.taken("dev-2");
    assert_eq!(case.told(), []);
    case.rest(&[]);
    case.desk.at("2026-12-17T11:04:00Z");
    assert_eq!(case.told(), []);
    case.desk.at("2026-12-17T11:05:00Z");
    let told = case.told();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, "local_dev-2");
    assert_eq!(case.told(), []);
    let open = |case: &Case| {
        let queue = |mailroom: &Mailroom| mailroom.inbox("local_dev-2").queue().count();
        case.desk.room.read(queue)
    };
    case.desk.at("2026-12-17T12:05:00Z");
    assert_eq!(
        (case.told().len(), open(&case)),
        (1, 1),
        "the last one alone stands"
    );
    case.log(LookEnded {
        row: "Menu".to_owned(),
        found: Found::Works("a guest read it".to_owned()),
        shown: Vec::new(),
        unsaid: Vec::new(),
    });
    case.plan("| Menu: the page | dry-peer (took; was free (developer)) | | done |");
    assert_eq!((case.told(), open(&case)), (vec![], 0));
}

/// Breaks: tell of a look whose day is still to come; take another row's look for this one's; or tell of it no more once
/// the day is there.
#[test]
fn a_look_set_for_a_later_day_is_told_of_to_nobody_before() {
    let mut case = Case::live(TAKEN);
    case.rest(&[("dev-2", "developer")]);
    case.told();
    case.looks_later("dry-peer", "Menu");
    assert_eq!(case.told(), []);
    case.desk.at("2026-12-18T23:00:00Z");
    assert_eq!(case.told(), []);
    case.desk.at("2026-12-19T00:05:00Z");
    let clock = case.desk.tasks.clock();
    clock.set("2026-12-19T00:05:00Z".parse().unwrap());
    assert_eq!(case.told().len(), 1);
    let mut case = Case::live(TAKEN);
    case.rest(&[("dev-2", "developer")]);
    case.told();
    case.looks_later("dry-peer", "Fee");
    assert_eq!(case.told().len(), 1, "a look at another row");
}

/// Break: offer a look at a row that changes no program.
#[test]
fn a_row_that_changes_no_program_is_closed_without_a_look() {
    let row = "| **Menu: the list of prices** `[no build]` | dry-peer (took; was free (developer)) | | open |";
    let mut case = Case::live(row);
    case.rest(&[("dev-2", "developer")]);
    case.told();
    assert_eq!((case.told(), case.looked()), (vec![], false));
}

/// Break: end the pass with an error where the limit of the account of co's code is used up, or offer the look as if that
/// merge were live.
#[test]
fn a_merge_that_was_not_read_is_ripe_once_its_accounts_limit_is_back() {
    let url = &program();
    let mut case = Case::new();
    case.rest(&[("dev-2", "developer")]);
    case.links(url);
    case.settles(url, PrState::Merged);
    let mut github = Case::telling("bb", url, Some("cc"), true);
    github
        .paused
        .extend(PROGRAM_REPOSITORY.split('/').next().map(str::to_owned));
    case.served_by(github, url, "bb");
    case.told();
    assert_eq!(case.told(), []);
    case.serves("bb", url, Some("cc"), true);
    assert_eq!(case.told().len(), 1);
}

/// Breaks: read the steps or who is at rest again while there is nothing to say.
#[test]
fn a_pass_with_nothing_to_say_reads_no_steps_and_asks_nobody() {
    let mut case = Case::merged();
    case.steps(&["Write the page", "live: the page is seen"], 1);
    case.rest(&[("dev-2", "developer")]);
    case.told();
    assert_eq!(case.told().len(), 1);
    let asked = *case.kept.asked.lock().unwrap();
    let (told, cost) = Cost::of(&FakeGitHub::new(), || case.told());
    assert_eq!((told, cost.used.files), (vec![], 0));
    assert_eq!(*case.kept.asked.lock().unwrap(), asked);
}

/// Break: hand out the look at a done row only while its builder's take stands.
#[test]
fn the_look_at_a_done_row_that_nobody_holds_is_given() {
    let mut case = Case::merged();
    case.log(LookOpened {
        row: "Menu".to_owned(),
        requests: BTreeSet::from([pull(URL).into()]).into(),
    });
    case.plan("| Menu: the page. It lists both. | free (developer) | | done |");
    case.rest(&[("dev-3", "developer")]);
    let told = case.told();
    assert_eq!(case.looker("Menu").as_deref(), Some("dev-3"));
    let told = [told, case.told()].concat();
    let parts = "1. the page.\n2. It lists both.\n";
    assert!(told[0].1.contains(parts), "{told:?}");
}

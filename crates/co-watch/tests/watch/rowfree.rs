//! The rows their member works on no more: which come free again, which stay, who hears of one and what its log keeps.

use std::{
    cell::Cell,
    fs,
    io::Write as _,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicBool,
            Ordering,
        },
    },
};

use co_core::{
    At,
    Body,
    Build,
    Config,
    Event,
    Home,
    Left,
    Paused,
    PrLinked,
    PrOutside,
    PrRow,
    PrSettled,
    PrState,
    PrTagged,
    Presence,
    PushRef,
    Refusal,
    ScopePlaces,
    StaffRow,
    TakeSaid,
    Taken,
    TaskId,
    WATCHER,
};
use co_fixtures::{
    AnySystem,
    Program as _,
    github::Repo as _,
    logs::Warnings,
    store::{
        Clones,
        git,
    },
    tasks::{
        AT,
        pull,
        session,
        step,
    },
};
use co_messages::{
    envelope::MessageId,
    messages::{
        mailroom::Mailroom,
        questions::{
            Asked,
            Question,
        },
        record::Record,
        taken::Taken as Marked,
    },
    question::About,
};
use co_run::{
    End,
    Entry,
    InTurn,
    Runs,
    What,
};
use co_store::{
    roster::{
        Change,
        Rest,
        RestEnd,
    },
    store::{
        Store,
        Write,
        Writer,
    },
    task::{
        LoadError,
        NoCarry,
        Step,
        Task,
        Tasks as _,
    },
};
use co_sys::Used;
use co_watch::{
    attendance::Attendance,
    duty::Passed,
    rowfree::{
        Limits,
        Rowfree,
        TakesBack,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

use crate::{
    duties::Desk,
    places::Leaves as _,
    runends::hint,
};

/// The staffed task (co-fixtures' `TaskFolder::staffed`), whose events are of [`AT`].
const TASK: &str = "T-0001";
const LEAD: &str = "local_team-lead";
const PEER: &str = "local_peer";
/// Whoever works while a test looks at the peer's row.
const COOK: &str = "local_cook";
/// Four hours after [`AT`], to the minute.
const NOW: &str = "2026-12-17T14:00:00Z";
/// An hour after [`NOW`].
const NEXT: &str = "2026-12-17T15:00:00Z";
/// An hour before [`NOW`].
const LATELY: &str = "2026-12-17T13:00:00+00:00";
const TAKEN: &str = "| Menu: the page | dry-peer (took; was free (developer)) | | open |";

/// What the members do, as a test sets it, and whether the peer's plan is at its limit.
#[derive(Clone, Default)]
struct Rows(Arc<Mutex<Vec<StaffRow>>>, Arc<AtomicBool>);

impl Attendance for Rows {
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal> {
        Ok(self.0.lock().unwrap().clone())
    }
}

impl Limits for Rows {
    fn limited(&self, member: &StaffRow) -> bool {
        member.session == PEER && self.1.load(Ordering::Relaxed)
    }
}

/// Gives a row back as the company does: the cell the take replaced, and the let-go in the log.
struct Gives {
    store: Arc<Store>,
    refuses: bool,
}

impl TakesBack for Gives {
    fn take_back(
        &self,
        task: &TaskId,
        taken: Option<At>,
        left: Left,
    ) -> Result<(), Refusal> {
        if self.refuses {
            return Err(Refusal::new("the log is held"));
        }
        let id = task.to_string();
        let held = self.store.load(&id).unwrap();
        assert_eq!(held.row_takes.get(&left.row).map(|take| take.at), taken);
        let plan = self.store.root().join(&id).join("plan.md");
        let text = fs::read_to_string(&plan).unwrap();
        fs::write(
            &plan,
            text.replace("dry-peer (took; was free (developer))", "free (developer)"),
        )
        .unwrap();
        let routing = Config::load(&Build::compiled()).unwrap().routing;
        let writer = Writer {
            session: &session(WATCHER),
            routing: &routing,
            carry: &mut NoCarry,
        };
        self.store
            .append(
                &id,
                |_| Ok::<_, LoadError>(left.clone().into()),
                writer,
                None,
            )
            .unwrap();
        Ok(())
    }
}

/// What the peer is asked where nothing shows work since `last`.
fn asks(last: &str) -> String {
    let last = At::from(last.parse::<Timestamp>().unwrap());
    format!(
        "T-0001 row `Menu`, which dry-peer took, shows no work since {last}. Does its work go on? Then say so with `bin/co \
         msg taken` and this message's id. Without an answer it is free again in an hour."
    )
}

/// A desk whose peer took the row `Menu`, a queue, and the peer's work folder.
struct Case {
    desk: Desk,
    rows: Rows,
    queue: TempDir,
    clones: Clones,
    /// Whether a row can't be given back.
    refuses: Cell<bool>,
    /// Until when the lead took a step each hour.
    worked: Cell<Timestamp>,
}

impl Case {
    fn new() -> Case {
        Case::with(TAKEN)
    }

    fn with(row: &str) -> Case {
        Case::taken(row, &["acme/company"])
    }

    /// The row, whose one request merged since it was taken.
    fn merged() -> Case {
        let (case, url) = (Case::new(), pull("https://github.com/acme/company/pull/12"));
        case.log(PrLinked {
            url: url.clone().into(),
            author: String::new(),
        });
        case.log(PrRow {
            url: url.clone().into(),
            row: "Menu".to_owned(),
            beside: Vec::new(),
        });
        let state = PrState::Merged;
        case.log(PrSettled {
            url: url.into(),
            state,
        });
        case
    }

    /// The row, taken with work in `repos`.
    fn taken(row: &str, repos: &[&str]) -> Case {
        let desk = Desk::planned(&[]);
        desk.hire(PEER, "dry-peer", "developer");
        let member = |session: &str, name: &str, role: &str| StaffRow {
            session: session.to_owned(),
            name: name.to_owned(),
            role: role.to_owned(),
            hired: AT.to_owned(),
            state: Presence::Idle,
            since: None,
            unread: 0,
            woke: None,
            limits: Vec::new(),
            older_settings: false,
        };
        let staff = vec![
            member(PEER, "dry-peer", "developer"),
            member(LEAD, "dry-team-lead", "team-lead"),
        ];
        let case = Case {
            desk,
            rows: Rows(Arc::new(Mutex::new(staff)), Arc::default()),
            queue: tempfile::tempdir().unwrap(),
            clones: Clones::open(),
            refuses: Cell::new(false),
            worked: Cell::new(AT.parse().unwrap()),
        };
        case.plan(row);
        case.takes(PEER, "dry-peer", repos);
        case
    }

    fn takes(&self, member: &str, name: &str, repos: &[&str]) {
        self.log(Taken {
            role: "developer".to_owned(),
            member: member.to_owned(),
            name: name.to_owned(),
            row: "Menu".to_owned(),
            repos: repos.iter().map(ToString::to_string).collect(),
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        });
    }

    fn plan(&self, row: &str) {
        let text =
            format!("| task | owner | after | state |\n|---|---|---|---|\n{row}\n");
        fs::write(self.desk.store.root().join(TASK).join("plan.md"), text).unwrap();
    }

    fn cell(&self) -> String {
        let text = fs::read_to_string(self.desk.store.root().join(TASK).join("plan.md"))
            .unwrap();
        text.lines()
            .last()
            .unwrap()
            .split('|')
            .nth(2)
            .unwrap()
            .trim()
            .to_owned()
    }

    fn log(&self, body: impl Into<Body>) {
        self.desk
            .tasks
            .append(TASK, &session(PEER), body.into(), None)
            .unwrap();
    }

    /// The staff list with the peer in `state`; without it for none.
    fn peer(&self, state: Option<Presence>) {
        self.rows.0.lock().unwrap().retain_mut(|row| {
            if row.name == "dry-peer" {
                row.state = state.unwrap_or(row.state);
            }
            state.is_some() || row.name != "dry-peer"
        });
    }

    /// A clone in the peer's work folder, on its pushed branch `menu`, untouched since [`AT`].
    fn clone(&self) -> PathBuf {
        fs::create_dir_all(self.clones.dir().join("work/dry-peer")).unwrap();
        let clone = self.clones.clone("work/dry-peer/menu");
        git(&clone, &["checkout", "-q", "-b", "menu"]);
        git(&clone, &["push", "-q", "origin", "menu"]);
        git(
            &clone,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/acme/company.git",
            ],
        );
        Case::touch(&clone.join(".git/logs/HEAD"), AT);
        clone
    }

    fn touch(file: &Path, at: &str) {
        let at: Timestamp = at.parse().unwrap();
        let file = fs::File::options().append(true).open(file).unwrap();
        file.set_modified(at.into()).unwrap();
    }

    /// A run of the peer for the task that ended then.
    fn run(&self, ended: &str) {
        self.runs("dry-peer", AT, ended);
    }

    /// A run of `owner` for the task.
    fn runs(&self, owner: &str, added: &str, ended: &str) {
        self.adds(owner, added, ended, None);
    }

    /// The same, which gets the words of `in_turn`.
    fn adds(&self, owner: &str, added: &str, ended: &str, in_turn: Option<InTurn>) {
        let what = What {
            task: Some(TASK.parse().unwrap()),
            in_turn,
            ..What::of(owner, "/work/menu", ["cargo", "test"])
        };
        let runs = Runs::at(self.queue.path()).unwrap();
        let place = runs.add(what, added.parse().unwrap()).unwrap();
        let mut entry: Entry = place.entry().clone();
        entry.ended = Some(ended.parse().unwrap());
        entry.end = Some(End::Failed(Some(101)));
        let file = self.queue.path().join(format!("{}.json", entry.id));
        fs::write(file, serde_json::to_string(&entry).unwrap()).unwrap();
        runs.leaves(place);
    }

    /// The peer's question to the lead, open since [`AT`].
    fn ask(&self, what: &str) {
        let question = Question {
            difference: None,
            id: "Q-0001".parse().unwrap(),
            at: AT.parse().unwrap(),
            asker: PEER.to_owned(),
            about: About {
                task: TASK.parse().unwrap(),
                row: None,
            },
            what: what.to_owned(),
            why: "Two are ready.".to_owned(),
            choices: Vec::new(),
            recommend: None,
            because: String::new(),
            blocks: false,
            needs: Vec::new(),
            told: Vec::new(),
        };
        let asked = Asked {
            question,
            to: "team-lead".to_owned(),
            ask: "M-0001".parse().unwrap(),
        };
        self.desk
            .room
            .add(vec![Record::QuestionAsked(asked)])
            .unwrap();
    }

    /// The cook takes a step each hour up to `now`.
    fn works(&self, now: &str) {
        let now: Timestamp = now.parse().unwrap();
        while self.worked.get() + SignedDuration::from_hours(1) <= now {
            self.worked
                .set(self.worked.get() + SignedDuration::from_hours(1));
            self.steps(COOK, self.worked.get());
        }
    }

    /// `member` takes a step in the task then.
    fn steps(&self, member: &str, at: Timestamp) {
        let log = self.desk.store.root().join(TASK).join("events.jsonl");
        let mut log = fs::File::options().append(true).open(log).unwrap();
        let event = Event {
            at: at.into(),
            session: member.to_owned(),
            body: step(Step::Execution, "on it"),
        };
        writeln!(log, "{}", event.to_json().unwrap()).unwrap();
    }

    /// Whom a pass told, and what.
    fn told(&self) -> Vec<(String, String)> {
        self.told_at(NOW)
    }

    /// The same of a pass at `now`, up to which others worked.
    fn told_at(&self, now: &str) -> Vec<(String, String)> {
        self.works(now);
        self.passes(now)
    }

    /// The same of a pass at `now`, with no work of anybody since the last.
    fn passes(&self, now: &str) -> Vec<(String, String)> {
        self.desk.at(now);
        let mut duty = Rowfree {
            store: Arc::clone(self.desk.store.reading()),
            sends: self.desk.duties.sends.clone(),
            attendance: self.rows.clone(),
            gives: Gives {
                store: Arc::clone(&self.desk.store),
                refuses: self.refuses.get(),
            },
            runs: Runs::at(self.queue.path()).unwrap(),
            work: self.clones.dir().join("work"),
            home: Home::at(self.clones.dir()),
            runner: Arc::new(AnySystem),
            co: PathBuf::from("bin/co"),
        };
        let (passed, warned) = Warnings::during(|| self.desk.duties.turn(&mut duty));
        // A row that does not read is asked nothing: a test that waited for a question shows why.
        print!("{warned}");
        let Passed::Told(ids) = passed else {
            panic!("the pass did not run: {passed:?}")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }

    /// What the peer's queue asks of it.
    fn asked(&self) -> Vec<String> {
        self.asked_of(PEER)
    }

    /// The same of `reader`.
    fn asked_of(&self, reader: &str) -> Vec<String> {
        let texts = |mailroom: &Mailroom| {
            mailroom
                .inbox(reader)
                .queue()
                .map(|sent| sent.text.clone())
                .collect()
        };
        self.desk.room.read(texts)
    }

    /// The peer says of each question that it has it.
    fn answers(&self) {
        self.answers_as(PEER);
    }

    /// The same of `reader`.
    fn answers_as(&self, reader: &str) {
        let at = self.desk.duties.clock.now().into();
        let ids: Vec<MessageId> = self.desk.room.read(|mailroom| {
            mailroom.inbox(reader).queue().map(|sent| sent.id).collect()
        });
        let marks = ids.into_iter().map(|id| {
            Record::Taken(Marked {
                id,
                by: reader.to_owned(),
                to: WATCHER.to_owned(),
                at,
                acts: Vec::new(),
                missed: Vec::new(),
            })
        });
        self.desk.room.add(marks.collect()).unwrap();
    }

    fn left(&self) -> Option<Left> {
        let task: Arc<Task> = self.desk.store.load(TASK).unwrap().into();
        task.row_lefts.get("Menu").cloned()
    }
}

/// Break: leave the clone, the run or the notice to the member out, tell of the row at each pass, or leave the words to its
/// member at the row.
#[test]
fn a_row_nobody_worked_on_is_free_again_and_its_log_keeps_what_is_known() {
    let case = Case::new();
    case.desk
        .works(&[("developer/work/T-0001/Menu", PEER)], &[]);
    let clone = case.clone();
    case.run(AT);
    assert_eq!(case.told_at("2026-12-17T13:59:00Z"), [], "a minute early");
    assert_eq!(case.told(), [(LEAD.to_owned(), asks(AT))], "its chat left");
    assert_eq!(case.asked_of(LEAD), [asks(AT)]);
    assert_eq!(case.told_at("2026-12-17T14:59:00Z"), [], "a minute early");
    assert!(case.cell().starts_with("dry-peer (took"));

    let told = case.told_at(NEXT);
    assert_eq!(case.asked_of(LEAD), [""; 0], "the question is taken back");
    assert_eq!(case.cell(), "free (developer)");
    let left = case.left().expect("the let-go");
    assert_eq!(left.name, "dry-peer");
    assert_eq!(
        left.because.as_deref(),
        Some("shows no work on it since 2026-12-17T10:00:00+00:00 and did not answer")
    );
    let pushed = PushRef {
        repo: "acme/company".parse().unwrap(),
        branch: "menu".to_owned(),
    };
    assert_eq!(left.branch, Some(pushed));
    assert!(left.done.starts_with("branch `menu` at "), "{}", left.done);
    let place = format!(
        ", in {}; run 1 of `cargo test`: failed, exit code 101",
        clone.display()
    );
    assert!(left.done.ends_with(&place), "{}", left.done);
    let known = format!("What is known of the work: {}.", left.done);
    assert_eq!(
        told,
        [
            (
                LEAD.to_owned(),
                format!(
                    "T-0001 row `Menu` is free again: dry-peer took it and shows no work on it since \
                     2026-12-17T10:00:00+00:00 and did not answer. {known}"
                )
            ),
            (
                "developer/work/T-0001/Menu".to_owned(),
                format!(
                    "T-0001 row `Menu`, which dry-peer took, is free again: shows no work on it since \
                     2026-12-17T10:00:00+00:00 and did not answer. Whoever goes on with it takes it: `bin/co take T-0001 Menu`. {known}"
                )
            )
        ]
    );
    assert_eq!(case.told_at(NEXT), [], "a later pass");
}

/// Break: look for the clone's own branch name at origin alone, and work pushed under another name is told as nowhere.
#[test]
fn a_row_that_is_free_again_names_the_branch_that_its_clone_follows() {
    let case = Case::new();
    let clone = case.clone();
    git(
        &clone,
        &["branch", "-q", "--set-upstream-to", "origin/menu"],
    );
    git(&clone, &["branch", "-m", "work"]);
    Case::touch(&clone.join(".git/logs/HEAD"), AT);
    assert_eq!(case.told().len(), 1);
    case.told_at(NEXT);
    let left = case.left().expect("the let-go");
    let pushed = PushRef {
        repo: "acme/company".parse().unwrap(),
        branch: "menu".to_owned(),
    };
    assert_eq!(left.branch, Some(pushed));
    assert!(left.done.starts_with("branch `work` at "), "{}", left.done);
}

/// Break: say that origin does not have the commit, or name the branch that it follows, where nobody told the clone which
/// branch is the default one.
#[test]
fn a_row_that_is_free_again_says_that_its_clone_knows_no_default_branch() {
    let case = Case::new();
    let clone = case.clone();
    clone.holds_origins("main", "HEAD");
    git(&clone, &["symbolic-ref", "-d", "refs/remotes/origin/HEAD"]);
    git(
        &clone,
        &["branch", "-q", "--set-upstream-to", "origin/main"],
    );
    Case::touch(&clone.join(".git/logs/HEAD"), AT);
    assert_eq!(case.told().len(), 1);
    case.told_at(NEXT);
    let left = case.left().expect("the let-go");
    assert_eq!(left.branch, None);
    assert!(
        left.done
            .contains("does not know the default branch of its origin: `git remote set-head origin -a`"),
        "{}",
        left.done
    );
}

/// Break: name the branch that a clone follows whatever it is, and a branch begun at the trunk is told as pushed to it.
#[test]
fn a_row_that_is_free_again_names_no_trunk_as_its_work() {
    let case = Case::new();
    let clone = case.clone();
    git(&clone, &["branch", "-m", "work"]);
    clone.holds_origins("main", "HEAD");
    git(
        &clone,
        &["branch", "-q", "--set-upstream-to", "origin/main"],
    );
    Case::touch(&clone.join(".git/logs/HEAD"), AT);
    assert_eq!(case.told().len(), 1);
    case.told_at(NEXT);
    let left = case.left().expect("the let-go");
    assert!(left.done.starts_with("branch `work` at "), "{}", left.done);
    assert_eq!(left.branch, None);
}

/// Breaks, each in turn: read the queue for a row whose member took a step; go on past the run that a row asks for; or
/// past the row's take where its member asked for none.
#[test]
fn a_pass_reads_the_queue_only_as_far_back_as_a_row_asks() {
    let read = |case: &Case| {
        case.told();
        let before = Used::so_far().files;
        // The store stands as the first pass read it.
        case.told();
        Used::so_far().files - before
    };
    let case = Case::new();
    for added in ["2026-12-17T08:00:00+00:00", "2026-12-17T09:00:00+00:00", AT] {
        case.runs("dry-cook", added, added);
    }
    assert_eq!(
        read(&case),
        2,
        "the one since the take, and the one that shows the rest to be older"
    );
    case.run(AT);
    case.runs("dry-cook", "2026-12-17T10:01:00+00:00", AT);
    assert_eq!(read(&case), 2, "the newest one, and the member's own");
    case.steps(PEER, LATELY.parse().unwrap());
    assert_eq!(read(&case), 0);
}

/// Breaks, each in turn: count no answer as a sign of work; ask once alone; leave the question open where work shows.
#[test]
fn a_member_who_says_so_or_works_again_keeps_the_row() {
    let case = Case::new();
    assert_eq!(case.told(), [(PEER.to_owned(), asks(AT))]);
    case.answers();
    assert_eq!(case.told_at(NEXT), []);
    assert_eq!(case.told_at("2026-12-17T18:59:00Z"), []);
    assert_eq!(
        case.told_at("2026-12-17T19:00:00Z"),
        [(PEER.to_owned(), asks(NEXT))]
    );

    let file = case.clone().join("menu.rs");
    fs::write(&file, "// the menu").unwrap();
    Case::touch(&file, "2026-12-17T19:30:00Z");
    assert_eq!(case.told_at("2026-12-17T20:00:00Z"), []);
    assert_eq!(case.asked(), [""; 0], "the question is taken back");
    assert!(case.cell().starts_with("dry-peer (took"));
}

/// Breaks: ask the taker by name, whose chat works on something else; or look for the question with the taker alone, and what the
/// lead answers counts for nothing, or no answer does as one.
#[test]
fn the_lead_answers_for_a_taker_whose_chat_works_on_something_else() {
    let row = "developer/work/T-0001/Menu";
    let left = Case::new();
    left.desk.works(&[(row, PEER)], &[]);
    assert_eq!(left.told(), [(LEAD.to_owned(), asks(AT))]);
    left.answers_as(LEAD);
    assert_eq!(left.told_at(NEXT), []);
    assert!(left.cell().starts_with("dry-peer (took"));

    let there = Case::new();
    there.desk.works(&[(row, PEER)], &[(row, PEER)]);
    assert_eq!(there.told(), [(row.to_owned(), asks(AT))]);
}

/// Breaks, one a line: leave the runs out of `seen`; the commits, then the changed files, out of `Clones::read`; the
/// requests, the waits, the days, or the questions out of `held`; the pause out of `pass`.
#[test]
fn a_row_with_a_sign_of_work_or_something_to_wait_for_stays() {
    let ran = Case::new();
    ran.run(LATELY);

    let committed = Case::new();
    Case::touch(&committed.clone().join(".git/logs/HEAD"), LATELY);

    let wrote = Case::new();
    let file = wrote.clone().join("menu.rs");
    fs::write(&file, "// the menu").unwrap();
    Case::touch(&file, LATELY);

    let requested = Case::new();
    let request = pull("https://github.com/acme/company/pull/12");
    requested.log(PrLinked {
        url: request.clone().into(),
        author: String::new(),
    });
    requested.log(PrRow {
        url: request.into(),
        row: "Menu".to_owned(),
        beside: Vec::new(),
    });

    let merged = Case::merged();

    let waits = Case::with(
        "| Mark | dry-team-lead | | open |\n| Menu: the page | dry-peer (took; was free (developer)) | Mark | open |",
    );
    let held = Case::with(
        "| Menu: the page | dry-peer (took; was free (developer)) | | held (the owner's word) |",
    );

    let asked = Case::new();
    asked.ask("Which menu goes live?");
    let paused = Case::new();
    let word = "W-0001".parse().unwrap();
    paused.log(Paused { word });

    let cases = [
        ("a run", ran),
        ("a commit", committed),
        ("a changed file", wrote),
        ("a request", requested),
        ("a merged request", merged),
        ("a wait", waits),
        ("a hold", held),
        ("a question", asked),
        ("a pause", paused),
    ];
    for (what, case) in cases {
        assert_eq!(case.told(), [], "{what}");
        assert!(case.cell().starts_with("dry-peer (took"), "{what}");
    }
}

/// Break: take a run that `co` added in the member's name for its work on the row.
#[test]
fn a_run_that_nobody_waits_for_is_no_sign_of_work() {
    let case = Case::new();
    case.adds("dry-peer", LATELY, LATELY, Some(hint()));
    assert_eq!(case.told(), [(PEER.to_owned(), asks(AT))]);
}

/// Break: take a design that names no row for work on the row.
#[test]
fn a_design_without_a_row_is_no_sign_of_work() {
    for design in [false, true] {
        let case = Case::new();
        let request = pull("https://github.com/acme/company/pull/12");
        case.log(PrLinked {
            url: request.clone().into(),
            author: String::new(),
        });
        let seat = PrTagged {
            url: request.into(),
            importance: "design:architect".to_owned(),
            groups: vec![vec!["architect".to_owned()]],
            holds: ScopePlaces::default(),
            without: Vec::new(),
        };
        if design {
            case.log(seat);
        }
        assert_eq!(case.told().is_empty(), !design, "design: {design}");
    }
}

/// Break: count a merge from before the take.
#[test]
fn a_row_taken_again_after_its_merge_is_asked_about() {
    let case = Case::merged();
    case.desk
        .tasks
        .clock()
        .set("2026-12-17T11:00:00Z".parse().unwrap());
    case.takes(PEER, "dry-peer", &["acme/company"]);
    assert_eq!(
        case.told_at(NEXT),
        [(PEER.to_owned(), asks("2026-12-17T11:00:00Z"))]
    );
}

/// Breaks, each in turn: leave the files beside the clones out of `over`; or count them for each row.
#[test]
fn a_file_beside_the_clones_is_work_for_a_row_in_no_repository() {
    for (repos, stays) in [(&[][..], true), (&["acme/company"][..], false)] {
        let case = Case::taken(TAKEN, repos);
        let report = case.clone().parent().unwrap().join("report.md");
        fs::write(&report, "The menu reads well.").unwrap();
        Case::touch(&report, LATELY);
        assert_eq!(case.told().is_empty(), stays, "{repos:?}");
    }
}

/// Break: count a clone that does not read as one without work.
#[test]
fn a_clone_that_does_not_read_keeps_the_row() {
    let case = Case::new();
    fs::remove_file(case.clone().join(".git/logs/HEAD")).unwrap();
    fs::write(
        case.clones.dir().join("work/dry-peer/menu/.git/index"),
        "no index",
    )
    .unwrap();
    assert_eq!(case.told(), []);
    assert!(case.cell().starts_with("dry-peer (took"));
}

/// Break: ask the clone with a git that follows its settings.
#[test]
fn no_program_that_a_clone_names_starts_as_its_work_is_looked_at() {
    let case = Case::new();
    let (program, mark) = (
        case.queue.path().join("program"),
        case.queue.path().join("mark"),
    );
    let script = format!("#!/bin/sh\ntouch '{}'\n", mark.display());
    program.script(&script).unwrap();
    git(
        &case.clone(),
        &["config", "core.fsmonitor", &program.to_string_lossy()],
    );
    assert_eq!(case.told(), [(PEER.to_owned(), asks(AT))]);
    assert!(!mark.exists());
}

/// Break: read what another was asked as asked of whoever has the row now.
#[test]
fn a_question_ends_where_another_takes_the_row() {
    let case = Case::new();
    assert_eq!(case.told(), [(PEER.to_owned(), asks(AT))]);
    case.plan("| Menu: the page | dry-team-lead (took; was free (developer)) | | open |");
    case.takes(LEAD, "dry-team-lead", &[]);
    assert_eq!(
        case.told_at("2026-12-17T14:30:00Z"),
        [(
            LEAD.to_owned(),
            asks(AT).replace("dry-peer", "dry-team-lead")
        )]
    );
    assert_eq!(case.asked(), [""; 0]);
}

/// Break: forget the question where the row can't be given back.
#[test]
fn a_row_that_could_not_be_given_back_is_given_back_by_the_next_pass() {
    let case = Case::new();
    assert_eq!(case.told(), [(PEER.to_owned(), asks(AT))]);
    case.refuses.set(true);
    assert_eq!(case.told_at(NEXT), []);
    assert_eq!(case.asked(), [asks(AT)]);
    case.refuses.set(false);
    assert!(!case.told_at("2026-12-17T16:00:00Z").is_empty());
    assert_eq!(case.cell(), "free (developer)");
}

/// Breaks, each in turn: wait for a member who left, or for one set to off; free the row of one between two
/// sessions as fast.
#[test]
fn the_row_of_a_member_who_left_or_is_off_is_free_at_once_and_one_without_a_session_keeps_it()
 {
    let ways = [
        (None, Some("is no longer on the staff")),
        (Some(Presence::Off), Some("is set to off")),
        (Some(Presence::Down), None),
    ];
    for (state, because) in ways {
        let case = Case::new();
        case.log(step(Step::Execution, "on it"));
        case.peer(state);
        let told = case.told_at("2026-12-17T10:05:00Z");
        assert_eq!(
            case.cell() == "free (developer)",
            because.is_some(),
            "{state:?}"
        );
        let to: Vec<&str> = told.iter().map(|(to, _)| to.as_str()).collect();
        // `co` refuses a message to one that is off.
        assert_eq!(to, &[LEAD][..usize::from(because.is_some())], "{state:?}");
        if let Some(because) = because {
            let text = &told.first().unwrap().1;
            assert!(
                text.contains(&format!("dry-peer took it and {because}. ")),
                "{text}"
            );
        }
    }
}

/// Breaks, each in turn: count the time in which nobody took a step; leave that time out of the question's hour.
#[test]
fn time_in_which_nobody_works_counts_for_no_row() {
    let case = Case::new();
    assert_eq!(case.passes("2026-12-24T10:00:00Z"), [], "a week later");
    case.worked.set("2026-12-24T10:00:00Z".parse().unwrap());
    case.log(step(Step::Execution, "on it"));
    assert_eq!(case.told_at("2026-12-24T14:59:00Z"), [], "a minute early");
    assert_eq!(
        case.told_at("2026-12-24T15:00:00Z"),
        [(PEER.to_owned(), asks(AT))]
    );
    assert_eq!(case.passes("2026-12-31T11:00:00Z"), []);
    assert!(case.cell().starts_with("dry-peer (took"));
}

/// What keeps the peer from work.
#[derive(Clone, Copy, Debug)]
enum Stop {
    State(Presence),
    Limit,
}

impl Case {
    /// The peer can't work since `at`.
    fn stops(&self, stop: Stop, at: &str) {
        let at = At::from(at.parse::<Timestamp>().unwrap());
        self.rows.0.lock().unwrap()[0].since = Some(at);
        match stop {
            Stop::State(state) => self.peer(Some(state)),
            Stop::Limit => self.rows.1.store(true, Ordering::Relaxed),
        }
    }

    /// It can work again.
    fn goes_on(&self) {
        self.peer(Some(Presence::Idle));
        self.rows.1.store(false, Ordering::Relaxed);
    }
}

/// Breaks, one a stop: leave its arm out of `members`. And: forget what the passes before found.
#[test]
fn time_in_which_its_member_cannot_work_counts_for_no_row() {
    for stop in [Stop::State(Presence::Stuck), Stop::Limit] {
        let case = Case::new();
        // Two hours at work, two stopped, and two at work again.
        case.stops(stop, "2026-12-17T12:00:00Z");
        for now in ["2026-12-17T12:00:00Z", "2026-12-17T13:00:00Z", NOW] {
            assert_eq!(case.told_at(now), [], "{stop:?} at {now}");
        }
        case.goes_on();
        assert_eq!(
            case.told_at("2026-12-17T15:59:00Z"),
            [],
            "{stop:?}, a minute early"
        );
        assert_eq!(
            case.told_at("2026-12-17T16:00:00Z"),
            [(PEER.to_owned(), asks(AT))],
            "{stop:?}"
        );
    }
}

/// Breaks, each in turn: tell of it at each pass; forget it while another session of the member works; take the next
/// question for this one.
#[test]
fn a_member_a_day_at_a_question_keeps_its_row_and_the_lead_hears_it_once() {
    let case = Case::new();
    let hears = |since: &str| {
        let text = format!(
            "**dry-peer has stood at a question in its own window since {since}** and can't go on until a person answers \
             it there. It keeps what it took: {TASK} `Menu`. Leave it there, or give it to another with `bin/co plan`."
        );
        [(LEAD.to_owned(), text)]
    };
    case.stops(Stop::State(Presence::Stuck), AT);
    assert_eq!(case.told_at("2026-12-18T09:00:00Z"), [], "an hour early");
    assert_eq!(case.told_at("2026-12-18T10:00:00Z"), hears(AT));
    case.peer(Some(Presence::Working));
    assert_eq!(
        case.told_at("2026-12-18T11:00:00Z"),
        [],
        "another session of it works"
    );
    case.peer(Some(Presence::Stuck));
    assert_eq!(case.told_at("2026-12-19T10:00:00Z"), [], "once");
    // Answered, it stands at the next one.
    case.stops(Stop::State(Presence::Stuck), "2026-12-19T09:30:00Z");
    assert_eq!(case.told_at("2026-12-20T09:00:00Z"), []);
    assert_eq!(
        case.told_at("2026-12-20T10:00:00Z"),
        hears("2026-12-19T09:30:00+00:00")
    );
    assert!(case.cell().starts_with("dry-peer (took"));
}

/// Break: leave the holds that ended out of `Taken::of`.
#[test]
fn a_hold_of_all_work_counts_for_no_row() {
    let case = Case::new();
    let at = |at: &str| At::from(at.parse::<Timestamp>().unwrap());
    let held = Change::Held {
        at: at("2026-12-17T12:00:00Z"),
        entry: "entry-1".to_owned(),
        words: "Everybody stops.".to_owned(),
        except: Default::default(),
    };
    case.desk.roster(held, "held");
    let lifted = Change::Lifted {
        at: at(NOW),
        entry: "entry-2".to_owned(),
        words: "Go on.".to_owned(),
        stops: None,
    };
    case.desk.roster(lifted, "lifted");
    assert_eq!(case.told_at("2026-12-17T15:59:00Z"), [], "a minute early");
    assert_eq!(
        case.told_at("2026-12-17T16:00:00Z"),
        [(PEER.to_owned(), asks(AT))]
    );
}

/// Breaks: keep the review of a request from outside with a taker who does nothing while a stop that lets it go on stands,
/// or take the time of one that ended off its days; or free the review of one of ours meanwhile.
#[test]
fn a_stop_that_excepts_a_row_leaves_no_review_of_a_request_from_outside_with_its_taker() {
    let url = pull("https://github.com/acme/company/pull/12");
    let at = |at: &str| At::from(at.parse::<Timestamp>().unwrap());
    let review = |from_outside: bool, lifted: bool| {
        let case = Case::new();
        let plan = format!(
            "| task | owner | files | after | state |\n|---|---|---|---|---|\n\
             | Menu: {url} | dry-peer (took; was free (developer)) | review {url} | | open |\n"
        );
        fs::write(case.desk.store.root().join(TASK).join("plan.md"), plan).unwrap();
        if from_outside {
            case.log(PrOutside {
                url: url.clone(),
                author: "grace".to_owned(),
            });
        }
        let held = Change::Held {
            at: at("2026-12-17T11:00:00Z"),
            entry: "entry-1".to_owned(),
            words: "All but one stop.".to_owned(),
            except: [format!("{TASK}/Docs")].into(),
        };
        case.desk.roster(held, "held");
        if lifted {
            let lifted = Change::Lifted {
                at: at("2026-12-17T13:00:00Z"),
                entry: "entry-2".to_owned(),
                words: "Go on.".to_owned(),
                stops: None,
            };
            case.desk.roster(lifted, "lifted");
        }
        case.told()
    };
    for lifted in [false, true] {
        assert_eq!(review(false, lifted), [], "ours, lifted: {lifted}");
        assert_eq!(
            review(true, lifted),
            [(PEER.to_owned(), asks(AT))],
            "from outside, lifted: {lifted}"
        );
    }
}

/// Breaks: take off the last of two holds alone; or take one off for a row that it leaves out.
#[test]
fn a_hold_that_ended_counts_for_the_rows_it_stopped() {
    let holds = |case: &Case, except: &str, from: &str, to: &str| {
        let at = |at: &str| At::from(at.parse::<Timestamp>().unwrap());
        let held = Change::Held {
            at: at(from),
            entry: from.to_owned(),
            words: "All but one stop.".to_owned(),
            except: [format!("{TASK}/{except}")].into(),
        };
        case.desk.roster(held, "held");
        let lifted = Change::Lifted {
            at: at(to),
            entry: to.to_owned(),
            words: "Go on.".to_owned(),
            stops: None,
        };
        case.desk.roster(lifted, "lifted");
    };
    let stopped = Case::new();
    holds(
        &stopped,
        "Docs",
        "2026-12-17T11:00:00Z",
        "2026-12-17T12:00:00Z",
    );
    holds(
        &stopped,
        "Docs",
        "2026-12-17T13:00:00Z",
        "2026-12-17T15:00:00Z",
    );
    // Four hours at work and the three of both holds.
    assert_eq!(
        stopped.told_at("2026-12-17T16:59:00Z"),
        [],
        "a minute early"
    );
    assert_eq!(
        stopped.told_at("2026-12-17T17:00:00Z"),
        [(PEER.to_owned(), asks(AT))]
    );

    let left_out = Case::new();
    holds(
        &left_out,
        "Menu",
        "2026-12-17T12:00:00Z",
        "2026-12-17T13:00:00Z",
    );
    assert_eq!(left_out.told(), [(PEER.to_owned(), asks(AT))]);
}

/// Break: count the time at a limit for the question's hour.
#[test]
fn a_question_stands_while_its_member_cannot_answer() {
    let case = Case::new();
    assert_eq!(case.told(), [(PEER.to_owned(), asks(AT))]);
    case.stops(Stop::Limit, NOW);
    assert_eq!(case.told_at(NEXT), []);
    assert_eq!(case.asked(), [asks(AT)]);
    assert!(case.cell().starts_with("dry-peer (took"));
}

/// Breaks: ask a member at rest about its row; leave a question from before the rest standing, which wakes it; or count the
/// time of its rest once that ended.
#[test]
fn a_member_at_rest_is_asked_nothing_and_its_rest_counts_for_no_row() {
    let case = Case::new();
    let logs = |change: Change| {
        let add =
            |write: &mut Write<'_>| write.add_rows(slice::from_ref(&change), "staff");
        case.desk.store.write(add).unwrap();
    };
    assert_eq!(case.told(), [(PEER.to_owned(), asks(AT))]);
    logs(Change::Rest(Rest {
        at: NOW.parse::<Timestamp>().unwrap().into(),
        name: "dry-peer".to_owned(),
        by: LEAD.to_owned(),
        why: "a test".to_owned(),
        size: None,
    }));
    for now in [NEXT, "2026-12-17T22:00:00Z"] {
        assert_eq!(case.told_at(now), [], "{now}");
        assert_eq!(case.asked(), Vec::<String>::new(), "{now}");
    }
    assert!(case.cell().starts_with("dry-peer (took"));
    logs(Change::RestEnd(RestEnd {
        at: "2026-12-17T22:00:00Z".parse::<Timestamp>().unwrap().into(),
        name: "dry-peer".to_owned(),
        by: LEAD.to_owned(),
    }));
    assert_eq!(
        case.told_at("2026-12-17T22:30:00Z"),
        [(PEER.to_owned(), asks(AT))],
        "the four hours before its rest count"
    );
}

/// Break: add up a rest by the passes that find it alone, and what lies between two of them counts as quiet.
#[test]
fn a_rest_between_two_passes_counts_for_no_row() {
    let case = Case::new();
    let logs = |change: Change| {
        let add =
            |write: &mut Write<'_>| write.add_rows(slice::from_ref(&change), "staff");
        case.desk.store.write(add).unwrap();
    };
    let at = |at: &str| at.parse::<Timestamp>().unwrap().into();
    logs(Change::Rest(Rest {
        at: at("2026-12-17T12:10:00Z"),
        name: "dry-peer".to_owned(),
        by: LEAD.to_owned(),
        why: "a test".to_owned(),
        size: None,
    }));
    logs(Change::RestEnd(RestEnd {
        at: at("2026-12-17T12:40:00Z"),
        name: "dry-peer".to_owned(),
        by: LEAD.to_owned(),
    }));
    assert_eq!(case.told(), []);
    assert_eq!(case.told_at("2026-12-17T14:29:00Z"), [], "a minute early");
    assert_eq!(
        case.told_at("2026-12-17T14:30:00Z"),
        [(PEER.to_owned(), asks(AT))]
    );
}

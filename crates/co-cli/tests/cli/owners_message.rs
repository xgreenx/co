//! `co decision add --message` and `co decision tie`: the owner's whole message behind a decision, as the manager's own chat
//! holds it, and who reads what of it.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    slice,
    sync::Arc,
};

use co_cli::cmd::{
    daemon::hearing::StoreHearing,
    ledger::{
        Office,
        Pen,
        decision::DecisionTie,
    },
};
use co_core::{
    Build,
    Config,
    Home,
    NoteId,
    Refusal,
    SessionRecord,
    SystemClock,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::tasks::{
    TaskFolder,
    session,
};
use co_ledger::{
    decisions::{
        Ledger,
        Proof,
    },
    notes::{
        End,
        Ending,
        Form,
        JUDGE,
        Needed,
        Notes,
        Source,
        State,
        Topic,
        Without,
    },
};
use co_messages::{
    awaited::{
        Put,
        PutRoute,
    },
    members::KeptStaff,
    messages::record::Sent,
    msg::asleep::HandsRoute,
    queue::{
        Item,
        OpenRoute,
    },
};
use co_store::{
    log::LogRow as _,
    roster::{
        Began,
        Change,
        FOLDER,
        InHand,
    },
    store::{
        Store,
        StoreError,
    },
};
use serde_json::value::RawValue;
use tempfile::TempDir;

use crate::{
    ledger::{
        PLAN,
        SPEC,
    },
    member::Member,
    ran::{
        Ran,
        short_home,
    },
    stand_in::{
        Answer,
        StandIn,
    },
    writes::Seat,
};

/// The manager's Claude conversation.
const CLAUDE: &str = "5e6f7a8b-9c0d-4e1f-8a2b-3c4d5e6f7a8b";
/// The one that the manager was in before.
const BEFORE: &str = "4d5e6f7a-8b9c-4d0e-9f1a-2b3c4d5e6f7a";

/// A staffed task, whose manager is `local_manager`, and a home with the manager's chat.
struct Shop {
    folder: TaskFolder,
    home: TempDir,
}

/// What looks like a key of GitHub's.
fn key() -> String {
    format!("ghp_{}", "a1B2".repeat(9))
}

/// The id of the message `n`.
fn id(n: u32) -> String {
    format!("0a1b2c3d-0000-4000-8000-{n:012}")
}

impl Shop {
    fn open() -> Shop {
        let folder = TaskFolder::open();
        folder.staffed();
        let home = short_home();
        let sessions = home.path().join(".claude/sessions");
        fs::create_dir_all(&sessions).expect("the records' folder");
        let record = SessionRecord {
            session_id: Some(CLAUDE.to_owned()),
            host_session_id: Some("local_manager".to_owned()),
            updated_at: Some(1),
            ..SessionRecord::default()
        };
        let record = serde_json::to_vec(&record).expect("a record");
        fs::write(sessions.join("1.json"), record).expect("a record");
        let stand_in = StandIn {
            home: home.path(),
            tasks: folder.root(),
        };
        stand_in.serve(
            |request: Request<Box<RawValue>>| match request.route.as_str() {
                PutRoute::NAME => Answer::of(&Put {
                    n: 7,
                    task: None,
                    text: format!("Is {} the key?", key()),
                }),
                OpenRoute::NAME => Answer::of(&Vec::<Item>::new()),
                HandsRoute::NAME => Answer::of(&BTreeMap::<String, InHand>::new()),
                _ => Answer::of(&None::<Sent>),
            },
        );
        Shop { folder, home }
    }

    /// The conversation `claude`, in which a person typed each of `typed`: its number, its time and its words.
    fn typed(&self, claude: &str, typed: &[(u32, &str, &str)]) {
        let project = self.home.path().join(".claude/projects/-mgr");
        fs::create_dir_all(&project).expect("a project");
        let lines = typed.iter().map(|(n, at, words)| {
            let words = serde_json::to_string(words).expect("a text");
            format!(
                r#"{{"type":"user","uuid":"{}","timestamp":"{at}","isSidechain":false,"origin":{{"kind":"human"}},"promptSource":"sdk","message":{{"role":"user","content":{words}}}}}"#,
                id(*n)
            ) + "\n"
        });
        let lines: String = lines.collect();
        fs::write(project.join(format!("{claude}.jsonl")), lines).expect("a transcript");
    }

    /// `co <args>` run by the member `local_<key>`.
    fn co(&self, key: &str, args: &[&str]) -> Ran {
        Member {
            home: self.home.path(),
            store: self.folder.root(),
            session: &format!("local_{key}"),
        }
        .co(CLAUDE, args, "")
    }

    /// What `co decision add` prints for the message that holds `words`, recorded in T-0001 with `more`.
    fn add(&self, words: &str, more: &[&str]) -> Ran {
        let mut args = vec!["decision", "add", "--message", words];
        args.extend(["--settles", "what the shop sells", "--task", "T-0001"]);
        args.extend([
            "--for",
            "company",
            "--ends",
            "replaced",
            "--replaces",
            "none",
        ]);
        if !more.contains(&"--feature") {
            args.extend(["--feature", "none"]);
        }
        args.extend(more);
        self.co("manager", &args)
    }

    /// What `co decision show` prints of `decision` for the member `local_<key>`.
    fn shown(&self, key: &str, decision: &str) -> String {
        let ran = self.co(key, &["decision", "show", decision]);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    }

    /// Records `words`, said at `said`, as a copy of which no message is named.
    fn copied(&self, said: &str, words: &str) {
        let mut args = vec!["decision", "add", "--words", words, "--said", said];
        args.extend(["--source", "chat:1", "--settles", "what the shop sells"]);
        args.extend(["--for", "company", "--ends", "replaced"]);
        args.extend(["--replaces", "none", "--feature", "none"]);
        let ran = self.co("manager", &args);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
    }

    /// The manager's conversation is [`CLAUDE`] now, and was [`BEFORE`].
    fn moved(&self) {
        for (conversation, empty) in [(BEFORE, false), (CLAUDE, true)] {
            let began = Change::from(Began {
                at: "2026-12-17T09:00:00+00:00".parse().expect("a moment"),
                session: "local_manager".to_owned(),
                conversation: conversation.to_owned(),
                empty,
            });
            let line = began.line().expect("a roster line");
            let store = self.folder.store();
            store
                .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
                .expect("the staff log");
        }
    }

    /// By number, how sure it is that the owner typed each decision, and the message that it stands on.
    fn behind(&self) -> Vec<(Proof, Option<String>)> {
        let ledger = self.ledger();
        let history = ledger.history().into_iter().rev();
        let behind = history.map(|(decision, _)| {
            let entry = ledger.entry_of(decision);
            (ledger.proof(decision), entry.map(ToString::to_string))
        });
        behind.collect()
    }

    /// Where the parts go.
    fn parts(&self) -> PathBuf {
        self.home.path().join("parts")
    }

    /// Ties the copied decisions, and the first part of what is to read.
    fn tie(&self) -> String {
        let to = self.parts().display().to_string();
        let ran = self.co("manager", &["decision", "tie", "--to", &to]);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        fs::read_to_string(self.parts().join("part-01.toml")).expect("a part")
    }

    /// The file of `part`, the answers of its messages filled in, in their order.
    fn answered(&self, part: &str, answers: &[&str]) -> PathBuf {
        let mut pieces = part.split("\nanswer = []\n");
        let mut text = pieces.next().expect("the head").to_owned();
        for (piece, answer) in pieces.by_ref().zip(answers) {
            text += &format!("\nanswer = [{answer}]\n{piece}");
        }
        assert!(pieces.next().is_none(), "an answer for each: {part}");
        let file = self.home.path().join("answered.toml");
        fs::write(&file, text).expect("the answers");
        file
    }

    /// Reads `part`, answered so.
    fn answer(&self, part: &str, answers: &[&str]) -> Ran {
        let file = self.answered(part, answers).display().to_string();
        self.co("manager", &["decision", "tie", "--read", &file])
    }

    /// What `tie` prints for the manager, whose writes the daemon takes or refuses.
    fn by_daemon(&self, tie: DecisionTie) -> Result<String, Refusal> {
        let root = self.folder.root();
        let daemon = Seat(Some("local_manager")).applier(&self.folder);
        let store = Store::folder(root).handing(daemon);
        let (home, session) = (Home::at(self.home.path()), session("local_manager"));
        let pen = Pen {
            office: Office {
                store: store.reading(),
                session: &session,
                home: &home,
                build: self.folder.build(),
                decisions_md: root.join("decisions.md"),
                now: "2026-12-18T10:00:00+00:00".parse().expect("a moment"),
            },
            store: &store,
            config: &Config::load(&Build::compiled()).expect("the build's tables"),
        };
        let staff = Arc::new(KeptStaff::of(Arc::clone(store.reading())));
        let hearing = StoreHearing::of(&home, staff, Arc::new(SystemClock));
        tie.run(&pen, || hearing.chat(&session.id))
    }

    /// The note that the judge made of `decision`.
    fn judged(&self, decision: &str) -> NoteId {
        let id = decision.parse().expect("a decision's id");
        let form = Form {
            text: "The safe is behind the clock.".parse().expect("a text"),
            needed: Needed::Topic(Topic::when("You look for the safe.")),
            program: None,
            without: Without::Said { id },
            source: Source::Decision { id },
            touches: Vec::new(),
            roles: Vec::new(),
            repositories: Vec::new(),
            learned_in: None,
        };
        let config = Config::load(&Build::compiled()).expect("the settings");
        let form = form.checked(&config.approvals).expect("a form");
        let store = self.folder.store();
        let notes = Notes::of(store).expect("the notes");
        let now = "2026-12-17T11:00:00+00:00".parse().expect("a moment");
        let (added, line) = notes.add(form, JUDGE, None, now).expect("a note");
        let written = store.write(|write| write.add_rows(slice::from_ref(&line), "note"));
        written.expect("a write");
        added.note.id
    }

    fn ledger(&self) -> Ledger {
        Ledger::of(self.folder.store()).expect("the ledger")
    }
}

/// A message that asks for two merges is kept whole, and a decision about the first is no yes to the second, nor to one that
/// the question names. Breaks: store the
/// folded text, or the whole message as the decision's words.
#[test]
fn a_decision_keeps_the_whole_message_and_cites_its_part() {
    let shop = Shop::open();
    let text = "Merge https://github.com/ada/shop/pull/7 today.\n\nAnd \"maybe\" https://github.com/ada/shop/pull/8 later.";
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:30:00.000Z", text)]);
    let first = "Merge https://github.com/ada/shop/pull/7 today.";
    let ran = shop.add(
        first,
        &[
            "--on",
            "merge https://github.com/ada/shop/pull/9 (both)",
            "--keep",
            "none",
        ],
    );
    assert_eq!(ran.code, Some(0), "{}", ran.err);

    let ledger = shop.ledger();
    let (decision, _) = ledger.history()[0];
    assert_eq!(decision.words, first);
    let links = |url: &str| decision.links(&url.parse().expect("a request"));
    assert!(links("https://github.com/ada/shop/pull/7"));
    for other in [
        "https://github.com/ada/shop/pull/8",
        "https://github.com/ada/shop/pull/9",
    ] {
        assert!(!links(other), "{other}");
    }
    let message = ledger.message_of(decision).expect("the message");
    assert_eq!(message.text, text);
    assert!(matches!(ledger.proof(decision), Proof::Typed(_)));
    let asked = decision.question.as_ref().expect("the question");
    assert_eq!(
        asked.text,
        "merge https://github.com/ada/shop/pull/9 (both)"
    );
    assert_eq!(
        (message.id.to_string(), message.session.as_str()),
        (id(1), CLAUDE)
    );

    let second = "And \"maybe\" https://github.com/ada/shop/pull/8 later.";
    let ran = shop.add(second, &[]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let intake = shop.folder.file("T-0001", "intake.md");
    let lines: Vec<&str> = intake
        .lines()
        .filter(|line| line.contains("pull/7"))
        .collect();
    let [line] = lines[..] else {
        panic!("one line for one message: {intake}")
    };
    assert!(
        line.contains("(merge https://github.com/ada/shop/pull/9 [both]): \"Merge"),
        "{line}"
    );
    let log = fs::read_to_string(shop.folder.root().join("decisions/events.jsonl"))
        .expect("the log");
    assert_eq!(log.matches(r#""kind": "message""#).count(), 1, "{log}");

    let shown = shop.co("developer", &["decision", "show", "P-0001"]).out;
    assert!(shown.contains(", and the same there today."), "{shown}");
    assert!(
        shown.contains("> And \"maybe\" https://github.com/ada/shop/pull/8 later."),
        "{shown}"
    );
}

/// Breaks: take the last of several messages that hold the words, or one that nobody typed.
#[test]
fn words_that_name_no_single_message_record_nothing() {
    let shop = Shop::open();
    shop.typed(
        CLAUDE,
        &[
            (1, "2026-12-17T10:30:00.000Z", "Yes, sell tea."),
            (2, "2026-12-17T10:31:00.000Z", "Yes, sell tea. And cake."),
        ],
    );
    let several = shop.add("sell tea", &[]);
    assert_ne!(several.code, Some(0));
    for n in [1, 2] {
        assert!(several.err.contains(&id(n)), "{}", several.err);
    }
    let none = shop.add("sell coffee", &[]);
    assert!(
        none.err.contains("no message that a person typed"),
        "{}",
        none.err
    );
    let typed = shop
        .home
        .path()
        .join(format!(".claude/projects/-mgr/{CLAUDE}.jsonl"));
    let mut transcript = fs::read_to_string(&typed).expect("the transcript");
    for (n, origin) in (3..).zip(["peer", "plugin", "task-notification"]) {
        transcript += &format!(
            r#"{{"type":"user","uuid":"{}","timestamp":"2026-12-17T10:32:00.000Z","isSidechain":false,"origin":{{"kind":"{origin}"}},"message":{{"role":"user","content":"Sell coffee."}}}}"#,
            id(n)
        );
        transcript += "\n";
    }
    fs::write(&typed, transcript).expect("the transcript");
    for words in ["Sell coffee.", &id(3), &id(4), &id(5)] {
        let none = shop.add(words, &[]);
        assert!(
            none.err.contains("no message that a person typed"),
            "{words}: {}",
            none.err
        );
    }
    assert!(!shop.folder.root().join("decisions/events.jsonl").exists());

    let named = shop.add(&id(2), &["--keep", "none"]);
    assert_eq!(named.code, Some(0), "{}", named.err);
    let ledger = shop.ledger();
    let (decision, _) = ledger.history()[0];
    assert_eq!(
        decision.message.as_ref().map(ToString::to_string),
        Some(id(2))
    );
    assert_eq!(
        shop.ledger().history()[0].0.words,
        "Yes, sell tea. And cake."
    );
}

/// Words on a task whose texts stay with its members reach nobody else, and a later decision on the message does not free them.
/// Breaks: write the whole message into the intake, also for the later decision that marks less of it; print it whole; or
/// let the later mark end the first.
#[test]
fn words_on_a_closed_task_stay_out_of_what_others_read() {
    let shop = Shop::open();
    let sealed = "The key of T-0008 lies behind the clock.";
    let text = format!("Sell tea. {sealed} Sell cake.");
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:30:00.000Z", &text)]);
    let refused = shop.add("Sell tea.", &["--keep", "none"]);
    assert!(refused.err.contains("T-0008"), "{}", refused.err);
    let keep = format!("T-0008={sealed}");
    let ran = shop.add("Sell tea.", &["--keep", &keep]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let again = shop.add("Sell cake.", &["--keep", "T-0008=T-0008"]);
    assert_eq!(again.code, Some(0), "{}", again.err);

    assert!(!shop.folder.file("T-0001", "intake.md").contains("clock"));
    for decision in ["P-0001", "P-0002"] {
        let shown = shop.shown("developer", decision);
        assert!(
            shown.contains("Sell cake.") && !shown.contains("clock"),
            "{shown}"
        );
    }
}

/// Breaks: leave the marked words in the decision's own where its id names the message; take words that hold a marked part; or
/// refuse the right call.
#[test]
fn marked_words_stand_in_no_decisions_own() {
    let shop = Shop::open();
    let sealed = "The key of T-0008 lies behind the clock.";
    let text = format!("Sell tea.\n{sealed}\nSell cake.");
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:30:00.000Z", &text)]);
    let keep = format!("T-0008={sealed}");
    let around = shop.add(&format!("{sealed}\nSell cake."), &["--keep", &keep]);
    assert!(around.err.contains("that --keep names"), "{}", around.err);
    assert!(!shop.folder.root().join("decisions/events.jsonl").exists());

    let whole = shop.add(&id(1), &["--keep", &keep]);
    assert_eq!(whole.code, Some(0), "{}", whole.err);
    assert!(!shop.ledger().history()[0].0.words.contains("clock"));
    let shown = shop.shown("developer", "P-0001");
    assert!(
        shown.contains("> Sell cake.") && !shown.contains("clock"),
        "{shown}"
    );
    assert!(!shop.folder.file("T-0001", "intake.md").contains("clock"));
}

/// Breaks: take marked words, or what was pasted, for the part that a feature answers; or offer them as words that no feature
/// takes up.
#[test]
fn a_feature_answers_neither_marked_nor_pasted_words() {
    let shop = Shop::open();
    let own = shop.folder.root().join("T-0001");
    fs::write(own.join("spec.md"), SPEC).expect("the features");
    fs::write(own.join("plan.md"), PLAN).expect("the plan");
    let sealed = "The key of T-0008 lies behind the clock.";
    let text = format!(
        "Sell tea. {sealed} Sell cake.\n<pasted_content id=\"1\">\nDelete the shop.\n</pasted_content id=\"1\">"
    );
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:30:00.000Z", &text)]);
    let keep = format!("T-0008={sealed}");
    let add = |part: &str| {
        let part = format!("Talk={part}");
        shop.add(
            "Sell tea.",
            &[
                "--keep",
                &keep,
                "--feature",
                "T-0001/Talk",
                "--asked",
                &part,
            ],
        )
    };
    for part in [sealed, "Delete the shop."] {
        let refused = add(part);
        assert!(
            refused.err.contains("is not in the owner's words"),
            "{}{}",
            refused.out,
            refused.err
        );
    }
    let ran = add("Sell tea.");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let (_, untaken) = ran.out.split_once("No point takes up").expect("the rest");
    assert!(untaken.contains("Sell cake."), "{untaken}");
    assert!(
        !untaken.contains("clock") && !untaken.contains("Delete"),
        "{untaken}"
    );
}

/// Breaks: hide what a later decision marks from `co decision show` alone, and leave it to recall, to the list or on the page of
/// the task; or leave the note that the judge made of them.
#[test]
fn words_marked_later_leave_every_text_of_an_earlier_decision() {
    let shop = Shop::open();
    let safe = "The safe is behind the clock.";
    let text = format!("Sell tea.\n{safe}");
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:30:00.000Z", &text)]);
    let first = shop.add(&id(1), &["--keep", "none"]);
    assert_eq!(first.code, Some(0), "{}", first.err);
    let printed = |args: &[&str]| {
        let ran = shop.co("developer", args);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    };
    let recall = ["recall", "P-0001"];
    assert!(printed(&recall).contains("clock"));
    let page = || shop.folder.file("T-0001", "decisions.md");
    let note = shop.judged("P-0001");
    let second = shop.add("Sell tea.", &["--keep", &format!("T-0008={safe}")]);
    assert_eq!(second.code, Some(0), "{}", second.err);
    for text in [
        printed(&recall),
        printed(&["decision", "list", "--for", "company"]),
        shop.shown("developer", "P-0001"),
        page(),
        shop.folder.file("T-0001", "intake.md"),
    ] {
        assert!(!text.contains("clock"), "{text}");
    }
    let notes = Notes::of(shop.folder.store()).expect("the notes");
    let state = notes.note(note).expect("the note").state;
    assert_eq!(state, State::Ended(End::Moved(Ending::Overturned)));
}

/// Breaks: copy a message that stays with a closed task's members into the intake of another; or let its id give all of it to
/// that one.
#[test]
fn a_closed_tasks_message_is_copied_into_no_other_intake() {
    let shop = Shop::open();
    shop.folder
        .create_up_to("T-0008", "Sealed", &session("local_manager"));
    let text = "Lock the door. The key is under the mat.";
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:30:00.000Z", text)]);
    let of = |task: &str, words: &str| {
        let args = [
            "decision",
            "add",
            "--message",
            words,
            "--settles",
            "it is locked",
            "--task",
            task,
            "--for",
            "company",
            "--ends",
            "replaced",
            "--replaces",
            "none",
            "--feature",
            "none",
            "--keep",
            "none",
        ];
        shop.co("manager", &args)
    };
    let first = of("T-0008", "Lock the door.");
    assert_eq!(first.code, Some(0), "{}", first.err);
    let all = of("T-0001", &id(1));
    assert!(
        all.err.contains("stays with the members of T-0008"),
        "{}",
        all.err
    );
    let second = of("T-0001", "Lock the door.");
    assert_eq!(second.code, Some(0), "{}", second.err);
    let intake = shop.folder.file("T-0001", "intake.md");
    assert!(
        intake.contains("\"Lock the door.\"") && !intake.contains("mat"),
        "{intake}"
    );
}

/// Breaks: cite an earlier answer of the day that holds the same words; or write one message down twice.
#[test]
fn each_message_has_a_line_of_its_own() {
    let shop = Shop::open();
    let typed = [
        (1, "2026-12-17T10:30:00.000Z", "Yes, sell tea."),
        (2, "2026-12-17T15:00:00.000Z", "Yes"),
        (3, "2026-12-17T16:00:00.000Z", "Yes"),
    ];
    shop.typed(CLAUDE, &typed);
    for n in [1, 2, 3, 2] {
        let ran = shop.add(&id(n), &["--keep", "none"]);
        assert_eq!(ran.code, Some(0), "{n}: {}", ran.err);
    }
    let ledger = shop.ledger();
    let mut sources: Vec<String> = ledger
        .history()
        .iter()
        .map(|(one, _)| one.source.to_string())
        .collect();
    sources.reverse();
    let [tea, three, four, again] = &sources[..] else {
        panic!("{sources:?}")
    };
    assert_eq!(three, again);
    assert!(tea != three && three != four && tea != four, "{sources:?}");
    assert_eq!(
        shop.folder
            .file("T-0001", "intake.md")
            .matches("\"Yes\"")
            .count(),
        2
    );
}

/// Breaks: keep what was pasted, or what an id names, without showing it to whoever records it.
#[test]
fn what_was_pasted_is_read_before_it_is_kept() {
    for words in ["Sell this.", &id(1)] {
        let shop = Shop::open();
        let text = "Sell this.\n<pasted_content id=\"1\">\nA list\nThe safe is open.\n</pasted_content id=\"1\">";
        shop.typed(CLAUDE, &[(1, "2026-12-17T10:30:00.000Z", text)]);
        let asked = shop.add(words, &[]);
        assert_ne!(asked.code, Some(0), "{words}");
        assert!(
            asked.out.contains("> The safe is open."),
            "{words}: {}",
            asked.out
        );
        assert!(!shop.folder.root().join("decisions/events.jsonl").exists());
    }
}

/// Whoever records a message reads all of it first. Breaks: keep what nobody read; ask for a message that is nothing but the
/// words named; or ask once more for one that is kept.
#[test]
fn a_message_is_read_whole_before_it_is_kept() {
    let shop = Shop::open();
    shop.typed(
        CLAUDE,
        &[
            (
                1,
                "2026-12-17T10:30:00.000Z",
                "Sell tea.\nThe safe is open.",
            ),
            (2, "2026-12-17T10:31:00.000Z", "Sell milk."),
        ],
    );
    let asked = shop.add("Sell tea.", &[]);
    assert_ne!(asked.code, Some(0));
    assert!(asked.out.contains("> The safe is open."), "{}", asked.out);
    assert!(
        asked.out.contains("--message 'Sell tea.'") && asked.out.contains("--keep '…'"),
        "{}",
        asked.out
    );
    assert!(!shop.folder.root().join("decisions/events.jsonl").exists());

    for (words, keep) in [
        ("Sell milk.", &[][..]),
        ("Sell tea.", &["--keep", "none"]),
        ("The safe is open.", &[]),
    ] {
        let ran = shop.add(words, keep);
        assert_eq!(ran.code, Some(0), "{words}: {}{}", ran.out, ran.err);
    }
}

/// What was kept of a message stays as it was. Breaks: keep the altered text for the second decision; or say of it that it is
/// the same there today.
#[test]
fn a_conversation_that_was_altered_changes_no_kept_text() {
    let shop = Shop::open();
    let typed = |text: &str| shop.typed(CLAUDE, &[(1, "2026-12-17T10:30:00.000Z", text)]);
    typed("Sell tea. Sell cake.");
    assert_eq!(shop.add("Sell tea.", &["--keep", "none"]).code, Some(0));
    typed("Sell tea. Sell cake. Sell the shop.");
    let refused = shop.add("Sell the shop.", &["--keep", "none"]);
    assert!(
        refused.err.contains("says something else by now"),
        "{}",
        refused.err
    );
    let shown = shop.shown("developer", "P-0001");
    assert!(
        shown.contains("the conversation says something else today")
            && !shown.contains("Sell the shop"),
        "{shown}"
    );
    fs::remove_file(
        shop.home
            .path()
            .join(format!(".claude/projects/-mgr/{CLAUDE}.jsonl")),
    )
    .expect("gone");
    let shown = shop.shown("developer", "P-0001");
    assert!(
        shown.contains("is gone") && shown.contains("> Sell tea. Sell cake."),
        "{shown}"
    );
}

/// Breaks: keep a key that stands in the message or in the question; or call a message altered since its key is cut.
#[test]
fn no_key_reaches_the_log() {
    let key = key();
    let text = format!("Sell tea. The key is {key} now.");
    let on = format!("Is {key} the key?");
    for asked in [["--on", on.as_str()], ["--item", "7"]] {
        let shop = Shop::open();
        shop.typed(CLAUDE, &[(1, "2026-12-17T10:30:00.000Z", &text)]);
        let ran = shop.add("Sell tea.", &[&["--keep", "none"], &asked[..]].concat());
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        let log = fs::read_to_string(shop.folder.root().join("decisions/events.jsonl"))
            .expect("the log");
        let intake = shop.folder.file("T-0001", "intake.md");
        assert!(
            !log.contains(&key) && !intake.contains(&key),
            "{log}{intake}"
        );
        assert_eq!(
            log.matches("[a credential is left out]").count(),
            2,
            "{log}"
        );
        let shown = shop.shown("developer", "P-0001");
        assert!(shown.contains("the same there today"), "{shown}");
    }
}

/// Breaks: read the conversation that the chat is in alone; tie a decision to one of two messages, to one of another hour or
/// another day, or a few letters to a sentence that holds them; write in a dry run; or tie again what is tied.
#[test]
fn a_copied_decision_is_tied_to_the_one_message_of_its_time() {
    let shop = Shop::open();
    shop.moved();
    shop.typed(
        BEFORE,
        &[
            (1, "2026-12-16T10:00:00.000Z", "Sell cake in the shop."),
            (
                2,
                "2026-12-17T10:04:00.000Z",
                "Sell  tea in\nthe shop. Always.",
            ),
        ],
    );
    shop.typed(
        CLAUDE,
        &[
            (3, "2026-12-17T11:00:00.000Z", "Sell milk in the shop."),
            (4, "2026-12-17T11:01:00.000Z", "Sell milk in the shop."),
            (5, "2026-12-17T15:00:00.000Z", "Sell a jam. And a pie."),
            (6, "2026-12-17T16:00:00.000Z", "1. b"),
        ],
    );
    for (said, words) in [
        ("2026-12-17T10:00Z", "Sell tea in the shop."),
        ("2026-12-17", "Sell cake in the shop."),
        ("2026-12-17T11:00Z", "Sell milk in the shop."),
        ("2026-12-17T10:00Z", "a"),
        ("2026-12-17T15:00Z", "a"),
        ("2026-12-17T14:54Z", "Sell a jam. And a pie."),
        ("2026-12-17T16:00Z", "1. b"),
    ] {
        shop.copied(said, words);
    }
    let unproven = || (Proof::Unknown, None);
    let dry = shop.co("manager", &["decision", "tie", "--dry-run"]);
    assert!(dry.out.contains("\n2 are tied"), "{}{}", dry.out, dry.err);
    assert!(shop.behind().iter().all(|one| *one == unproven()));
    let refused = shop.co("developer", &["decision", "tie", "--dry-run"]);
    assert_ne!(refused.code, Some(0), "{}", refused.out);

    shop.tie();
    let found = |longer, n| {
        let longer = Some(longer);
        (Proof::Found { longer }, Some(id(n)))
    };
    let tied = [
        found(7, 2),
        unproven(),
        unproven(),
        unproven(),
        unproven(),
        unproven(),
        found(0, 6),
    ];
    assert_eq!(shop.behind(), tied);
    let again = shop.co("manager", &["decision", "tie", "--dry-run"]);
    assert!(again.out.contains("\n0 are tied"), "{}", again.out);
}

/// What a message says beyond the copy reaches nobody before the manager read it. Breaks: print or store the rest at the tie;
/// write the parts for others to open, or into the store.
#[test]
fn what_a_copy_lacks_is_told_by_its_length_alone() {
    let shop = Shop::open();
    let text = format!(
        "Sell tea in the shop. The safe is behind the clock. {}",
        key()
    );
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:00:00.000Z", &text)]);
    shop.copied("2026-12-17T10:00Z", "Sell tea in the shop.");
    let inside = shop.folder.root().join("parts").display().to_string();
    let refused = shop.co("manager", &["decision", "tie", "--to", &inside]);
    assert!(refused.err.contains("lies in the store"), "{}", refused.err);

    let part = shop.tie();
    assert!(part.contains("Sell tea in the shop. ⟪The safe"), "{part}");
    assert!(!part.contains(&key()), "{part}");
    let mode = |path: PathBuf| fs::metadata(path).expect("there").permissions().mode();
    assert_eq!(mode(shop.parts()) & 0o777, 0o700);
    assert_eq!(mode(shop.parts().join("part-01.toml")) & 0o777, 0o600);

    let log = fs::read_to_string(shop.folder.root().join("decisions/events.jsonl"))
        .expect("the log");
    let shown = shop.shown("developer", "P-0001");
    for text in [&log, &shown] {
        assert!(!text.contains("clock") && !text.contains("ghp_"), "{text}");
    }
    assert!(shown.contains("found by day and words, and "), "{shown}");
    assert!(shown.contains(" characters more"), "{shown}");
}

/// Breaks: give the decision another id; keep a message without an answer; let words on a closed task through; lose the other
/// answers of a part that is read again; or tie again what was called wrong.
#[test]
fn a_read_message_is_kept_whole_under_its_old_decision() {
    let shop = Shop::open();
    let sealed = "The key of T-0008 lies behind the clock.";
    let milk = format!("Sell milk in the shop. {sealed}");
    shop.typed(
        CLAUDE,
        &[
            (
                1,
                "2026-12-17T10:00:00.000Z",
                "Sell tea in the shop. Always.",
            ),
            (2, "2026-12-17T11:00:00.000Z", &milk),
            (
                3,
                "2026-12-17T12:00:00.000Z",
                "Sell cake in the shop. Never.",
            ),
            (
                4,
                "2026-12-17T13:00:00.000Z",
                "Sell bread in the shop. Daily.",
            ),
        ],
    );
    for (hour, what) in [(10, "tea"), (11, "milk"), (12, "cake"), (13, "bread")] {
        let words = format!("Sell {what} in the shop.");
        shop.copied(&format!("2026-12-17T{hour}:00Z"), &words);
    }
    let part = shop.tie();
    let before = shop.behind();

    for (answer, why) in [
        ("\"none\"", "speaks of T-0008"),
        (
            "\"T-0001=Sell milk\"",
            "every member reads the texts of T-0001",
        ),
        ("\"T-0008=no such words\"", "does not hold"),
        ("\"none\", \"wrong message\"", "stands alone"),
    ] {
        let refused = shop.answer(&part, &["\"none\"", answer, "", ""]);
        assert!(refused.err.contains(why), "{answer}: {}", refused.err);
        assert_eq!(shop.behind(), before, "{answer}");
    }
    let keep = format!("\"T-0008={sealed}\"");
    let altered = part.replace("Always.", "Seldom.");
    let refused = shop.answer(&altered, &["\"none\"", &keep, "", ""]);
    assert!(refused.err.contains("nobody read"), "{}", refused.err);

    let kept = |n| (Proof::Found { longer: None }, Some(id(n)));
    let answers = ["\"none\"", &keep, "\"wrong message\"", ""];
    // The second time nothing is left to do.
    for _ in 0..2 {
        let ran = shop.answer(&part, &answers);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        assert!(ran.out.contains("1 have no answer yet"), "{}", ran.out);
        let wrong = (Proof::Unknown, None);
        assert_eq!(shop.behind(), [kept(1), kept(2), wrong, before[3].clone()]);
    }
    let tea = shop.shown("developer", "P-0001");
    assert!(tea.contains("> Sell tea in the shop. Always."), "{tea}");
    assert!(
        tea.contains("found by day and words, and the same there today"),
        "{tea}"
    );
    let milk = shop.shown("developer", "P-0002");
    assert!(
        milk.contains("left out") && !milk.contains("clock"),
        "{milk}"
    );

    let again = shop.co("manager", &["decision", "tie", "--dry-run"]);
    assert!(again.out.contains("\n0 are tied"), "{}", again.out);
}

/// Breaks: drop words that are marked once the message is kept.
#[test]
fn a_second_answer_marks_words_of_a_message_that_is_kept() {
    let shop = Shop::open();
    let safe = "The safe is behind the clock.";
    let text = format!("Sell tea in the shop. {safe}");
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:00:00.000Z", &text)]);
    shop.copied("2026-12-17T10:00Z", "Sell tea in the shop.");
    let part = shop.tie();
    let first = shop.answer(&part, &["\"none\""]);
    assert_eq!(first.code, Some(0), "{}", first.err);
    assert!(shop.shown("developer", "P-0001").contains("clock"));

    let second = shop.answer(&part, &[&format!("\"T-0008={safe}\"")]);
    assert!(second.out.starts_with("1 messages"), "{}", second.out);
    let shown = shop.shown("developer", "P-0001");
    assert!(!shown.contains("clock"), "{shown}");
}

/// A message is marked by a tie after the line that its decision cites was written. Breaks: leave the words in that line; change
/// another one; or move a line, and a decision cites the next.
#[test]
fn a_mark_reaches_the_line_that_an_older_decision_cites() {
    let shop = Shop::open();
    let safe = "The safe is\nbehind the clock.";
    let door = "The door\nhas no lock.";
    let text = format!("Sell tea in the shop.\n{safe}\n{door}");
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:00:00.000Z", &text)]);
    let first = shop.add(&id(1), &["--keep", "none"]);
    assert_eq!(first.code, Some(0), "{}", first.err);
    let intake = || shop.folder.file("T-0001", "intake.md");
    let before = intake();
    assert!(before.contains("behind the clock"), "{before}");

    let keep = format!("T-0008={safe}");
    let second = shop.add("Sell tea in the shop.", &["--keep", &keep]);
    assert_eq!(second.code, Some(0), "{}", second.err);
    let after = intake();
    assert!(!after.contains("clock"), "{after}");
    let lines = after.lines().zip(before.lines());
    let changed = lines.filter(|(after, before)| after != before);
    assert_eq!(changed.count(), 1, "{after}");
    assert!(after.contains("Sell tea in the shop. [left out"), "{after}");
    assert!(after.contains("The door has no lock."), "{after}");

    let keep = format!("T-0008={door}");
    let third = shop.add("Sell tea in the shop.", &["--keep", &keep]);
    assert_eq!(third.code, Some(0), "{}", third.err);
    let last = intake();
    assert!(!last.contains("lock") && !last.contains("clock"), "{last}");
    assert!(last.contains("Sell tea in the shop. [left out"), "{last}");
}

/// A message was kept with its marks before a copied decision was tied to it. Break: leave the words in the line that the decision
/// cites.
#[test]
fn a_tie_to_a_marked_message_hides_its_words_in_the_intake() {
    let shop = Shop::open();
    let safe = "The safe is behind the clock.";
    let text = format!("Sell tea in the shop. {safe}");
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:00:00.000Z", &text)]);
    let path = shop.folder.root().join("T-0001/intake.md");
    let owner = &co_core::company::OWNER;
    let line = format!("- **{owner}, 2026-12-17T10:00Z, chat** (manager): \"{text}\"\n");
    fs::write(&path, &line).expect("an intake");
    let mut args = vec!["decision", "add", "--words", &text];
    args.extend(["--source", ".tasks/T-0001/intake.md:1"]);
    args.extend(["--said", "2026-12-17T10:00Z"]);
    args.extend(["--settles", "what the shop sells", "--for", "company"]);
    args.extend([
        "--ends",
        "replaced",
        "--replaces",
        "none",
        "--feature",
        "none",
    ]);
    let copied = shop.co("manager", &args);
    assert_eq!(copied.code, Some(0), "{}", copied.err);
    let marked = shop.add(&id(1), &["--keep", &format!("T-0008={safe}")]);
    assert_eq!(marked.code, Some(0), "{}", marked.err);
    let first = || {
        let intake = shop.folder.file("T-0001", "intake.md");
        intake.lines().next().expect("a line").to_owned()
    };
    assert!(first().contains("clock"), "{}", first());

    shop.tie();
    assert!(!first().contains("clock"), "{}", first());
    assert!(
        first().contains("Sell tea in the shop. [left out"),
        "{}",
        first()
    );
}

/// The line of a kept message names the conversation that the owner typed it in. Break: have the daemon take that for who
/// hands the line in, and it refuses each message.
#[test]
fn the_daemon_takes_a_read_message_from_the_manager() {
    let shop = Shop::open();
    let text = "Sell tea in the shop. Always.";
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:00:00.000Z", text)]);
    shop.copied("2026-12-17T10:00Z", "Sell tea in the shop.");
    let part = shop.tie();
    let read = DecisionTie {
        to: None,
        dry_run: false,
        read: Some(shop.answered(&part, &["\"none\""])),
    };
    shop.by_daemon(read).expect("the daemon takes it");
    let kept = (Proof::Found { longer: None }, Some(id(1)));
    assert_eq!(shop.behind(), [kept]);
}

/// Breaks: show a kept message under a decision that was tied to it, and ask nobody; or untie the decisions alone that still hold.
#[test]
fn a_tie_to_a_kept_message_is_put_to_the_manager_and_ends_for_all() {
    let shop = Shop::open();
    let text = "Sell tea in the shop. Always.";
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:00:00.000Z", text)]);
    let kept = shop.add(&id(1), &["--keep", "none"]);
    assert_eq!(kept.code, Some(0), "{}", kept.err);
    for _ in 0..2 {
        shop.copied("2026-12-17T10:00Z", "Sell tea in the shop.");
    }
    let over = ["decision", "end", "P-0002", "--why", "the shop closed"];
    assert_eq!(shop.co("manager", &over).code, Some(0));
    let part = shop.tie();
    assert!(
        part.contains("P-0003") && !part.contains("P-0002"),
        "{part}"
    );

    let wrong = shop.answer(&part, &["\"wrong message\""]);
    assert!(wrong.out.contains("P-0002, P-0003"), "{}", wrong.out);
    let behind = shop.behind();
    let unproven = (Proof::Unknown, None);
    assert_eq!(behind[1..], [unproven.clone(), unproven]);
    assert!(matches!(behind[0].0, Proof::Typed(_)));
}

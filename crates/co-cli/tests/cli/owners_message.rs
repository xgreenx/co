//! `co decision add --message` and `co decision tie`: the owner's whole message behind a decision, as the manager's own chat
//! holds it.

use std::{
    collections::BTreeMap,
    fs,
};

use co_core::{
    SessionRecord,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::tasks::TaskFolder;
use co_ledger::decisions::{
    Ledger,
    Proof,
};
use co_messages::{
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
    store::StoreError,
};
use serde_json::value::RawValue;
use tempfile::TempDir;

use crate::{
    member::Member,
    ran::{
        Ran,
        short_home,
    },
    stand_in::{
        Answer,
        StandIn,
    },
};

/// The manager's Claude conversation, and the one it left before.
const CLAUDE: &str = "5e6f7a8b-9c0d-4e1f-8a2b-3c4d5e6f7a8b";
const BEFORE: &str = "4d5e6f7a-8b9c-4d0e-9f1a-2b3c4d5e6f7a";
const DAY: &str = "2026-12-17";

/// A staffed task, whose manager is `local_manager`, and a home with the manager's chat.
struct Shop {
    folder: TaskFolder,
    home: TempDir,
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
                r#"{{"type":"user","uuid":"{}","timestamp":"{at}","isSidechain":false,"origin":{{"kind":"human"}},"message":{{"role":"user","content":{words}}}}}"#,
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
        args.extend(["--feature", "none"]);
        args.extend(more);
        self.co("manager", &args)
    }

    /// What `co decision add` prints for `words` that somebody copied on `said`.
    fn copied(&self, said: &str, words: &str) {
        let mut args = vec!["decision", "add", "--words", words, "--said", said];
        args.extend(["--source", "chat:1", "--settles", "what the shop sells"]);
        args.extend([
            "--for",
            "company",
            "--ends",
            "replaced",
            "--replaces",
            "none",
        ]);
        args.extend(["--feature", "none"]);
        let ran = self.co("manager", &args);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
    }

    fn ledger(&self) -> Ledger {
        Ledger::of(self.folder.store()).expect("the ledger")
    }

    /// By number, the message each decision stands on and how sure that is.
    fn behind(&self) -> Vec<(Option<String>, Proof)> {
        let ledger = self.ledger();
        let history = ledger.history().into_iter().rev();
        history
            .map(|(decision, _)| {
                let (message, proof) = ledger.message_of(decision);
                (message.map(|message| message.id.to_string()), proof)
            })
            .collect()
    }
}

/// A message that asks for two merges is kept whole, and a decision about the first is no yes to the second. Breaks: store the
/// folded text, or the whole message as the decision's words.
#[test]
fn a_decision_keeps_the_whole_message_and_cites_its_part() {
    let shop = Shop::open();
    let text = "Merge https://github.com/ada/shop/pull/7 today.\n\nAnd \"maybe\" https://github.com/ada/shop/pull/8 later.";
    shop.typed(CLAUDE, &[(1, "2026-12-17T10:30:00.000Z", text)]);
    let first = "Merge https://github.com/ada/shop/pull/7 today.";
    let ran = shop.add(first, &["--on", "the two requests (both)"]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);

    let ledger = shop.ledger();
    let (decision, _) = ledger.history()[0];
    assert_eq!(decision.words, first);
    let links = |url: &str| decision.links(&url.parse().expect("a request"));
    assert!(links("https://github.com/ada/shop/pull/7"));
    assert!(!links("https://github.com/ada/shop/pull/8"));
    let (message, proof) = ledger.message_of(decision);
    let message = message.expect("the message");
    assert_eq!((message.text.as_str(), proof), (text, Proof::Typed));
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
        line.contains("(the two requests [both]): \"Merge"),
        "{line}"
    );
    let log = fs::read_to_string(shop.folder.root().join("decisions/events.jsonl"))
        .expect("the log");
    assert_eq!(log.matches(r#""kind": "message""#).count(), 1, "{log}");

    let shown = shop.co("developer", &["decision", "show", "P-0001"]).out;
    assert!(
        shown.contains("These words are typed by the owner."),
        "{shown}"
    );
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
    assert!(!shop.folder.root().join("decisions/events.jsonl").exists());

    let named = shop.add(&id(2), &[]);
    assert_eq!(named.code, Some(0), "{}", named.err);
    assert_eq!(shop.behind(), [(Some(id(2)), Proof::Typed)]);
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
    let refused = shop.add("Sell tea.", &[]);
    assert!(refused.err.contains("T-0008"), "{}", refused.err);
    let keep = format!("T-0008={sealed}");
    let ran = shop.add("Sell tea.", &["--keep", &keep]);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let again = shop.add("Sell cake.", &["--keep", "T-0008=T-0008"]);
    assert_eq!(again.code, Some(0), "{}", again.err);

    assert!(!shop.folder.file("T-0001", "intake.md").contains("clock"));
    for decision in ["P-0001", "P-0002"] {
        let shown = shop.co("developer", &["decision", "show", decision]).out;
        assert!(
            shown.contains("Sell tea.") && !shown.contains("clock"),
            "{shown}"
        );
    }
}

/// Breaks: read the conversation that the chat is in alone; tie a decision to one of two messages, to one of another day or to
/// one that speaks of a closed task; write in a dry run; or write again what is tied.
#[test]
fn an_older_decision_is_tied_to_the_one_message_of_its_day() {
    let shop = Shop::open();
    for (conversation, empty) in [(BEFORE, false), (CLAUDE, true)] {
        let began = Change::from(Began {
            at: "2026-12-17T09:00:00+00:00".parse().expect("a moment"),
            session: "local_manager".to_owned(),
            conversation: conversation.to_owned(),
            empty,
        });
        let line = began.line().expect("a roster line");
        let store = shop.folder.store();
        store
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("the staff log");
    }
    shop.typed(
        BEFORE,
        &[
            (2, "2026-12-16T10:00:00.000Z", "Sell cake."),
            (1, "2026-12-17T10:00:00.000Z", "Sell  tea.\nAlways."),
        ],
    );
    shop.typed(
        CLAUDE,
        &[
            (3, "2026-12-17T11:00:00.000Z", "Sell milk."),
            (4, "2026-12-17T12:00:00.000Z", "Sell milk."),
            (5, "2026-12-17T13:00:00.000Z", "Sell jam. T-0008 is done."),
        ],
    );
    for words in ["Sell tea.", "Sell cake.", "Sell milk.", "Sell jam."] {
        shop.copied(DAY, words);
    }
    let unproven = || (None, Proof::Unknown);
    let dry = shop.co("manager", &["decision", "tie", "--dry-run"]);
    assert!(
        dry.out.starts_with("1 decisions stand on"),
        "{}{}",
        dry.out,
        dry.err
    );
    assert_eq!(
        shop.behind(),
        [unproven(), unproven(), unproven(), unproven()]
    );

    let refused = shop.co("developer", &["decision", "tie"]);
    assert_ne!(refused.code, Some(0), "{}", refused.out);
    let tied = shop.co("manager", &["decision", "tie"]);
    assert!(tied.out.contains("P-0002, P-0003"), "{}", tied.out);
    assert!(
        tied.out
            .contains("P-0004 stays unproven: its message speaks of T-0008"),
        "{}",
        tied.out
    );
    let found = (Some(id(1)), Proof::Found);
    assert_eq!(
        shop.behind(),
        [found.clone(), unproven(), unproven(), unproven()]
    );
    let ledger = shop.ledger();
    let history = ledger.history();
    let (oldest, _) = history.last().expect("four decisions");
    let (message, _) = ledger.message_of(oldest);
    let text = &message.expect("kept").text;
    assert_eq!(text, "Sell  tea.\nAlways.");

    let again = shop.co("manager", &["decision", "tie"]);
    assert!(again.out.starts_with("0 decisions"), "{}", again.out);
    assert_eq!(shop.behind()[0], found);
}

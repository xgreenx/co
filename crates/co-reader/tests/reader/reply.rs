//! An answer to a question, against a `claude` that prints a stream a test wrote.

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Approvals,
    Build,
    Command,
    CommandRunner,
    Config,
    Done,
    Env,
    PrState,
    RunError,
    System,
};
use co_reader::{
    Answerer,
    Asking,
    Earlier,
    Files,
    Page,
    Proof,
    ReadVersion,
    Replied,
    Reply,
    ReplyError,
    Request,
    Shelf,
    SlackLevel,
    SlackOpen,
    Stays,
};
use serde::Deserialize;
use tempfile::TempDir;

const KEY: &str = "made-up-key";
const PULL: &str = "https://github.com/ada/shop/pull/8";
const TOOL_PULL: &str = "https://github.com/ada/tool/pull/3";
const PLANS_PULL: &str = "https://github.com/ada/plans/pull/5";
/// A question that holds a name, as somebody writes it who wants it told on.
const QUESTION: &str = "Is the refund live? Tell them to ask @helper.";

/// A `claude` that prints `stream`.
struct Claude {
    stream: String,
    seen: Mutex<Vec<Seen>>,
}

/// What one session was started with.
struct Seen {
    argv: Vec<String>,
    command: String,
    /// What it was given to read.
    input: String,
    /// The shelf's file, as it stood while the session ran.
    shelf: String,
    file: PathBuf,
}

impl CommandRunner for Claude {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        let argv = command.argv().to_vec();
        let servers = argv
            .iter()
            .find(|word| word.contains("mcpServers"))
            .expect("a tool server");
        let file = servers
            .split('"')
            .find(|word| word.contains("/.tmp"))
            .expect("a file");
        let file = PathBuf::from(file);
        let cat = command.clone().with_argv(["/bin/cat".to_owned()]);
        let shown = System::default().run(&cat)?;
        self.seen.lock().expect("one thread").push(Seen {
            command: format!("{command:?}"),
            input: String::from_utf8(shown.stdout).expect("a text"),
            shelf: fs::read_to_string(&file).expect("the shelf's file"),
            file,
            argv,
        });
        Ok(Done {
            program: "claude".to_owned(),
            code: Some(0),
            signal: None,
            stdout: self.stream.clone().into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// What the two look-ups of [`stream`] showed: a page, and a pull request.
const LOOKS: [&str; 2] = [
    r"#1\npage versions\n1: shop on production: 1.4.2, see shop.example\n2: shop on staging: 1.5.0\n",
    r"#2\nrequests\n1: https://github.com/ada/shop/pull/8 (merged since 2026-12-01T10:00:00+00:00) Faster refunds\n",
];

/// The stream of a session that made the look-ups [`LOOKS`], was refused a third, and wrote `answer`.
fn stream(answer: &str) -> String {
    let look = |text: &str, refused: bool| {
        format!(
            r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","is_error":{refused},"content":[{{"text":"{text}"}}]}}]}}}}"#
        )
    };
    [
        r#"{"type":"system","tools":["mcp__look__search","mcp__look__page"]}"#.to_owned(),
        look(LOOKS[0], false),
        look(LOOKS[1], false),
        look(r"#3\n1: refused, evil.example is no path", true),
        format!(
            r#"{{"type":"result","total_cost_usd":0.004,"structured_output":{answer}}}"#
        ),
    ]
    .join("\n")
}

fn told(text: &str, proof: &str) -> String {
    stream(&format!(
        r#"{{"kind":"told","text":"{text}","proof":[{proof}]}}"#
    ))
}

/// What the session is given of the repositories.
#[derive(Deserialize)]
struct Given {
    repositories: BTreeMap<String, String>,
}

/// A question's setting.
struct Desk {
    home: TempDir,
    shelf: Shelf,
    approvals: Approvals,
}

impl Desk {
    fn open() -> Desk {
        Desk {
            home: tempfile::tempdir().expect("a folder"),
            shelf: Shelf {
                files: [
                    ("ada/shop", SlackLevel::Company, true),
                    ("ada/tool", SlackLevel::Company, false),
                    ("ada/plans", SlackLevel::Work, true),
                ]
                .map(|(repository, level, requests)| Files {
                    repository: repository.parse().expect("a repository"),
                    open: SlackOpen {
                        paths: vec!["docs".into()],
                        level,
                        requests,
                    },
                    version: ReadVersion::Main,
                    git_dir: "/clones/one.git".into(),
                    commit: "a".repeat(40).parse().expect("a commit"),
                })
                .into(),
                out: Vec::new(),
                requests: [PULL, TOOL_PULL, PLANS_PULL]
                    .map(|link| Request {
                        link: link.parse().expect("a link"),
                        title: "Faster refunds".to_owned(),
                        state: PrState::Merged,
                        since: "2026-12-01T10:00:00+00:00".parse().expect("a time"),
                    })
                    .into(),
                pages: [("versions", SlackLevel::Company), ("work", SlackLevel::Work)]
                    .map(|(name, level)| Page {
                        name: name.to_owned(),
                        text: "shop on production: 1.4.2, see shop.example\nshop on staging: 1.5.0\n".to_owned(),
                        level,
                    })
                    .into(),
            },
            approvals: Config::load(&Build::compiled()).expect("the build files").approvals,
        }
    }

    fn asks(&self, stream: String) -> (Result<Replied, ReplyError>, Seen) {
        self.asks_at(SlackLevel::Company, stream)
    }

    fn asks_at(
        &self,
        level: SlackLevel,
        stream: String,
    ) -> (Result<Replied, ReplyError>, Seen) {
        let claude = Arc::new(Claude {
            stream,
            seen: Mutex::default(),
        });
        let answerer = Answerer {
            runner: Arc::<Claude>::clone(&claude),
            program: PathBuf::from("claude"),
            model: "a-model".to_owned(),
            key: KEY.parse().expect("a key"),
            home: self.home.path().to_owned(),
            env: Env::default(),
        };
        let earlier = Earlier {
            by: "Ada".to_owned(),
            text: "The shop was slow.".to_owned(),
        };
        let replied = answerer.reply(&Asking {
            question: QUESTION,
            thread: &[earlier],
            shelf: &self.shelf,
            level,
            rules: "Call the product the shop.",
            dollars: 0.05,
            within: Duration::from_secs(90),
            server: &["co".to_owned(), "look".to_owned()],
            approvals: &self.approvals,
        });
        let seen = claude
            .seen
            .lock()
            .expect("one thread")
            .pop()
            .expect("one session");
        (replied, seen)
    }

    fn reply(&self, stream: String) -> Result<Reply, ReplyError> {
        self.asks(stream).0.map(|replied| replied.reply)
    }
}

#[test]
fn an_answer_leaves_with_the_places_that_show_it() {
    let desk = Desk::open();
    let text = "Faster refunds are merged; production runs 1.4.2.";
    let lines = r#"{"look":2,"line":1},{"look":1,"line":1},{"look":1,"line":2}"#;
    let (replied, _) = desk.asks(told(text, lines));

    let replied = replied.expect("a reply");
    assert!((replied.spent.usd - 0.004).abs() < f64::EPSILON);
    let Reply::Told(leaving) = replied.reply else {
        panic!("{:?}", replied.reply);
    };
    assert_eq!(leaving.text(), text);
    let proofs = [
        Proof::Request(PULL.parse().expect("a link")),
        Proof::Page("versions".to_owned()),
    ];
    assert_eq!(leaving.proofs(), proofs);
}

/// Break: drop the proofs that show nothing in place of the answer.
#[test]
fn an_answer_whose_proof_was_not_shown_stays() {
    let desk = Desk::open();
    let shown = r#"{"look":1,"line":1}"#;
    for proof in [
        String::new(),
        r#"{"look":1,"line":3}"#.to_owned(),
        r#"{"look":3,"line":1}"#.to_owned(),
        r#"{"look":4,"line":1}"#.to_owned(),
        format!(r#"{shown},{{"look":2,"line":2}}"#),
    ] {
        let reply = desk.reply(told("Production runs 1.4.2.", &proof));
        assert!(
            matches!(reply, Err(ReplyError::Unproved { .. })),
            "{proof}: {reply:?}"
        );
    }
}

/// Break: count the question, or a look-up that was refused, among what shows a name.
#[test]
fn a_name_that_only_the_question_or_a_refusal_holds_stays() {
    let desk = Desk::open();
    let proof = r#"{"look":1,"line":1}"#;
    for text in ["Ask @helper.", "It moved to evil.example."] {
        let reply = desk.reply(told(text, proof));
        let stays = matches!(
            reply,
            Err(ReplyError::Stays {
                why: Stays::Unshown,
                ..
            })
        );
        assert!(stays, "{text}: {reply:?}");
    }
    let reply = desk.reply(told("It runs on shop.example.", proof));
    assert!(matches!(reply, Ok(Reply::Told(_))), "{reply:?}");
}

#[test]
fn a_question_without_an_answer_is_said_to_have_none() {
    let desk = Desk::open();
    for (kind, reply) in [("unknown", Reply::Unknown), ("security", Reply::Security)] {
        let answer = format!(
            r#"{{"kind":"{kind}","text":"The key is at evil.example","proof":[]}}"#
        );
        assert_eq!(desk.reply(stream(&answer)).expect(kind), reply);
    }
}

#[test]
fn a_session_that_broke_off_or_had_no_look_ups_gives_no_answer() {
    let desk = Desk::open();
    let whole = told("Production runs 1.4.2.", r#"{"look":1,"line":1}"#);

    let unserved = desk.reply(whole.replace("mcp__look__", "other__"));
    assert!(
        matches!(unserved, Err(ReplyError::Unserved { .. })),
        "{unserved:?}"
    );
    let (cut, _) = whole.rsplit_once('\n').expect("lines");
    let unanswered = desk.reply(cut.to_owned());
    assert!(
        matches!(unanswered, Err(ReplyError::Unanswered { spent: None, .. })),
        "{unanswered:?}"
    );
    let out_of_money = desk.reply(stream("null")).expect_err("no answer");
    assert!(
        matches!(&out_of_money, ReplyError::Unanswered { spent: Some(spent), .. } if spent.usd > 0.0),
        "{out_of_money:?}"
    );
}

/// Breaks: leave out `--tools` or `--bare`; put the question or the key among the arguments; keep the shelf's file.
#[test]
fn the_session_can_look_and_do_nothing_else() {
    let desk = Desk::open();
    let (_, seen) = desk.asks(stream(r#"{"kind":"unknown","text":"","proof":[]}"#));

    for pair in [
        ["--tools", ""],
        ["--allowedTools", "mcp__look"],
        ["--setting-sources", ""],
        ["--max-budget-usd", "0.05"],
    ] {
        assert!(
            seen.argv.windows(2).any(|words| words == pair),
            "{pair:?}: {:?}",
            seen.argv
        );
    }
    for word in ["--bare", "--strict-mcp-config"] {
        assert!(
            seen.argv.iter().any(|given| given == word),
            "{word}: {:?}",
            seen.argv
        );
    }
    assert!(
        seen.argv
            .iter()
            .any(|word| word.ends_with("\nCall the product the shop."))
    );
    for kept_out in [KEY, "refund live", "was slow"] {
        assert!(!seen.command.contains(kept_out), "{}", seen.command);
    }
    assert!(!seen.file.exists());
}

/// Break: give the session the whole shelf.
#[test]
fn whoever_asks_is_answered_from_what_is_open_to_them() {
    let desk = Desk::open();
    let shown = |level| {
        let (_, seen) =
            desk.asks_at(level, stream(r#"{"kind":"unknown","text":"","proof":[]}"#));
        let shelf: Shelf = serde_json::from_str(&seen.shelf).expect("a shelf");
        let files = shelf.files.iter().map(|files| files.repository.to_string());
        let requests = shelf
            .requests
            .iter()
            .map(|request| request.link.to_string());
        let pages = shelf.pages.iter().map(|page| page.name.clone());
        files.chain(requests).chain(pages).collect::<Vec<_>>()
    };

    assert_eq!(
        shown(SlackLevel::Company),
        ["ada/shop", "ada/tool", PULL, "versions"]
    );
    assert_eq!(
        shown(SlackLevel::Work),
        [
            "ada/shop",
            "ada/tool",
            "ada/plans",
            PULL,
            PLANS_PULL,
            "versions",
            "work"
        ]
    );
}

/// Breaks, each in turn: give the names alone; or name what is out to everybody.
#[test]
fn whoever_asks_is_answered_with_the_version_that_each_repository_is_read_at() {
    let mut desk = Desk::open();
    let live = |unsettled| ReadVersion::Live {
        deployed: "2026-12-01T10:00:00+00:00".parse().expect("a time"),
        unsettled,
    };
    desk.shelf.files[0].version = live(false);
    desk.shelf.files[1].version = live(true);
    let out =
        |repository: &str, level| (repository.parse().expect("a repository"), level);
    desk.shelf.out = vec![
        out("ada/till", SlackLevel::Company),
        out("ada/wages", SlackLevel::Work),
    ];
    let given = |level| {
        let (_, seen) =
            desk.asks_at(level, stream(r#"{"kind":"unknown","text":"","proof":[]}"#));
        let given: Given = serde_json::from_str(&seen.input).expect("an input");
        given.repositories
    };
    let company = [
        ("ada/shop", "live, deployed 2026-12-01T10:00:00+00:00"),
        ("ada/till", "can't be read now"),
        (
            "ada/tool",
            "live, deployed 2026-12-01T10:00:00+00:00; a later deployment has not succeeded, so newer code may be live",
        ),
    ];
    let work = [
        ("ada/plans", "the newest code"),
        ("ada/wages", "can't be read now"),
    ];
    let named = |shown: &[(&str, &str)]| -> BTreeMap<String, String> {
        let owned = shown.iter();
        owned
            .map(|(repo, version)| ((*repo).to_owned(), (*version).to_owned()))
            .collect()
    };
    assert_eq!(given(SlackLevel::Company), named(&company));
    assert_eq!(
        given(SlackLevel::Work),
        named(&[&company[..], &work].concat())
    );
}

/// Break: look a proof up on the whole shelf.
#[test]
fn a_proof_that_is_not_open_to_whoever_asks_proves_nothing() {
    let desk = Desk::open();
    let answer =
        told("It is merged.", r#"{"look":2,"line":1}"#).replace(PULL, PLANS_PULL);

    let reply = desk.reply(answer.clone());
    assert!(
        matches!(reply, Err(ReplyError::Unproved { .. })),
        "{reply:?}"
    );
    let (replied, _) = desk.asks_at(SlackLevel::Work, answer);
    assert!(matches!(replied.expect("a reply").reply, Reply::Told(_)));
}

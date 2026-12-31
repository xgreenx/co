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
    FileBytes,
    FileContent,
    Files,
    GivenFile,
    LeftOut,
    OwnSites,
    Page,
    Payer,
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
    files: Vec<Listed>,
}

/// A file in the list that the session is given.
#[derive(Debug, PartialEq, Eq, Deserialize)]
struct Listed {
    file: u32,
    name: String,
    came_with: String,
    state: String,
}

/// The one line that the session reads.
#[derive(Deserialize)]
struct Line {
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: Vec<Block>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    Image { source: Source },
    Document { source: Source },
    Text { text: String },
}

#[derive(Deserialize)]
struct Source {
    media_type: String,
    data: FileBytes,
}

impl Seen {
    /// What stands before the question, and the question.
    fn given(&self) -> (Vec<Block>, Given) {
        let (line, rest) = self.input.split_once('\n').expect("a line");
        assert_eq!(rest, "");
        let line: Line = serde_json::from_str(line).expect("a message");
        let mut blocks = line.message.content;
        let Some(Block::Text { text }) = blocks.pop() else {
            panic!("the question stands last")
        };
        let given = serde_json::from_str(&text).expect("an input");
        (blocks, given)
    }
}

/// A question's setting.
struct Desk {
    home: TempDir,
    shelf: Shelf,
    files: Vec<GivenFile>,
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
            files: Vec::new(),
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
            payer: Payer::Key {
                key: KEY.parse().expect("a key"),
                home: self.home.path().to_owned(),
                curl: PathBuf::from("curl"),
            },
            folder: self.home.path().to_owned(),
            env: Env::default(),
        };
        let earlier = Earlier {
            by: "Ada".to_owned(),
            text: "The shop was slow.".to_owned(),
        };
        let replied = answerer.reply(&Asking {
            question: QUESTION,
            thread: &[earlier],
            files: &self.files,
            shelf: &self.shelf,
            level,
            rules: "Call the product the shop.",
            dollars: 0.05,
            within: Duration::from_secs(90),
            server: &["co".to_owned(), "look".to_owned()],
            sites: &OwnSites::default(),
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

/// The file `number` with this in it.
fn file(number: u32, name: &str, content: FileContent) -> GivenFile {
    GivenFile {
        number,
        name: name.to_owned().into(),
        earlier: false,
        in_mail: false,
        content,
    }
}

/// Breaks: put the files behind the question; write a name or a text without its `@` escaped, and claude opens the file
/// it names.
#[test]
fn a_session_reads_the_files_before_the_question_that_lists_them() {
    let mut desk = Desk::open();
    let read = |bytes: &[u8]| FileContent::Read(bytes.to_vec().into());
    desk.files = vec![
        file(1, "@/etc/hosts", read(b"\x89PNG\r\n\x1a\n")),
        file(2, "plan", read(b"%PDF-1.7")),
        file(3, "log", read(b"@/etc/passwd failed")),
        file(4, "film", FileContent::Left(LeftOut::Kind)),
    ];
    desk.files[2].earlier = true;
    let (_, seen) = desk.asks(stream(r#"{"kind":"unknown","text":"","proof":[]}"#));
    assert!(!seen.input.contains('@'), "{}", seen.input);
    let formats = ["--input-format", "stream-json"];
    assert!(seen.argv.windows(2).any(|words| words == formats));

    let (blocks, given) = seen.given();
    let [
        Block::Image { source: picture },
        Block::Document { source: pdf },
        Block::Text { text },
    ] = &blocks[..]
    else {
        panic!("{}", seen.input)
    };
    assert_eq!(picture.media_type, "image/png");
    assert_eq!(picture.data.as_ref(), b"\x89PNG\r\n\x1a\n");
    assert_eq!(pdf.media_type, "application/pdf");
    assert!(text.contains(r"\u0040/etc/passwd failed"), "{text}");
    let listed = |file, name: &str, came_with: &str, state: &str| Listed {
        file,
        name: name.to_owned(),
        came_with: came_with.to_owned(),
        state: state.to_owned(),
    };
    let kind = "not read: it is no picture, PDF or plain text";
    assert_eq!(
        given.files,
        [
            listed(1, "@/etc/hosts", "the question", "a picture"),
            listed(2, "plan", "the question", "a PDF"),
            listed(3, "log", "the thread", "a text"),
            listed(4, "film", "the question", kind),
        ]
    );
}

/// Breaks: hand a long log over whole, and an answer costs more than it may; or cut its end off, where it says what
/// failed; or give each of several logs as much as one has.
#[test]
fn a_long_log_is_given_by_its_beginning_and_its_end() {
    let mut desk = Desk::open();
    let log = format!("begun\n{}é failed", "still running é\n".repeat(20_000));
    let read = || FileContent::Read(log.clone().into_bytes().into());
    /// A text as the session is given it.
    #[derive(Deserialize)]
    struct Shown {
        text: String,
    }
    let answer = r#"{"kind":"unknown","text":"","proof":[]}"#;
    for (count, most) in [(1, 41_000), (2, 20_520)] {
        desk.files = (1..=count).map(|n| file(n, "log", read())).collect();
        let (_, seen) = desk.asks(stream(answer));
        let (blocks, given) = seen.given();
        let state = "a text, of which you have the beginning and the end alone";
        assert!(given.files.iter().all(|file| file.state == state));
        assert_eq!(blocks.len(), given.files.len());
        for block in &blocks {
            let Block::Text { text } = block else {
                panic!("{}", seen.input)
            };
            let Shown { text } = serde_json::from_str(text).expect("a text");
            assert!(text.len() < most, "{}", text.len());
            assert!(!text.contains(char::REPLACEMENT_CHARACTER));
            for part in ["begun", "bytes are left out here", "é failed"] {
                assert!(text.contains(part), "{part}");
            }
        }
    }
}

/// Breaks: take a file that nobody read for a proof; or let a name that stands in a picture alone leave.
#[test]
fn a_file_shows_what_stands_in_it_and_no_name() {
    let mut desk = Desk::open();
    desk.files = vec![
        file(1, "a", FileContent::Read(b"It broke.".to_vec().into())),
        file(2, "b", FileContent::Left(LeftOut::Large)),
    ];
    let reply = desk.reply(told("Your log says that it broke.", r#"{"file":1}"#));
    let Ok(Reply::Told(leaving)) = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(leaving.proofs(), []);
    for unread in [r#"{"file":2}"#, r#"{"file":3}"#, r#"{"file":1},{"file":2}"#] {
        let reply = desk.reply(told("It broke.", unread));
        assert!(
            matches!(reply, Err(ReplyError::Unproved { .. })),
            "{unread}: {reply:?}"
        );
    }
    for named in ["Go to evil.example.", "Ask @helper."] {
        let reply = desk.reply(told(named, r#"{"file":1}"#));
        let stays = matches!(
            reply,
            Err(ReplyError::Stays {
                why: Stays::Unshown,
                ..
            })
        );
        assert!(stays, "{named}: {reply:?}");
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

/// Break: take the session's word for it that a file was not read, and a question that the team can answer reaches nobody.
#[test]
fn a_question_needs_a_file_only_where_that_was_left_out() {
    let mut desk = Desk::open();
    desk.files = vec![
        file(1, "a", FileContent::Read(b"It broke.".to_vec().into())),
        file(2, "b", FileContent::Left(LeftOut::Heavy)),
    ];
    for (proof, reply) in [
        (r#"{"file":2}"#, Reply::Unread),
        (r#"{"file":1}"#, Reply::Unknown),
        (r#"{"file":1},{"file":2}"#, Reply::Unknown),
        (r#"{"file":3}"#, Reply::Unknown),
        (r#"{"look":1,"line":1}"#, Reply::Unknown),
        ("", Reply::Unknown),
    ] {
        let answer = format!(r#"{{"kind":"unread","text":"","proof":[{proof}]}}"#);
        assert_eq!(desk.reply(stream(&answer)).expect(proof), reply, "{proof}");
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
    desk.shelf.files[0].version = ReadVersion::Live;
    let out =
        |repository: &str, level| (repository.parse().expect("a repository"), level);
    desk.shelf.out = vec![
        out("ada/till", SlackLevel::Company),
        out("ada/wages", SlackLevel::Work),
    ];
    let given = |level| {
        let (_, seen) =
            desk.asks_at(level, stream(r#"{"kind":"unknown","text":"","proof":[]}"#));
        seen.given().1.repositories
    };
    let company = [
        ("ada/shop", "live"),
        ("ada/till", "can't be read now"),
        ("ada/tool", "the newest code"),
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

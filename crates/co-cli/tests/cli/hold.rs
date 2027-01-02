//! `co staff hold` and `co staff lift` on the command line: the owner's words checked against what a person typed into the
//! manager's own conversation, the staff log's line that the ringer and the daemon read, and the daemon asked to tell
//! the members. `co staff hire`, `co staff fire` and `co staff persona` write the same log.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::Path,
    process::ExitCode,
    sync::{
        Arc,
        Mutex,
    },
};

use clap::Parser;
use co_cli::{
    Context,
    cmd::{
        daemon::hearing::StoreHearing,
        msg::ring::Company,
        staff::StaffArgs,
    },
};
use co_core::{
    At,
    Build,
    Env,
    Home,
    SessionRecord,
    StaffLimits,
    SystemClock,
    Way,
    WordId,
    company::OWNER,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::{
    member_name,
    tasks::{
        AT,
        Stopped,
        TaskFolder,
    },
    transcript::StopMark,
};
use co_messages::{
    envelope::{
        HeldRoute,
        MessageId,
        Recipient,
        SentTo,
        Told,
    },
    members::KeptStaff,
    msg::asleep::HandsRoute,
    queue::{
        Item,
        OpenRoute,
    },
    word::{
        NotSaid,
        Said,
        ShowRoute,
        Word,
    },
};
use co_staff::card::{
    Card,
    Hears,
    Pinned,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Began,
        Change,
        Directory,
        FOLDER,
        InHand,
        Laid,
        Lent,
        Roster,
    },
    settings::Settings,
    store::{
        Store,
        StoreError,
    },
};
use co_watch::ring::Staff as _;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde_json::value::RawValue;
use tempfile::TempDir;

use crate::{
    member::Member,
    ran::{
        Ran,
        short_home,
    },
    ring::unstored,
    stand_in::{
        Answer,
        StandIn,
    },
};

/// The manager's Claude conversation.
const CLAUDE: &str = "5e6f7a8b-9c0d-4e1f-8a2b-3c4d5e6f7a8b";
/// The developer's Claude conversation.
const DEV_CLAUDE: &str = "6f7a8b9c-0d1e-4f2a-8b3c-4d5e6f7a8b9c";

/// co-fixtures' staffed task, whose manager is `local_manager`, a home short enough for a socket, and the routes the
/// stand-in daemon was asked.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        folder.staffed();
        let home = short_home();
        Case {
            folder,
            home,
            asked: Arc::default(),
        }
    }

    /// A stand-in daemon at the store's socket that answers `msg.held` with `told` and an empty queue, and records each
    /// route asked.
    fn daemon(&self, told: Option<Told>) {
        self.daemon_of(told, Vec::new());
    }

    /// As [`Case::daemon`], with `words` in the daemon's own log of the owner's words.
    fn daemon_of(&self, told: Option<Told>, words: Vec<Said>) {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        let asked = Arc::clone(&self.asked);
        stand_in.serve(move |request: Request<Box<RawValue>>| {
            let answer = match request.route.as_str() {
                OpenRoute::NAME => Answer::of(&Vec::<Item>::new()),
                ShowRoute::NAME => {
                    let id: WordId =
                        serde_json::from_str(request.ask.get()).expect("a word's number");
                    match words.iter().find(|said| said.id == id) {
                        Some(said) => Answer::of(said),
                        None => Answer::refused(&NotSaid::NoWord(id).to_string()),
                    }
                }
                HandsRoute::NAME => Answer::of(&BTreeMap::<String, InHand>::new()),
                _ => Answer::of(&told),
            };
            asked.lock().expect("the routes").push(request.route);
            answer
        });
    }

    /// The routes the stand-in daemon was asked.
    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("the routes").clone()
    }

    /// The manager's conversation, in which a person typed each of `typed`, `(uuid, ISO time, words)`, and its record.
    fn conversation(&self, typed: &[(&str, &str, &str)]) {
        let home = self.home.path();
        let sessions = home.join(".claude/sessions");
        fs::create_dir_all(&sessions).expect("the records' folder");
        let record = SessionRecord {
            session_id: Some(CLAUDE.to_owned()),
            host_session_id: Some("local_manager".to_owned()),
            updated_at: Some(1),
            ..SessionRecord::default()
        };
        let record = serde_json::to_vec(&record).expect("a record");
        fs::write(sessions.join("1.json"), record).expect("a record");
        let project = home.join(".claude/projects/-mgr");
        fs::create_dir_all(&project).expect("a project");
        let lines: String = typed
            .iter()
            .map(|(uuid, at, words)| {
                format!(
                    r#"{{"type":"user","uuid":"{uuid}","timestamp":"{at}","isSidechain":false,"origin":{{"kind":"human"}},"message":{{"role":"user","content":"{words}"}}}}"#
                ) + "\n"
            })
            .collect();
        fs::write(project.join(format!("{CLAUDE}.jsonl")), lines).expect("a transcript");
    }

    /// `co <args>` run by the member `local_<key>`, `input` on its standard input.
    fn co(&self, key: &str, args: &[&str], input: &str) -> Ran {
        Member {
            home: self.home.path(),
            store: self.folder.root(),
            session: &format!("local_{key}"),
        }
        .co(CLAUDE, args, input)
    }

    /// `local_developer` hired onto the staff as `dev-9`.
    fn hire(&self) {
        self.hire_as("local_developer", "dev-9");
    }

    /// The developer `name` hired onto the staff with `session`.
    fn hire_as(&self, session: &str, name: &str) {
        let hired = Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse::<At>().expect("a moment"),
            session: session.to_owned(),
            name: name.to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        };
        self.staff(&hired);
    }

    /// `change` in the staff log.
    fn staff(&self, change: &Change) {
        let line = change.line().expect("a roster line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("the staff log");
    }

    /// The developer's conversation, cut `ago` by a person's stop: the marker Claude Code writes when a turn is cut.
    fn stop(&self, ago: SignedDuration) {
        let home = self.home.path();
        let record = SessionRecord {
            session_id: Some(DEV_CLAUDE.to_owned()),
            host_session_id: Some("local_developer".to_owned()),
            updated_at: Some(1),
            ..SessionRecord::default()
        };
        let record = serde_json::to_vec(&record).expect("a record");
        fs::create_dir_all(home.join(".claude/sessions")).expect("the records' folder");
        fs::write(home.join(".claude/sessions/2.json"), record).expect("a record");
        let project = home.join(".claude/projects/-dev");
        fs::create_dir_all(&project).expect("a project");
        let mark = StopMark::at(Timestamp::now() - ago);
        fs::write(
            project.join(format!("{DEV_CLAUDE}.jsonl")),
            format!("{mark}\n"),
        )
        .expect("a transcript");
    }

    /// The hearing the daemon's waits use, over this case's home and store.
    fn hearing(&self) -> StoreHearing {
        let store = Arc::new(Store::folder(self.folder.root()));
        StoreHearing::of(
            &Home::at(self.home.path()),
            Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
            Arc::new(SystemClock),
        )
    }

    /// Writes `change` to the staff log.
    fn writes(&self, change: Change) {
        let line = change.line().expect("a roster line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("the line");
    }

    fn roster(&self) -> Roster {
        Roster::of(self.folder.store()).expect("the roster")
    }

    /// The ringer's view of the company: whether it reads the owner's hold, as it does before ending each running wake.
    fn ringer_held(&self) -> Option<bool> {
        let store = Arc::new(Store::folder(self.folder.root()));
        Company {
            store: Arc::clone(store.reading()),
            kept: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
            settings: Settings::of(&Build::compiled()).expect("the settings"),
            conversations: unstored(),
        }
        .read()
        .held()
    }
}

/// A hold on words a person typed into the manager's session stands: the roster holds it, the ringer reads it, and the
/// daemon is asked to tell the members.
#[test]
fn a_hold_from_words_typed_in_the_manager_s_session_stands() {
    let case = Case::new();
    case.daemon(None);
    case.conversation(&[
        (
            "0a1b2c3d-0000-4000-8000-000000000001",
            "2026-12-17T10:30:00.000Z",
            "something else",
        ),
        (
            "0a1b2c3d-0000-4000-8000-000000000002",
            "2026-12-17T10:31:00.000Z",
            "stop all work",
        ),
    ]);
    assert_eq!(case.ringer_held(), Some(false));
    let ran = case.co(
        "manager",
        &["staff", "hold", "--body-file", "-"],
        "stop all work\n",
    );
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    let hold = case.roster().hold.expect("the hold stands");
    assert_eq!(hold.entry, "0a1b2c3d-0000-4000-8000-000000000002");
    assert_eq!(hold.words, "stop all work");
    assert_eq!(ran.out, format!("{hold}\n"));
    assert_eq!(
        case.ringer_held(),
        Some(true),
        "the ringer ends the running wakes on it"
    );
    assert_eq!(case.asked(), [HeldRoute::NAME]);
}

/// `co`'s staff commands alone.
#[derive(Parser)]
struct Line {
    #[command(subcommand)]
    staff: StaffArgs,
}

/// Break: stamp the hold with the machine's time.
#[test]
fn a_hold_is_stamped_by_the_company_s_clock() {
    let case = Case::new();
    case.daemon(None);
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000002",
        "2026-12-17T09:59:00.000Z",
        "stop all work",
    )]);
    let words = case.home.path().join("words");
    fs::write(&words, "stop all work\n").expect("the words");
    let env = Env(BTreeMap::from([
        ("HOME".into(), case.home.path().into()),
        ("CO_STORE".into(), case.folder.root().into()),
        ("CLAUDE_CODE_HOST_SESSION_ID".into(), "local_manager".into()),
        ("CLAUDE_CODE_SESSION_ID".into(), CLAUDE.into()),
    ]));
    let mut context = Context {
        company: co_cli::Company::new(&env, Build::compiled(), Stopped),
        out: &mut Vec::new(),
    };
    let words = words.to_str().expect("a UTF-8 path");
    let line = Line::try_parse_from(["co", "staff", "hold", "--body-file", words])
        .expect("the command");
    assert_eq!(context.run(line.staff), Ok(ExitCode::SUCCESS));
    let hold = case.roster().hold.expect("the hold stands");
    assert_eq!(hold.at, AT.parse().expect("a moment"));
}

/// The hold hears what a person typed into the manager's conversation under the records home: `HOME`'s beside a
/// `CO_STORE` copy, else the user database's, so a `HOME` a command sets on the company's store forges no words.
///
/// Break: hear them under `HOME` whatever `CO_STORE` says, and the words under the command's `HOME` are heard.
#[test]
fn the_typed_words_are_heard_under_the_records_home() {
    let case = Case::new();
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000002",
        "2026-12-17T10:31:00.000Z",
        "stop all work",
    )]);
    let store = Arc::new(Store::folder(case.folder.root()));
    let heard = |vars: &[(&str, &Path)]| -> Vec<String> {
        let env = Env(vars
            .iter()
            .map(|(key, value)| (OsString::from(key), value.as_os_str().to_owned()))
            .collect::<BTreeMap<_, _>>());
        let company = co_cli::Company::new(&env, Build::compiled(), SystemClock);
        let hearing = company.hearing(store.reading()).expect("a hearing");
        let typed = hearing
            .typed("local_manager")
            .expect("the manager's typed words");
        typed.into_iter().map(|prompted| prompted.words).collect()
    };
    let home = case.home.path();
    assert_eq!(
        heard(&[("HOME", home), ("CO_STORE", case.folder.root())]),
        ["stop all work"]
    );
    assert_eq!(heard(&[("HOME", home)]), Vec::<String>::new());
}

/// Words no person typed whole into the manager's session hold nothing, and nothing is told.
#[test]
fn words_not_typed_in_the_session_are_refused() {
    let case = Case::new();
    case.daemon(None);
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000001",
        "2026-12-17T10:31:00.000Z",
        "stop all work now",
    )]);
    let ran = case.co(
        "manager",
        &["staff", "hold", "--body-file", "-"],
        "stop all work",
    );
    assert_eq!(ran.code, Some(1));
    assert!(
        ran.err.contains(
            "no prompt a person typed into your session holds exactly these words"
        ),
        "{}",
        ran.err
    );
    let whole = format!(
        "give the whole of {OWNER}'s message, without what the app put around it"
    );
    assert!(ran.err.contains(&whole), "{}", ran.err);
    assert_eq!(case.roster().hold, None);
}

/// A lift on words typed after the hold clears it, prints what the daemon posted, and the ringer reads no hold.
#[test]
fn a_lift_clears_the_hold() {
    let case = Case::new();
    let told = Told {
        address: "every live member".to_owned(),
        sent: SentTo {
            action: None,
            id: "M-0007".parse::<MessageId>().expect("an id"),
            to: [
                ("local_developer", "dry-developer", true),
                ("local_team-lead", "dry-team-lead", false),
            ]
            .map(|(session, name, rang)| Recipient {
                name: member_name(name),
                session: session.parse().expect("a session"),
                rang,
                due: None,
                deaf: None,
            })
            .to_vec(),
            unopened: Vec::new(),
            passed_over: Vec::new(),
            comes: Vec::new(),
            draft: None,
            question: None,
            line: None,
        },
    };
    case.daemon(Some(told));
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000001",
        "2026-12-17T10:31:00.000Z",
        "stop all work",
    )]);
    let held = case.co(
        "manager",
        &["staff", "hold", "--body-file", "-"],
        "stop all work",
    );
    assert_eq!(held.code, Some(0), "{}", held.err);
    let refused = case.co(
        "manager",
        &["staff", "lift", "--body-file", "-"],
        "stop all work",
    );
    assert_eq!(refused.code, Some(1));
    assert!(
        refused
            .err
            .contains("UTC that lifted no hold holds exactly these words"),
        "{}",
        refused.err
    );
    let after = a_moment_from_now();
    case.conversation(&[
        (
            "0a1b2c3d-0000-4000-8000-000000000001",
            "2026-12-17T10:31:00.000Z",
            "stop all work",
        ),
        ("0a1b2c3d-0000-4000-8000-000000000002", &after, "go on"),
    ]);
    let lifted = case.co("manager", &["staff", "lift", "--body-file", "-"], "go on");
    assert_eq!((lifted.code, lifted.err.as_str()), (Some(0), ""));
    assert_eq!(
        lifted.out,
        "lifted\nsent M-0007 to every live member: dry-developer, dry-team-lead; rang the session of dry-developer\n"
    );
    assert_eq!(case.roster().hold, None);
    assert_eq!(case.ringer_held(), Some(false));
    assert_eq!(
        case.asked(),
        [HeldRoute::NAME, HeldRoute::NAME, HeldRoute::NAME]
    );
}

/// A lift naming a member ends a person's stop of it on words typed after the stop, and tells no one: its session
/// hears nothing until a person messages it in the app.
#[test]
fn a_lift_of_a_member_s_stop_ends_it() {
    let case = Case::new();
    case.daemon(None);
    case.hire();
    let lift = ["staff", "lift", "dev-9", "--body-file", "-"];
    let free = case.co("manager", &lift, "dev-9 go on");
    assert_eq!(
        (free.code, free.err.as_str()),
        (Some(1), "co: no stop of dev-9 stands\n")
    );
    case.stop(SignedDuration::from_secs(120));
    let typed = (Timestamp::now() - SignedDuration::from_secs(60))
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000003",
        &typed,
        "dev-9 go on",
    )]);
    let developer = "local_developer".parse().expect("a session");
    assert!(
        case.hearing().stop_line(&developer).is_some(),
        "the stop stands"
    );
    let ran = case.co("manager", &lift, "dev-9 go on");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert_eq!(
        ran.out,
        "lifted the stop of dev-9: message their sessions in the app, for nothing else starts a turn there\n"
    );
    assert!(case.roster().lifted.contains_key("local_developer"));
    assert_eq!(case.hearing().stop_line(&developer), None);
    assert_eq!(case.asked(), Vec::<String>::new());
}

/// A lift naming a member ends its wait for a prompt of unknown origin after a cut, where no stop of it stands.
#[test]
fn a_lift_ends_a_member_s_wait_for_an_unknown_prompt() {
    let case = Case::new();
    case.daemon(None);
    case.hire();
    case.stop(SignedDuration::from_secs(120));
    let moment = |ago: i64| {
        (Timestamp::now() - SignedDuration::from_secs(ago))
            .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string()
    };
    let (first, second) = (moment(90), moment(30));
    let first = (
        "0a1b2c3d-0000-4000-8000-000000000003",
        &*first,
        "dev-9 go on",
    );
    let second = (
        "0a1b2c3d-0000-4000-8000-000000000004",
        &*second,
        "go on, dev-9",
    );
    case.conversation(&[first]);
    let lift = ["staff", "lift", "dev-9", "--body-file", "-"];
    assert_eq!(case.co("manager", &lift, first.2).code, Some(0));
    let transcript = format!(".claude/projects/-dev/{DEV_CLAUDE}.jsonl");
    let unknown = format!(
        r#"{{"type":"user","uuid":"0a1b2c3d-0000-4000-8000-000000000005","timestamp":"{}","message":{{"content":"go"}}}}"#,
        moment(60)
    );
    let path = case.home.path().join(transcript);
    let cut = fs::read_to_string(&path).expect("the transcript");
    fs::write(&path, format!("{cut}{unknown}\n")).expect("a prompt");
    let developer = "local_developer".parse().expect("a session");
    let since = || case.hearing().stop_began(&developer, "dev-9");
    assert!(since().expect("an answer").is_some(), "it waits");
    case.conversation(&[first, second]);
    let ran = case.co("manager", &lift, second.2);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert_eq!(since().expect("an answer"), None);
}

/// The word `id` from the owner's page, said at `at` with `word`.
fn said(id: &str, at: &str, word: Word) -> Said {
    Said {
        id: id.parse().expect("a word's number"),
        form: "1".repeat(32).parse().expect("a form's number"),
        at: at.parse().expect("a moment"),
        browser: "this Mac, Safari".to_owned(),
        way: Way::Inside,
        sentence: "as the page showed it".to_owned(),
        word: Some(word),
        files: Vec::new(),
    }
}

/// A word from the owner's page holds all work and lifts the hold, looked up in the daemon's log by its number; the
/// manager alone uses one. A number the log lacks, a line to another member and a pressed sentence lift nothing.
/// Breaks: let a developer through, lift on a line to a member, or lift on a sentence the program wrote.
#[test]
fn a_word_from_the_page_holds_and_lifts() {
    let case = Case::new();
    let line = |to: &str| Word::Line {
        to: member_name(to),
        text: "go on".to_owned(),
    };
    let stop = Word::Task {
        text: "stop all work".to_owned(),
    };
    let after = "2099-01-01T00:00:00+00:00";
    let words = vec![
        said("W-0001", "2026-12-17T10:31:00+00:00", line("manager")),
        said("W-0002", "2026-12-17T10:32:00+00:00", stop),
        said("W-0003", after, line("ada")),
        said("W-0004", after, Word::Stop),
        said("W-0005", after, line("manager")),
    ];
    case.daemon_of(None, words);
    let staff = |key: &str, act: &str, word: &str| {
        case.co(key, &["staff", act, "--word", word], "")
    };
    let member = staff("developer", "hold", "W-0002");
    assert_eq!(
        member.err,
        "co: a hold belongs to the manager or the team-lead\n"
    );
    assert_eq!(case.roster().hold, None);
    let held = staff("manager", "hold", "W-0002");
    assert_eq!((held.code, held.err.as_str()), (Some(0), ""));
    let hold = case.roster().hold.expect("a hold");
    assert_eq!(
        (hold.entry.as_str(), hold.words.as_str()),
        ("W-0002", "stop all work")
    );
    for (word, why) in [
        (
            "W-0003",
            "W-0003 is a line to ada: only one to the manager lifts",
        ),
        (
            "W-0004",
            "W-0004 was pressed, not typed: its sentence is the program's",
        ),
        ("W-0001", "a word lifts only what began before it"),
        ("W-0009", "we can't find W-0009 in this Mac's own log"),
    ] {
        let refused = staff("manager", "lift", word);
        assert_eq!(refused.code, Some(1));
        assert!(refused.err.contains(why), "{}", refused.err);
        assert!(case.roster().hold.is_some());
    }
    assert_eq!(
        staff("developer", "lift", "W-0005").err,
        "co: a lift belongs to the manager or the team-lead\n"
    );
    let lifted = staff("manager", "lift", "W-0005");
    assert_eq!((lifted.code, lifted.err.as_str()), (Some(0), ""));
    assert_eq!(case.roster().hold, None);
}

/// A team lead holds all work and lifts the hold on the owner's words, as the manager does. Break: leave the hold to the
/// manager alone, and the lead's hold is refused.
#[test]
fn a_team_lead_holds_and_lifts_on_the_owner_s_words() {
    let case = Case::new();
    let after = "2099-01-01T00:00:00+00:00";
    let words = vec![
        said(
            "W-0001",
            "2026-12-17T10:32:00+00:00",
            Word::Task {
                text: "stop all work".to_owned(),
            },
        ),
        said(
            "W-0002",
            after,
            Word::Line {
                to: member_name("manager"),
                text: "go on".to_owned(),
            },
        ),
    ];
    case.daemon_of(None, words);
    let staff =
        |act: &str, word: &str| case.co("team-lead", &["staff", act, "--word", word], "");
    let held = staff("hold", "W-0001");
    assert_eq!((held.code, held.err.as_str()), (Some(0), ""));
    assert!(case.roster().hold.is_some());
    let lifted = staff("lift", "W-0002");
    assert_eq!((lifted.code, lifted.err.as_str()), (Some(0), ""));
    assert_eq!(case.roster().hold, None);
}

/// Words that hold a credential are refused before anything is written, typed into the session or not: the staff log
/// is pushed to the tasks branch.
#[test]
fn words_that_hold_a_credential_are_refused() {
    let case = Case::new();
    case.daemon(None);
    let words = format!("stop all ghp_{}", "a".repeat(36));
    case.conversation(&[(
        "0a1b2c3d-0000-4000-8000-000000000001",
        "2026-12-17T10:31:00.000Z",
        &words,
    )]);
    let ran = case.co("manager", &["staff", "hold", "--body-file", "-"], &words);
    assert_eq!(
        (ran.code, ran.err.as_str()),
        (
            Some(1),
            "co: the words hold a credential (ghp_aa…); the staff log is pushed to the tasks branch.\n"
        )
    );
    assert_eq!(case.roster().hold, None);
    assert_eq!(case.asked(), Vec::<String>::new());
}

/// A member who manages nothing is refused before any word is read against a conversation.
#[test]
fn a_developer_s_hold_is_refused() {
    let case = Case::new();
    case.daemon(None);
    let ran = case.co(
        "developer",
        &["staff", "hold", "--body-file", "-"],
        "stop all work",
    );
    assert_eq!(
        (ran.code, ran.err.as_str()),
        (
            Some(1),
            "co: a hold belongs to the manager or the team-lead\n"
        )
    );
    assert_eq!(case.roster().hold, None);
    assert_eq!(case.asked(), Vec::<String>::new());
}

/// A hired session is on the staff, with a card and a review seat, until it is fired; then `co staff card` has none for
/// it. Break: write no line at the fire, and the seat stays.
#[test]
fn a_hired_session_has_a_card_and_a_seat_until_it_is_fired() {
    let case = Case::new();
    case.daemon(None);
    let seats = |roster: &Roster| -> Vec<String> {
        let seating = roster.seating(&StaffLimits::default());
        seating
            .sitters
            .into_iter()
            .map(|sitter| sitter.name)
            .collect()
    };
    let hire = [
        "staff",
        "hire",
        "local_fresh-1",
        "reviewer",
        "--name",
        "rev-7",
    ];
    let ran = case.co("manager", &hire, "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert!(
        ran.out.starts_with(
            "hired rev-7, reviewer, session local_fresh-1. In that session, run `"
        ),
        "{}",
        ran.out
    );
    let roster = case.roster();
    let member = roster.by_session("local_fresh-1").expect("on the staff");
    let card = Card::of(member, case.folder.build()).expect("a card");
    let text = card.text(&pinned(), "/opt/co", Hears::Wait);
    assert!(text.contains("rev-7"), "{text}");
    assert_eq!(seats(&roster), ["rev-7"]);

    let ran = case.co("manager", &["staff", "fire", "rev-7"], "");
    assert_eq!(
        (ran.code, ran.out.as_str(), ran.err.as_str()),
        (Some(0), "rev-7 left the staff\n", "")
    );
    assert_eq!(seats(&case.roster()), Vec::<String>::new());
    let ran = case.co("fresh-1", &["staff", "card"], "");
    assert_eq!(
        (ran.code, ran.err.as_str()),
        (
            Some(1),
            "co: this session is not on the staff: its manager puts it there with `co staff hire`\n"
        )
    );
}

/// A member who manages nothing neither hires nor fires, and a manager's session is never hired: a fire would leave the
/// task without its manager. Break: drop the check of the hired session, and the manager joins the staff.
#[test]
fn only_a_manager_hires_and_never_itself() {
    let case = Case::new();
    case.daemon(None);
    let hire = |session| ["staff", "hire", session, "developer", "--name", "dev-7"];
    let refused = |ran: Ran| (ran.code, ran.err);
    assert_eq!(
        refused(case.co("developer", &hire("local_fresh-1"), "")),
        (Some(1), "co: a hire belongs to the manager\n".to_owned())
    );
    assert_eq!(
        refused(case.co("developer", &["staff", "fire", "dev-7"], "")),
        (Some(1), "co: a fire belongs to the manager\n".to_owned())
    );
    assert_eq!(
        refused(case.co("manager", &hire("local_manager"), "")),
        (
            Some(1),
            "co: session local_manager is a manager's: hire another session\n".to_owned()
        )
    );
    assert_eq!(case.roster().members(), []);
}

/// A manager gives a member another persona: the command prints both, and the member's card shows the new one alone.
/// Break: write the text to the log under another name.
#[test]
fn a_member_s_card_shows_the_persona_its_manager_gave_it_last() {
    let case = Case::new();
    case.daemon(None);
    case.hire();
    let give = ["staff", "persona", "dev-9", "--body-file", "-"];
    let ran = case.co("manager", &give, "You test first.\n");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert_eq!(
        ran.out,
        "dev-9's persona was:\nnone\n\nIt is now, and dev-9 reads it at its next start:\nYou test first.\n"
    );
    let ran = case.co("manager", &give, "You measure first.\n");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert_eq!(
        ran.out,
        "dev-9's persona was:\nYou test first.\n\nIt is now, and dev-9 reads it at its next start:\nYou measure first.\n"
    );
    let roster = case.roster();
    let member = roster.by_session("local_developer").expect("on the staff");
    let card = Card::of(member, case.folder.build()).expect("a card");
    let text = card.text(&pinned(), "/opt/co", Hears::Wait);
    assert!(text.contains("You measure first."), "{text}");
    assert!(!text.contains("You test first."), "{text}");
}

/// Break: drop one of the checks, and the persona changes.
#[test]
fn a_persona_that_may_not_stand_is_refused() {
    let case = Case::new();
    case.daemon(None);
    case.hire();
    let secret = format!("You sign in with ghp_{}", "a".repeat(36));
    for (who, name, text, why) in [
        (
            "developer",
            "dev-9",
            "You test first.",
            "a persona belongs to the manager",
        ),
        (
            "manager",
            "dev-8",
            "You test first.",
            "no member \"dev-8\" on the staff: `co staff list` names them",
        ),
        ("manager", "dev-9", " \n", "the persona is empty"),
        (
            "manager",
            "dev-9",
            secret.as_str(),
            "the persona holds a credential (ghp_aa…); the staff log is pushed to the tasks branch.",
        ),
    ] {
        let ran = case.co(who, &["staff", "persona", name, "--body-file", "-"], text);
        assert_eq!((ran.code, ran.err), (Some(1), format!("co: {why}\n")));
    }
    let roster = case.roster();
    assert_eq!(roster.member("dev-9").expect("on the staff").persona, "");
}

/// Break: write nothing at the end of a rest, and the member rests for ever; or keep it over the member's next hire.
#[test]
fn a_member_rests_from_the_command_until_its_end_or_its_next_hire() {
    let case = Case::new();
    case.daemon(None);
    case.hire();
    let rest = ["staff", "rest", "dev-9", "--because", "its plan is used up"];
    let ran = case.co("manager", &rest, "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    let roster = case.roster();
    let told = roster.rest_of("dev-9").expect("a rest").to_string();
    assert!(told.starts_with("at rest since "), "{told}");
    assert!(told.ends_with(" (its plan is used up)"), "{told}");
    let ran = case.co("manager", &["staff", "rest", "dev-9", "--end"], "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert_eq!(case.roster().rest_of("dev-9"), None);
    case.co("manager", &rest, "");
    case.hire();
    assert_eq!(case.roster().rest_of("dev-9"), None);
}

/// Break: keep a member at rest while the daemon does not tell its rows; or say nothing of the word that it did not get.
#[test]
fn a_rest_ends_also_where_the_daemon_does_not_tell_the_rows() {
    let case = Case::new();
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(
        |request: Request<Box<RawValue>>| match request.route.as_str() {
            OpenRoute::NAME => Answer::of(&Vec::<Item>::new()),
            route => Answer::refused(route),
        },
    );
    case.hire();
    let rest = case
        .roster()
        .put_to_rest(
            "dev-9",
            "local_manager",
            "a test",
            (Timestamp::now(), &StaffLimits::default()),
        )
        .expect("a rest");
    case.staff(&rest);
    let ran = case.co("manager", &["staff", "rest", "dev-9", "--end"], "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    let untold = "dev-9 was not told that its rest is over: ";
    assert!(ran.out.contains(untold), "{}", ran.out);
    assert_eq!(case.roster().rest_of("dev-9"), None);
}

/// The sample's `small` has a place for one developer. Breaks: write at a dry run; or print and write nothing.
#[test]
fn a_size_puts_the_members_beyond_it_to_rest_and_a_larger_one_brings_them_back() {
    let case = Case::new();
    case.daemon(None);
    case.hire();
    case.hire_as("local_other", "dev-8");
    let size = |args: &[&str]| {
        let args = [&["staff", "size"], args].concat();
        case.co("manager", &args, "")
    };
    let resting = || {
        let roster = case.roster();
        ["dev-8", "dev-9"].map(|name| roster.rest_of(name).is_some())
    };
    let listed = size(&[]);
    assert_eq!((listed.code, listed.err.as_str()), (Some(0), ""));
    assert!(
        listed.out.contains("full: each other role all\n"),
        "{}",
        listed.out
    );
    let dry = size(&["small", "--keep", "dev-9", "--dry-run"]);
    assert_eq!((dry.code, dry.err.as_str()), (Some(0), ""));
    assert!(dry.out.contains("rest now: dev-8\n"), "{}", dry.out);
    assert_eq!(resting(), [false, false]);
    let small = size(&["small", "--keep", "dev-9"]);
    assert_eq!((small.code, small.out), (Some(0), dry.out));
    assert_eq!(resting(), [true, false]);
    let again = size(&["small", "--keep", "dev-9"]);
    assert_eq!((again.code, again.err.as_str()), (Some(0), ""));
    assert_eq!(size(&["full"]).code, Some(0));
    assert_eq!(resting(), [false, false]);
    let refused = case.co("developer", &["staff", "size", "small"], "");
    let why = "co: the company's size belongs to the manager or the team-lead\n";
    assert_eq!((refused.code, refused.err.as_str()), (Some(1), why));
}

/// Break: drop one of the checks, and the staff log gets a line.
#[test]
fn a_rest_that_may_not_stand_is_refused() {
    let case = Case::new();
    case.daemon(None);
    case.hire();
    let secret = format!("ghp_{}", "a".repeat(36));
    for (who, args, why) in [
        (
            "developer",
            ["dev-9", "--because", "a test"].as_slice(),
            "a member's rest belongs to the manager or the team-lead",
        ),
        (
            "manager",
            &["dev-8", "--because", "a test"],
            "no member \"dev-8\" on the staff: `co staff list` names them",
        ),
        (
            "manager",
            &["dev-9", "--because", " "],
            "--because: say why the member rests",
        ),
        (
            "manager",
            &["dev-9", "--because", &secret],
            "the words hold a credential (ghp_aa…); the staff log is pushed to the tasks branch.",
        ),
        ("manager", &["dev-9", "--end"], "dev-9 is not at rest"),
    ] {
        let args = [&["staff", "rest"], args].concat();
        let ran = case.co(who, &args, "");
        assert_eq!((ran.code, ran.err), (Some(1), format!("co: {why}\n")));
    }
    assert_eq!(case.roster().rest_of("dev-9"), None);
}

/// Break: let every member say it, or write a line that the roster doesn't read.
#[test]
fn only_a_manager_says_how_the_builds_go() {
    let case = Case::new();
    case.daemon(None);
    let ran = case.co("developer", &["staff", "quiet", "off"], "");
    assert_eq!(
        (ran.code, ran.err.as_str()),
        (Some(1), "co: how the builds go belongs to the manager\n")
    );
    let ran = case.co("manager", &["staff", "quiet", "on"], "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert_eq!(ran.out, "this machine builds one thing at a time, slowly\n");
    let ran = case.co("manager", &["staff", "quiet", "off"], "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    let said: Vec<bool> = case
        .roster()
        .quiet
        .iter()
        .map(|quieted| quieted.on)
        .collect();
    assert_eq!(said, [true, false]);
}

/// A name that another session has in an open task is not given away: its messages would go to the member. The session
/// itself keeps its name at its hire. Break: hire without a look at the tasks.
#[test]
fn a_hire_takes_no_name_from_a_task_s_member() {
    let case = Case::new();
    case.daemon(None);
    let hire = |session| {
        [
            "staff",
            "hire",
            session,
            "developer",
            "--name",
            "dry-architect",
        ]
    };
    let named = || {
        let directory = Directory::load(case.folder.store()).expect("the members");
        directory.resolve("dry-architect").expect("one member")
    };
    let ran = case.co("manager", &hire("local_fresh-1"), "");
    assert_eq!(
        (ran.code, ran.err.as_str()),
        (
            Some(1),
            "co: dry-architect is session local_architect in an open task, whose messages the member would get: give \
             another name\n"
        )
    );
    assert_eq!(named(), ["local_architect"]);
    let ran = case.co("manager", &hire("local_architect"), "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert_eq!(named(), ["local_architect"]);
}

/// A second from now, as a transcript writes a prompt's time: a prompt typed after a hold made now.
fn a_moment_from_now() -> String {
    let later = Timestamp::now() + SignedDuration::from_secs(1);
    later.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Words typed in a lead's own chat may be meant for its own work: a lead lifts the stop of all on a word from the page
/// alone, as the page refuses a line to one member. Break: let a lead lift on typed words, and a "go on" about its own
/// work ends everybody's stop.
#[test]
fn words_typed_to_one_lead_do_not_end_the_hold_of_all_work() {
    let case = Case::new();
    let after = a_moment_from_now();
    let words = vec![
        said(
            "W-0001",
            "2026-12-17T10:32:00+00:00",
            Word::Task {
                text: "stop all work".to_owned(),
            },
        ),
        said(
            "W-0002",
            "2099-01-01T00:00:00+00:00",
            Word::Line {
                to: member_name("dry-team-lead"),
                text: "go on".to_owned(),
            },
        ),
    ];
    case.daemon_of(None, words);
    let held = case.co("manager", &["staff", "hold", "--word", "W-0001"], "");
    assert_eq!((held.code, held.err.as_str()), (Some(0), ""));
    let page = case.co("team-lead", &["staff", "lift", "--word", "W-0002"], "");
    assert_eq!(page.code, Some(1), "a line to one lead: {}", page.out);
    case.conversation(&[("0a1b2c3d-0000-4000-8000-000000000002", &after, "go on")]);
    let record = case.home.path().join(".claude/sessions/1.json");
    let lead = fs::read_to_string(&record)
        .unwrap_or_else(|e| panic!("{e}"))
        .replace("local_manager", "local_team-lead");
    fs::write(&record, lead).unwrap_or_else(|e| panic!("{e}"));
    let chat = case.co("team-lead", &["staff", "lift", "--body-file", "-"], "go on");
    assert_eq!(chat.code, Some(1), "{}", chat.out);
    assert!(
        case.roster().hold.is_some(),
        "typed to one lead: {}",
        chat.err
    );
}

/// Breaks: ask for the owner's whole message; or take a decision that another replaced.
#[test]
fn a_decision_on_words_typed_after_the_hold_lets_a_row_go_on() {
    let case = Case::new();
    case.daemon(None);
    case.conversation(&[
        (
            "0a1b2c3d-0000-4000-8000-000000000001",
            "2026-12-17T10:30:00.000Z",
            "stop all but the first",
        ),
        (
            "0a1b2c3d-0000-4000-8000-000000000002",
            "2099-01-01T00:00:00.000Z",
            "7: the lamp goes on. And buy milk.",
        ),
    ]);
    let root = case.folder.root();
    let rows = "| task | owner | state |\n|---|---|---|\n| First | dev-1 | open |\n| Lamp | dev-1 | open |\n";
    fs::write(root.join("T-0001/plan.md"), rows).expect("a plan");
    let decision = |id: &str, replaces: &str| {
        format!(
            r#"{{"v":1,"kind":"added","id":"{id}","at":"2099-01-01T00:01:00+00:00","said":"2099-01-01T00:00Z","words":"the lamp goes on","settles":"The lamp goes on.","task":"T-0001","source":".tasks/T-0001/intake.md:1"{replaces}}}"#
        ) + "\n"
    };
    fs::create_dir_all(root.join("decisions")).expect("the decisions' folder");
    let log = decision("P-0001", "") + &decision("P-0002", r#","supersedes":"P-0001""#);
    fs::write(root.join("decisions/events.jsonl"), log).expect("the decisions");

    let hold = [
        "staff",
        "hold",
        "--body-file",
        "-",
        "--except",
        "T-0001/First",
    ];
    assert_eq!(
        case.co("manager", &hold, "stop all but the first").code,
        Some(0)
    );
    let lets = |id: &str| {
        case.co(
            "manager",
            &["staff", "let", "T-0001/Lamp", "--decision", id],
            "",
        )
    };
    assert_eq!(lets("P-0001").code, Some(1));
    let ran = lets("P-0002");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    let hold = case.roster().hold.expect("the hold stands");
    assert!(!hold.holds("T-0001", "Lamp") && !hold.holds("T-0001", "First"));
}

/// The words of a stop of all but one row.
const STOP: &str = "stop all but the first";

/// A decision as a line of the ledger tells it.
struct Ruled<'r> {
    said: &'r str,
    at: &'r str,
    words: &'r str,
}

impl Case {
    /// The manager's conversation with [`STOP`] and then `typed`, a plan with two rows, and a daemon that has `words`.
    fn stopped(typed: &[(&str, &str, &str)], words: Vec<Said>) -> Case {
        let case = Case::new();
        case.daemon_of(None, words);
        let stop = (
            "0a1b2c3d-0000-4000-8000-000000000001",
            "2026-12-17T10:30:00.000Z",
            STOP,
        );
        let every: Vec<_> = [stop].into_iter().chain(typed.iter().copied()).collect();
        case.conversation(&every);
        let rows = "| task | owner | state |\n|---|---|---|\n| First | dev-1 | open |\n| Lamp | dev-1 | open |\n";
        fs::write(case.folder.root().join("T-0001/plan.md"), rows).expect("a plan");
        case
    }

    /// [`Case::stopped`], with `ruled` as the ledger's one decision.
    fn ruled(typed: &[(&str, &str, &str)], ruled: &Ruled<'_>) -> Case {
        let case = Case::stopped(typed, Vec::new());
        fs::create_dir_all(case.folder.root().join("decisions"))
            .expect("the decisions' folder");
        let Ruled { said, at, words } = ruled;
        let line = format!(
            r#"{{"v":1,"kind":"added","id":"P-0001","at":"{at}","said":"{said}","words":"{words}","settles":"the lamp goes on","task":"T-0001","source":"chat:20261217","supersedes":"","reach":{{"level":"company","ends":"replaced"}}}}"#
        ) + "\n";
        fs::write(case.folder.root().join("decisions/events.jsonl"), line)
            .expect("the decisions");
        case
    }

    /// The stop is written down now, long after its words.
    fn stops(&self) {
        let hold = [
            "staff",
            "hold",
            "--body-file",
            "-",
            "--except",
            "T-0001/First",
        ];
        assert_eq!(self.co("manager", &hold, STOP).code, Some(0));
    }

    fn lets(&self) -> Ran {
        self.co(
            "manager",
            &["staff", "let", "T-0001/Lamp", "--decision", "P-0001"],
            "",
        )
    }
}

/// Words that came into a running turn, as Claude Code writes them, between the stop's words and its line.
/// Break: count from when the stop was written down.
#[test]
fn a_row_goes_on_by_a_decision_said_after_the_stop() {
    let ruled = Ruled {
        said: "2026-12-17T10:35Z",
        at: "2026-12-17T10:36:00+00:00",
        words: "the lamp goes on",
    };
    let case = Case::ruled(&[], &ruled);
    let log = case
        .home
        .path()
        .join(format!(".claude/projects/-mgr/{CLAUDE}.jsonl"));
    let queued = r#"{"type":"attachment","uuid":"0a1b2c3d-0000-4000-8000-000000000002","timestamp":"2026-12-17T10:35:21.482Z","isSidechain":false,"attachment":{"type":"queued_command","prompt":[{"type":"text","text":"7: the lamp goes on. And buy milk."},{"type":"text","text":"<system-reminder>a note of the app</system-reminder>"}],"source_uuid":"0a1b2c3d-0000-4000-8000-000000000003","commandMode":"prompt","origin":{"kind":"human"},"timestamp":"2026-12-17T10:35:20.100Z","humanTurn":true}}"#;
    let typed = fs::read_to_string(&log).expect("the conversation");
    fs::write(&log, format!("{typed}{queued}\n")).expect("the conversation");
    case.stops();

    let ran = case.lets();

    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    let hold = case.roster().hold.expect("the hold stands");
    assert!(!hold.holds("T-0001", "Lamp"));
}

/// Break: read no prompts for a word from the page, and the stop counts from its line.
#[test]
fn a_row_goes_on_by_a_word_from_the_page_said_after_the_stop() {
    let word = Word::Line {
        to: member_name("manager"),
        text: "the lamp goes on".to_owned(),
    };
    let case =
        Case::stopped(&[], vec![said("W-0001", "2026-12-17T10:35:00+00:00", word)]);
    case.stops();

    let ran = case.co(
        "manager",
        &["staff", "let", "T-0001/Lamp", "--word", "W-0001"],
        "",
    );

    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
}

/// Break: take the newest prompt that holds the decision's words, whenever the decision was said.
#[test]
fn no_row_goes_on_by_a_decision_said_before_the_stop() {
    let ruled = Ruled {
        said: "2026-12-17T10:20Z",
        at: "2026-12-17T10:21:00+00:00",
        words: "go on",
    };
    let before = (
        "0a1b2c3d-0000-4000-8000-000000000002",
        "2026-12-17T10:20:10.000Z",
        "go on",
    );
    let later = (
        "0a1b2c3d-0000-4000-8000-000000000003",
        "2099-01-01T00:00:00.000Z",
        "go on with the other house",
    );
    let case = Case::ruled(&[before, later], &ruled);
    case.stops();

    let ran = case.lets();

    assert_eq!(ran.code, Some(1), "{}", ran.out);
}

/// Break: ask only whether another decision replaced it.
#[test]
fn no_row_goes_on_by_a_decision_that_has_ended() {
    let ruled = Ruled {
        said: "2099-01-01T00:00Z",
        at: "2099-01-01T00:01:00+00:00",
        words: "the lamp goes on",
    };
    let typed = (
        "0a1b2c3d-0000-4000-8000-000000000002",
        "2099-01-01T00:00:00.000Z",
        "the lamp goes on",
    );
    let case = Case::ruled(&[typed], &ruled);
    case.stops();
    let path = case.folder.root().join("decisions/events.jsonl");
    let ended = r#"{"v":1,"kind":"ended","id":"P-0001","why":"the lamp is sold","by":"manager","at":"2099-01-01T00:02:00+00:00"}"#;
    let log = fs::read_to_string(&path).expect("the decisions");
    fs::write(&path, format!("{log}{ended}\n")).expect("the decisions");

    let ran = case.lets();

    assert_eq!(ran.code, Some(1), "{}", ran.out);
    assert!(ran.err.contains("the lamp is sold"), "{}", ran.err);
}

/// A role card at a commit that the checkout doesn't serve yet.
fn pinned() -> Pinned {
    Pinned {
        pin: "0123456789abcdef0123456789abcdef01234567".to_owned(),
        file: None,
    }
}

/// Breaks: hold a chat by a stop that was given to another one in the conversation which it goes on in now; or let a stop go
/// that a person gave since.
#[test]
fn a_stop_from_before_the_conversation_came_to_the_chat_holds_it_no_more() {
    let case = Case::new();
    case.hire();
    let ago = |seconds| SignedDuration::from_secs(seconds);
    let laid = |since: SignedDuration| {
        case.writes(Change::Laid(Laid {
            at: (Timestamp::now() - since).into(),
            session: "local_developer".to_owned(),
            folder: None,
            anew: false,
            began: None,
        }));
    };
    let developer = "local_developer".parse().expect("a session");
    case.stop(ago(120));
    laid(ago(180));
    assert!(case.hearing().stop_line(&developer).is_some());
    laid(ago(60));
    assert_eq!(case.hearing().stop_line(&developer), None);
}

/// Breaks: hold the chat that has a lent conversation by a stop that was given to who ran that before.
#[test]
fn a_stop_in_a_lent_conversation_holds_no_chat_that_has_it() {
    let case = Case::new();
    case.hire();
    let developer = "local_developer".parse().expect("a session");
    case.stop(SignedDuration::from_secs(120));
    case.writes(Change::Lent(Lent {
        at: (Timestamp::now() - SignedDuration::from_secs(60)).into(),
        session: "local_developer".to_owned(),
        folder: "/dev".to_owned(),
        actions: vec!["developer/work/T-0001/Menu".parse().expect("a row")],
    }));
    assert_eq!(case.hearing().stop_line(&developer), None);
}

/// The word that a loan is over is written once more where the message about it did not go out. Break: let that end a stop that a
/// person gave to the chat since it has its own conversation back.
#[test]
fn a_second_word_that_a_loan_is_over_ends_no_stop() {
    let case = Case::new();
    case.hire();
    let lent = |ago, actions: &[&str]| {
        case.writes(Change::Lent(Lent {
            at: (Timestamp::now() - SignedDuration::from_secs(ago)).into(),
            session: "local_developer".to_owned(),
            folder: "/dev".to_owned(),
            actions: actions
                .iter()
                .map(|one| one.parse().expect("a row"))
                .collect(),
        }));
    };
    let developer = "local_developer".parse().expect("a session");
    lent(180, &["developer/work/T-0001/Menu"]);
    lent(120, &[]);
    case.stop(SignedDuration::from_secs(60));
    assert!(case.hearing().stop_line(&developer).is_some(), "it stands");
    lent(0, &[]);
    assert!(
        case.hearing().stop_line(&developer).is_some(),
        "it stands still"
    );
}

/// Breaks: end a person's stop by a line that a member writes of its conversation, whatever moment that names; or by the first
/// line of a conversation that ran before.
#[test]
fn a_line_of_a_member_on_its_conversation_ends_no_stop() {
    for (began, empty) in [
        (SignedDuration::from_hours(24), true),
        (SignedDuration::from_secs(-60), false),
    ] {
        let case = Case::new();
        case.hire();
        let developer = "local_developer".parse().expect("a session");
        case.stop(SignedDuration::from_secs(120));
        case.writes(Change::Began(Began {
            at: (Timestamp::now() + began).into(),
            session: "local_developer".to_owned(),
            conversation: DEV_CLAUDE.to_owned(),
            empty,
        }));
        assert!(case.hearing().stop_line(&developer).is_some(), "{began}");
        // Stopped again, after the line was written.
        case.stop(SignedDuration::from_secs(30));
        assert!(case.hearing().stop_line(&developer).is_some(), "{began}");
    }
}

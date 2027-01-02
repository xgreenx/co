//! `co finish`: a row that ends, what it asks and what it frees.

use super::*;
use co_store::roster::{
    Answers,
    Began,
    Holds,
};
use std::io;

/// An output that lets nobody write `log` any more once something is printed.
struct Shuts(PathBuf);

impl Write for Shuts {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        fs::set_permissions(&self.0, Permissions::from_mode(0o444))?;
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Output for Shuts {}

/// Breaks: ask its owner by name, in whatever work their chat is at by then; offer them the free rows; or tell nobody.
#[test]
fn a_row_that_another_ends_is_told_to_the_lead_alone() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-ring", "developer");
    case.plan(
        "| task | owner | points | state |\n|---|---|---|---|\n| C. ring | free (developer) | 1 | open |\n| A. lock | dev-ring \
         | 1 | open |\n",
    );
    post.mail("team-lead");
    let ran = case.finished("manager", "A");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let mail = post.mail("team-lead");
    let start = format!("dev-ring's {} row A done.", case.task);
    let ended = mail.iter().filter(|(_, text)| text.starts_with(&start));
    let ended: Vec<_> = ended.collect();
    let [(Kind::Notice, text)] = ended[..] else {
        panic!("{mail:?}");
    };
    assert!(!text.contains("co take"), "{text}");
    assert_eq!(post.mail("dev-ring"), []);
}

/// The conversation of a chat whose member is put to rest.
const CHAT: &str = "7d0c1f9e-5b2a-4c3d-8e4f-a1b2c3d4e5f6";

/// A `cat` that a chat runs in its background, ended when dropped.
struct Behind(Child);

impl Behind {
    /// One that the chat of `local_<key>`, whose process is this one, began with the line `command`.
    fn of(case: &Case, key: &str, command: &str) -> Behind {
        let own = Pid::own();
        let shown = own.read().expect("this process");
        let record = SessionRecord {
            pid: Some(own.0),
            proc_start: Some(shown.start().started),
            session_id: Some(CHAT.to_owned()),
            host_session_id: Some(format!("local_{key}")),
            ..SessionRecord::default()
        };
        let sessions = Home::at(case.home.path()).claude_sessions();
        fs::create_dir_all(&sessions).expect("the records' folder");
        let record = serde_json::to_vec(&record).expect("a record");
        fs::write(sessions.join("1.json"), record).expect("the record");
        let cat = Command::new("cat").stdin(Stdio::piped()).spawn();
        let behind = Behind(cat.expect("a command"));
        let folder = format!(".cache/co/long-run/{CHAT}");
        let folder = case.home.path().join(folder);
        fs::create_dir_all(&folder).expect("the commands' folder");
        let start = Timestamp::now();
        let kept = format!(
            r#"{{"command":"{command}","folder":"/w","start":"{start}","task":"b1"}}"#
        );
        fs::write(folder.join("toolu_1"), kept).expect("the command");
        behind
    }
}

impl Drop for Behind {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Case {
    /// The chat of the member `key` runs [`CHAT`], begun for questions on a subject that is called as they are.
    fn begins(&self, key: &str) {
        let (at, session) = (At::from(Timestamp::UNIX_EPOCH), format!("local_{key}"));
        self.staff(Change::Began(Began {
            at,
            session: session.clone(),
            conversation: CHAT.to_owned(),
            empty: true,
        }));
        self.staff(Change::Holds(Holds {
            at,
            conversation: CHAT.to_owned(),
            session,
            actions: vec![
                format!("developer/research/{}/{key}", self.task)
                    .parse()
                    .expect("an action"),
            ],
            begun: true,
            given: Vec::new(),
        }));
    }

    /// The chat of the member `key` runs `conversation` and answers the questions at the research told, beside a row.
    fn answers_beside(&self, key: &str, conversation: &str) -> String {
        let (at, session) = (At::from(Timestamp::UNIX_EPOCH), format!("local_{key}"));
        let research = format!("developer/research/{}/Fees", self.task);
        let asked: Action = research.parse().expect("an action");
        let row = format!("developer/work/{}/Gone", self.task);
        self.staff(Change::Began(Began {
            at,
            session: session.clone(),
            conversation: conversation.to_owned(),
            empty: true,
        }));
        self.staff(Change::Holds(Holds {
            at,
            session: session.clone(),
            conversation: conversation.to_owned(),
            actions: vec![row.parse().expect("an action"), asked.clone()],
            begun: false,
            given: Vec::new(),
        }));
        self.staff(Change::Answers(Answers {
            at,
            session,
            conversation: conversation.to_owned(),
            researches: vec![asked],
        }));
        research
    }
}

/// Breaks: say nothing of what the chat runs; wake a member whose chat runs nothing; ask one at rest, which reads it once the
/// rest ended; or print a credential that a command holds.
#[test]
fn a_member_about_to_rest_is_asked_to_end_what_its_chat_runs() {
    let case = Case::new();
    let post = case.daemon();
    for key in ["dev-ring", "dev-bell"] {
        case.hire(key, "developer");
    }
    let rests = |key: &str| {
        let args = ["staff", "rest", key, "--because", "a test"];
        let ran = case.co("manager", &args, "");
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
        (
            ran.out,
            post.mail(&format!("developer/research/{}/{key}", case.task)),
        )
    };
    let command = "cd /w && sleep 900; make count";
    let running = Behind::of(&case, "dev-ring", command);
    case.begins("dev-ring");
    let (out, mail) = rests("dev-bell");
    assert!(
        !out.contains("background") && mail.is_empty(),
        "{out} {mail:?}"
    );
    let (out, mail) = rests("dev-ring");
    let named = "- `sleep 900; make count`, since ";
    assert!(
        out.contains(named) && out.contains("asked to end them first"),
        "{out}"
    );
    let [(Kind::Ask(AnsweredBy::Words), text)] = mail.as_slice() else {
        panic!("{mail:?}");
    };
    assert!(
        text.contains(named)
            && text.contains("task_id `b1`")
            && text.contains("no open request or owed answer of yours needs")
            && text.contains("start no other"),
        "{text}"
    );
    let (_, mail) = rests("dev-ring");
    assert!(mail.is_empty(), "it rests already: {mail:?}");
    drop(running);

    let secret = format!("ghp_{}", "a".repeat(36));
    let ended = case.co("manager", &["staff", "rest", "dev-bell", "--end"], "");
    assert_eq!(ended.code, Some(0), "{}", ended.err);
    let _running = Behind::of(&case, "dev-bell", &format!("TOKEN={secret} make count"));
    let (out, _) = rests("dev-bell");
    assert!(
        out.contains("- `one that holds a credential`, since "),
        "{out}"
    );
    assert!(!out.contains(&secret), "{out}");
}

/// Break: look only for what the conversation was begun for, and nobody asks a member that answers a question beside its row.
#[test]
fn a_member_that_answers_beside_its_work_is_asked_at_the_question() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-ring", "developer");
    let _running = Behind::of(&case, "dev-ring", "make count");
    case.begins("dev-ring");
    let research = case.answers_beside("dev-ring", CHAT);
    let args = ["staff", "rest", "dev-ring", "--because", "a test"];
    let ran = case.co("manager", &args, "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(ran.out.contains("asked to end them first"), "{}", ran.out);
    assert_eq!(post.mail(&research).len(), 1);
}

/// Breaks: refuse a rest over a command's file that does not read, or say nothing of it; or read one that a hook never put in its
/// place.
#[test]
fn a_member_whose_commands_do_not_read_rests_all_the_same() {
    let case = Case::new();
    let post = case.daemon();
    let folder = case.home.path().join(format!(".cache/co/long-run/{CHAT}"));
    for (key, file, told) in [
        (
            "dev-ring",
            "toolu_2",
            "what the chat of dev-ring runs in its background is not known",
        ),
        ("dev-bell", ".tmp2", "- `make count`, since "),
    ] {
        case.hire(key, "developer");
        let _running = Behind::of(&case, key, "make count");
        case.begins(key);
        fs::write(folder.join(file), "{").expect("a file cut short");
        let args = ["staff", "rest", key, "--because", "a test"];
        let ran = case.co("manager", &args, "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        assert!(ran.out.contains(told), "{}", ran.out);
        let asked = post.mail(&format!("developer/research/{}/{key}", case.task));
        assert_eq!(asked.is_empty(), file == "toolu_2", "{asked:?}");
        fs::remove_file(folder.join(file)).expect("the file");
    }
}

/// Breaks: say nothing of the rows that nobody goes on with while their member rests; or end the rest without a word to the
/// member, and its chat stands at the row until somebody asks.
#[test]
fn a_rest_names_the_rows_that_wait_with_the_member() {
    let case = Case::new();
    let post = case.daemon();
    for key in ["dev-ring", "dev-bell"] {
        case.hire(key, "developer");
    }
    let hand = InHand {
        rows: vec!["T-0001/Menu".parse().expect("a row")],
        ..InHand::default()
    };
    post.1.lock().expect("the queue").hands =
        BTreeMap::from([("local_dev-ring".to_owned(), hand)]);
    let args = ["staff", "rest", "dev-ring", "--because", "a test"];
    let ran = case.co("manager", &args, "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    let waits = "T-0001/Menu waits until the rest of dev-ring ends";
    assert!(ran.out.contains(waits), "{}", ran.out);
    let ran = case.co("manager", &["staff", "rest", "dev-ring", "--end"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(!ran.out.contains("waits"), "{}", ran.out);
    assert!(ran.out.contains("dev-ring was told"), "{}", ran.out);
    let mail = post.mail("developer/work/T-0001/Menu");
    let [(Kind::Prompt, text)] = mail.as_slice() else {
        panic!("{mail:?}");
    };
    assert!(text.contains("these rows go on: T-0001/Menu."), "{text}");

    case.co(
        "manager",
        &["staff", "size", "small", "--keep", "dev-bell"],
        "",
    );
    let ran = case.co("manager", &["staff", "size", "full"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let mail = post.mail("developer/work/T-0001/Menu");
    assert_eq!(mail.len(), 1, "{mail:?}: {}", ran.out);
}

/// Break: write the rest first, and the ask is of a time at which the member already sleeps, so that nothing wakes it for it.
#[test]
fn no_rest_begins_before_the_ask_to_end_its_commands_went_out() {
    let case = Case::new();
    let _post = case.post(None, Some("the mailroom is shut"));
    for key in ["dev-ring", "dev-bell"] {
        case.hire(key, "developer");
    }
    let _running = Behind::of(&case, "dev-ring", "make count");
    case.begins("dev-ring");
    for args in [
        &["staff", "rest", "dev-ring", "--because", "a test"][..],
        &["staff", "size", "small", "--keep", "dev-bell"],
    ] {
        let ran = case.co("manager", args, "");
        assert_eq!(ran.code, Some(1), "{args:?}: {}", ran.out);
        let roster = Roster::of(case.folder.store()).expect("the roster");
        assert_eq!(roster.rest_of("dev-ring"), None, "{args:?}: {}", ran.err);
    }
}

/// Break: end the messages with the failure, and nobody hears that the row ended.
#[test]
fn a_record_that_cannot_be_written_keeps_nothing_from_the_lead() {
    let desk = Desk::answering(None);
    let case = &desk.case;
    case.hire("dev-ring", "developer");
    case.plan(
        "| task | owner | points | state |\n|---|---|---|---|\n| C. ring | free (developer) | 1 | open |\n| A. lock | dev-ring \
         | 1 | open |\n",
    );
    desk.sent.mail("team-lead");
    let log = case.folder.root().join(&case.task).join("events.jsonl");
    let args = [&["finish", case.task.as_str(), "A"][..], &LEFT].concat();
    desk.runs_into(&mut Shuts(log), "manager", &args)
        .expect("the row ended");
    assert!(
        !case.file("events.jsonl").contains(r#""kind":"last-rows""#),
        "the record is not written"
    );
    let heard = desk.sent.mail("team-lead");
    let [(Kind::Notice, text)] = heard.as_slice() else {
        panic!("{heard:?}");
    };
    assert!(text.contains(" row A done."), "{text}");
}

/// Breaks: leave the learned question to a plan that somebody writes, and a member that ends its row is asked nothing; run
/// a second end as the first; take a message that no log holds as a proof; keep the next piece from the member that ended
/// its row.
#[test]
fn a_finish_ends_the_row_says_what_starts_and_asks_what_the_member_learned() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan(
        "| task | owner | after | points | state |\n|---|---|---|---|---|\n| A. the docs | dev-9 | | 1 | open |\n\
         | B. the page | dry-peer | A | 2 | open |\n",
    );
    post.mail("dev-9");
    let task = &case.task;
    let bare = case.co("dev-9", &["finish", task, "A"], "");
    assert_eq!(bare.code, Some(1));
    assert!(
        bare.err.contains("nothing shows what row A of"),
        "{}",
        bare.err
    );
    let report = case.saved("report.md", "what was found\n");
    let ran = case.co(
        "dev-9",
        &["finish", task, "A", "--result", &report, "--part", "1=done"],
        "",
    );
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let said = format!(
        "{task}: row A is done. It leaves {report}.\nThese can start now, and whose they are hears so: {task} B.\n"
    );
    assert!(ran.out.starts_with(&said), "{}", ran.out);
    let plan = case.file("plan.md");
    assert!(
        plan.contains("| A. the docs | dev-9 | | 1 | done |"),
        "{plan}"
    );
    assert!(ran.out.contains("Did you learn"), "{}", ran.out);
    assert!(ran.out.ends_with(&format!("{PIECE}\n")), "{}", ran.out);
    let again = case.co(
        "dev-9",
        &["finish", task, "A", "--result", &report, "--part", "1=done"],
        "",
    );
    assert!(
        again
            .out
            .starts_with("row A was over already: done, since "),
        "{}",
        again.out
    );
    assert!(!again.out.contains("Did you learn"), "{}", again.out);
    let dropped = case.co("dev-9", &["finish", task, "B", "--drop"], "");
    assert_eq!(
        dropped.code,
        Some(2),
        "a row is given up for a reason: {}",
        dropped.err
    );
}

/// Breaks: count another member's runs, those of another row, those that ended before the take, one that nobody waits for, or
/// one that picks tests by name; or leave the queue out, and a row whose tests ended red five times ends without a word. Count
/// a time in which two runs waited twice, or another's waits.
#[test]
fn a_finish_asks_about_the_red_runs_of_its_row_and_counts_what_its_runs_waited() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    case.plan("| task | owner | state |\n|---|---|---|\n| A. the oven | free (developer) | open |\n");
    let task = &case.task;
    let took = case.co("dev-9", &["take", task, "A"], "");
    assert_eq!(took.code, Some(0), "{}", took.err);
    let runs = Home::at(case.home.path()).work().join("runs");
    fs::create_dir_all(&runs).expect("the queue");
    let now = Timestamp::now();
    let red = |id: u64, owner: &str, row: &str, words: &str, added: Timestamp| {
        // One that said nothing for too long failed as well.
        let end = match id {
            2 => r#"{"silent":"PT30M"}"#,
            3 => r#"{"over":"PT1H"}"#,
            _ => r#"{"failed":101}"#,
        };
        // Nobody waits for one that gets its words in turn.
        let turn = match id {
            23 => format!(
                r#""in_turn":{{"tree":"{}","option":"--word","first":"0","words":["1"]}},"#,
                "a".repeat(40)
            ),
            _ => String::new(),
        };
        let words: Vec<String> =
            words.split(' ').map(|word| format!("{word:?}")).collect();
        let at = |minutes| At::from(added + SignedDuration::from_mins(minutes));
        let (words, started, ended) = (words.join(","), at(4), at(7));
        let entry = format!(
            r#"{{"v":1,"id":{id},"owner":"{owner}","task":"{task}","row":"{row}","clone":"/clone","folder":"",
                {turn}"command":[{words}],"lane":"main","alone":false,"added":"{}","started":"{started}","ended":"{ended}",
                "end":{end}}}"#,
            at(0)
        );
        fs::write(runs.join(format!("{id}.json")), entry).expect("a file");
    };
    red(
        1,
        "dev-9",
        "A",
        "cargo test",
        now - SignedDuration::from_hours(9),
    );
    for id in 2..=5 {
        red(
            id,
            "dev-9",
            "A",
            "cargo test",
            now + SignedDuration::from_mins(1),
        );
    }
    for id in 10..=15 {
        red(
            id,
            "dev-9",
            "A",
            "cargo test bakes",
            now + SignedDuration::from_mins(1),
        );
    }
    red(
        20,
        "dev-8",
        "A",
        "cargo test",
        now + SignedDuration::from_mins(30),
    );
    red(
        21,
        "dev-9",
        "B",
        "cargo test",
        now + SignedDuration::from_mins(30),
    );
    let report = case.saved("report.md", "what was found\n");
    let end = ["finish", task, "A", "--result", &report, "--part", "1=done"];
    red(
        22,
        "dev-9",
        "A",
        "cargo test",
        now + SignedDuration::from_mins(3),
    );
    red(
        23,
        "dev-9",
        "A",
        "cargo test",
        now + SignedDuration::from_mins(20),
    );
    let asked = case.co("dev-9", &end, "");
    assert_eq!(asked.code, Some(1), "{}", asked.out);
    assert!(
        asked
            .err
            .contains("\n1. `cargo test` ended red 5 times: 15 min\n"),
        "{}",
        asked.err
    );
    let ended = case.co(
        "dev-9",
        &[&end[..], &["--met", "1=once the disk was full"]].concat(),
        "",
    );
    assert_eq!(ended.code, Some(0), "{}", ended.err);
    let asks = "\nWhat was bad or slow? co gripe \"<one line>\" --lost 40m\n";
    assert!(ended.out.contains(asks), "{}", ended.out);
    let gripes = case.co("dev-9", &["gripes"], "").out;
    assert_eq!(
        gripes,
        "G-0001: waits in the queue of runs\n  named once by co; 6 min lost\n"
    );
}

/// Breaks: drop the ask from `co finish`, and nobody hears that its row is done; send the writer's to its inbox, and it
/// reads its own write as a message; or tell the lead that a member has no row left.
#[test]
fn a_row_the_lead_ends_is_printed_to_the_lead_and_sent_to_nobody() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-ring", "developer");
    case.hire("team-lead", "team-lead");
    let plan = "| task | owner | state |\n|---|---|---|\n| A. lock | dev-ring | open |\n| B. lead's part | team-lead | \
                open |\n";
    case.plan_as("team-lead", plan);
    post.mail("dev-ring");
    let typed = case.plan_as(
        "team-lead",
        &plan.replace("dev-ring | open", "dev-ring | done"),
    );
    assert_eq!(typed.code, Some(1), "{}", typed.out);
    let command = format!("`co finish {} A`", case.task);
    assert!(typed.err.contains(&command), "{}", typed.err);
    let [other, ran] = ["A", "B"].map(|row| case.finished("team-lead", row));
    assert_eq!(
        (other.code, ran.code),
        (Some(0), Some(0)),
        "{} {}",
        other.err,
        ran.err
    );
    let own = format!("{} row B done. Did you learn", case.task);
    assert!(
        ran.out.lines().any(|line| line.starts_with(&own)),
        "{}",
        ran.out
    );
    let others = format!("dev-ring's {} row A done.", case.task);
    assert!(other.out.contains(&others), "{}", other.out);
    assert_eq!(post.mail("dev-ring"), []);
    assert_eq!(post.waiting(), 0, "{}", ran.out);
    let said = [other.out, ran.out].concat();
    assert!(!said.contains("dev-ring owns"), "{said}");
}

/// While the member rests another one takes on the question that it answers beside its row. Break: go by the question all the
/// same, and the other one reads that the rest is over.
#[test]
fn the_end_of_a_rest_is_told_at_the_row_where_another_answers_the_question() {
    let case = Case::new();
    let post = case.daemon();
    for key in ["dev-bell", "dev-ring"] {
        case.hire(key, "developer");
    }
    let hand = InHand {
        rows: vec!["T-0001/Menu".parse().expect("a row")],
        ..InHand::default()
    };
    post.1.lock().expect("the queue").hands =
        BTreeMap::from([("local_dev-ring".to_owned(), hand)]);
    let research = case.answers_beside("dev-ring", CHAT);
    let rests = |more: &[&str]| {
        let args = [&["staff", "rest", "dev-ring"], more].concat();
        let ran = case.co("manager", &args, "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
    };
    let told = || {
        let row = post.mail("developer/work/T-0001/Menu").len();
        (row, post.mail(&research).len())
    };
    rests(&["--because", "a test"]);
    rests(&["--end"]);
    assert_eq!(told(), (0, 1), "it alone answers there");
    rests(&["--because", "a test"]);
    case.answers_beside("dev-bell", "7d0c1f9e-5b2a-4c3d-8e4f-a1b2c3d4e5f7");
    rests(&["--end"]);
    assert_eq!(told().0, 1, "the other one reads at the question");
}

/// Breaks: refuse the name of a row; record a slip of one word as a sentence; lose a sentence
/// of which no note can be made; or write `nothing` after it.
#[test]
fn a_member_says_what_it_learned_in_a_row() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-ring", "developer");
    case.plan("| task | owner | state |\n|---|---|---|\n| A. lock | dev-ring | open |\n");
    assert_eq!(
        case.co("dev-ring", &["take", &case.task, "A"], "").code,
        Some(0)
    );
    let row = format!("{}/A", case.task);
    for (slip, why) in [("nothin", "neither a note's id"), ("3", "none is 3")] {
        let ran = case.co("dev-ring", &["memory", "learned", &row, slip], "");
        assert_eq!(ran.code, Some(1), "{}", ran.out);
        assert!(ran.err.contains(why), "{}", ran.err);
    }
    // The chat of this case has no transcript, so nothing can be asked about a note.
    let says = ["memory", "learned", &row, "--body-file", "-"];
    let ran = case.co("dev-ring", &says, "The `lock` turns left.\n");
    assert_eq!(ran.code, Some(1), "{}", ran.out);
    assert!(
        ran.err.contains("It is kept, but makes no note yet"),
        "{}",
        ran.err
    );
    let ran = case.co("dev-ring", &["memory", "learned", &row, "nothing"], "");
    let said = format!("{row}: learned nothing\n");
    assert_eq!((ran.code, ran.out), (Some(0), said), "{}", ran.err);
    let log = case.file("events.jsonl");
    assert_eq!(log.matches(r#""kind":"learned""#).count(), 1, "{log}");
    assert!(log.contains(r#""says":"The `lock` turns left.""#), "{log}");
}

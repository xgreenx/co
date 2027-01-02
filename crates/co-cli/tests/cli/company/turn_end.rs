//! The end of a turn: the next piece and the news it names. The hold on a compaction.

use std::slice;

use co_cli::cmd::hook::lines::Lines;
use co_review::fresh::{
    TookRow,
    TookSeat,
};
use co_store::order::Subtask;

use super::*;

/// Breaks: let what a member left with nobody take the place of its next piece, which the turn's second end names to
/// nobody that never had one; name another piece beside a row that the member began.
#[test]
fn a_turn_s_end_names_the_next_piece_behind_a_question_and_not_behind_a_row() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    let ends = |rows: BTreeSet<(String, String)>| {
        post.1.lock().expect("the queue").rest = Some(GivenRest {
            member: "local_dev-9".to_owned(),
            rows,
            line: "What you left".to_owned(),
        });
        let input = r#"{"hook_event_name": "Stop", "stop_hook_active": false}"#;
        let ran = case.co("dev-9", &["hook", "stop"], input);
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
        ran.out
    };
    let both = ends(BTreeSet::new());
    assert!(
        both.contains(&format!("What you left\\n\\n{PIECE}")),
        "{both}"
    );
    let row = ends(BTreeSet::from([(case.task.clone(), "A".to_owned())]));
    assert!(
        row.contains("What you left") && !row.contains(PIECE),
        "{row}"
    );
}

/// Each normal end tells the ringer that a plan answers again: a turn's, and the one after the hook's own block, which the model
/// answered too. Breaks: tell of none, and a session that the usage limit stopped is never rung again; or of the first alone.
#[test]
fn each_normal_end_of_a_turn_is_told() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    let told = |kept_going: bool| {
        let input =
            format!(r#"{{"hook_event_name": "Stop", "stop_hook_active": {kept_going}}}"#);
        let ran = case.co("dev-9", &["hook", "stop"], &input);
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
        post.1.lock().expect("the queue").ended
    };
    assert_eq!((told(false), told(true)), (1, 2));
}

/// Break: ask as one whose turn ended by itself, and a member that takes nothing goes on without end.
#[test]
fn a_turn_that_a_next_piece_kept_going_ends() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    let named = |kept_going: bool| {
        let input =
            format!(r#"{{"hook_event_name": "Stop", "stop_hook_active": {kept_going}}}"#);
        let ran = case.co("dev-9", &["hook", "stop"], &input);
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
        ran.out.contains(PIECE)
    };
    assert_eq!((named(false), named(true)), (true, false));
}

/// Break: name a piece of the member's own in front of it, and somebody else's request goes on waiting.
#[test]
fn a_turn_s_end_names_an_open_review_before_a_piece() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    let review = "A request waits for a review";
    post.1.lock().expect("the queue").review = Some(review.to_owned());
    let input = r#"{"hook_event_name": "Stop", "stop_hook_active": false}"#;
    let ran = case.co("dev-9", &["hook", "stop"], input);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert!(
        ran.out.contains(review) && !ran.out.contains(PIECE),
        "{}",
        ran.out
    );
}

/// Break: leave the news out of the turn's end, and the lead ends it without telling the owner.
#[test]
fn a_turn_s_end_names_the_news_of_the_tasks_its_member_runs() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("team-lead", "team-lead");
    post.1.lock().expect("the queue").news = Some(GivenNews {
        member: "local_team-lead".to_owned(),
        tasks: vec![case.task.clone()],
        line: "News of the tasks you run".to_owned(),
    });
    let input = r#"{"hook_event_name": "Stop", "stop_hook_active": false}"#;
    let ran = case.co("team-lead", &["hook", "stop"], input);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert!(
        ran.out
            .contains(&format!("{PIECE}\\n\\nNews of the tasks you run")),
        "{}",
        ran.out
    );
}

/// Breaks: name the piece whatever the size, or count every role's nine tenths from the window that all start with.
#[test]
fn a_turn_s_end_names_no_piece_once_nine_tenths_of_the_role_s_size_are_full() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    let transcript = case.home.path().join("turn.jsonl");
    let named = |key: &str, role: &str, tokens: u64| {
        let conversation = format!("claude-{key}");
        Lines::of(&Home::at(case.home.path()))
            .renew(&conversation, Some(role))
            .expect("the conversation's role");
        fs::write(
            &transcript,
            format!(
                "{{\"type\":\"assistant\",\"message\":{{\"usage\":{{\"input_tokens\":{tokens}}}}}}}\n"
            ),
        )
        .expect("a transcript");
        let input = format!(
            r#"{{"hook_event_name": "Stop", "session_id": "{conversation}", "transcript_path": {transcript:?}}}"#
        );
        let ran = case.co(key, &["hook", "stop"], &input);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out.contains(PIECE)
    };
    for (key, role, nearly) in [
        ("dev-9", "developer", 360_000),
        ("manager", "manager", 540_000),
    ] {
        assert_eq!(
            (named(key, role, nearly - 1), named(key, role, nearly)),
            (true, false),
            "{role}"
        );
    }
}

/// Breaks: go on with a row, a piece or the news in a chat whose next piece goes on elsewhere, and it is worked on here; hold the
/// turn over a message that the next conversation reads, or take it as read.
#[test]
fn a_turn_ends_where_the_next_piece_goes_on_in_another_conversation() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    let row = |row: &str| Subtask {
        task: case.task.parse().expect("a task"),
        row: row.to_owned(),
    };
    let took = TookRow {
        row: row("B"),
        at: Timestamp::UNIX_EPOCH.into(),
    };
    let seat = TookSeat {
        change: pull(URL).into(),
        at: Timestamp::UNIX_EPOCH.into(),
    };
    let unread = Item::Unread {
        id: "M-0012".parse::<MessageId>().expect("an id"),
        from: member_name("manager"),
        at: "2026-12-17T11:00:00+00:00".parse::<At>().expect("a moment"),
        wake: Wake::Now,
        quiet: false,
        landed: None,
    };
    {
        let mut queue = post.1.lock().expect("the queue");
        queue.rest = Some(GivenRest {
            member: "local_dev-9".to_owned(),
            rows: BTreeSet::from([(case.task.clone(), "B".to_owned())]),
            line: "Go on with it".to_owned(),
        });
        queue.news = Some(GivenNews {
            member: "local_dev-9".to_owned(),
            tasks: vec![case.task.clone()],
            line: "News of the tasks you run".to_owned(),
        });
        queue.review = Some("A request waits for a review".to_owned());
    }
    let ends = |over: Over, open: &[Item], kept_going: bool| {
        let mut queue = post.1.lock().expect("the queue");
        queue.due = Some(over);
        queue.open = open.to_vec();
        drop(queue);
        let input = format!(
            r#"{{"hook_event_name": "Stop", "session_id": "claude-dev-9", "stop_hook_active": {kept_going}}}"#
        );
        let ran = case.co("dev-9", &["hook", "stop"], &input);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    };
    for over in [Over::Took(took), Over::Seat(seat)] {
        for kept_going in [false, true] {
            let said = ends(over.clone(), &[], kept_going);
            assert_eq!(said, "", "{over}, {kept_going}");
        }
        let said = ends(over, slice::from_ref(&unread), false);
        assert_eq!(said, "", "the next conversation reads it");
        let left = post.1.lock().expect("the queue").open.len();
        assert_eq!(left, 1, "it is unread still");
    }
}

/// The review that the chat goes on with answers its own ask, in its own conversation. Breaks: hold the turn over that ask; or let it
/// end over one that another review answers, or while the chat goes on with a row.
#[test]
fn the_ask_of_a_review_holds_no_chat_that_goes_on_with_it() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    let ends = |over: Over, asked: &str| {
        let mut queue = post.1.lock().expect("the queue");
        queue.due = Some(over);
        queue.open = vec![review_ask("M-0011", "developer", asked)];
        drop(queue);
        let input = r#"{"hook_event_name": "Stop", "session_id": "claude-dev-9"}"#;
        let ran = case.co("dev-9", &["hook", "stop"], input);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        !ran.out.contains("M-0011")
    };
    let seat = Over::Seat(TookSeat {
        change: pull(URL).into(),
        at: Timestamp::UNIX_EPOCH.into(),
    });
    let row = Over::Took(TookRow {
        row: Subtask {
            task: case.task.parse().expect("a task"),
            row: "B".to_owned(),
        },
        at: Timestamp::UNIX_EPOCH.into(),
    });
    assert!(ends(seat.clone(), URL));
    assert!(!ends(seat, "https://github.com/acme/shop/pull/8"));
    assert!(!ends(row, URL));
}

/// Breaks: end the turn without a word of the command that keeps the chat from its next piece; tell a member of it that goes on
/// with nothing; tell it again at the end that follows, and the turn never ends; or leave out a subagent, or name a command twice.
#[test]
fn a_turn_s_end_names_once_what_keeps_the_chat_from_its_next_piece() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    let ends = |kept_going: bool| {
        let input = format!(
            r#"{{"hook_event_name": "Stop", "session_id": "claude-dev-9", "stop_hook_active": {kept_going}, "background_tasks": [{{"id": "a1", "type": "subagent", "status": "running", "description": "Read the brakes", "agent_type": "Explore"}}, {{"id": "b1", "type": "shell", "status": "running", "description": "make", "command": "make all"}}]}}"#
        );
        let ran = case.co("dev-9", &["hook", "stop"], &input);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        let names = ran.out.matches("task_id `b1`").count();
        let subagent =
            "- subagent `Read the brakes`: TaskStop with task_id `a1` stops it";
        assert_eq!(names, ran.out.matches(subagent).count(), "{}", ran.out);
        assert!(names < 2, "{}", ran.out);
        names == 1
    };
    post.1.lock().expect("the queue").behind = KeepsChat {
        commands: vec![in_background()],
        rests: false,
    };
    assert!(!ends(false), "it goes on with nothing");
    post.1.lock().expect("the queue").behind.rests = true;
    assert_eq!((ends(false), ends(true)), (true, false), "at rest");
    post.1.lock().expect("the queue").behind.rests = false;
    let seat = TookSeat {
        change: pull(URL).into(),
        at: Timestamp::UNIX_EPOCH.into(),
    };
    post.1.lock().expect("the queue").due = Some(Over::Seat(seat));
    assert_eq!((ends(false), ends(true)), (true, false));
}

/// Break: read the role from the staff alone, and a manager whom only an open task names has the others' size.
#[test]
fn a_manager_whom_only_a_task_names_keeps_its_longer_conversation() {
    let case = Case::new();
    let _post = case.daemon();
    let start = r#"{"hook_event_name": "SessionStart", "source": "resume", "session_id": "claude-manager"}"#;
    let ran = case.co("manager", &["staff", "card", "--hook"], start);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let transcript = case.home.path().join("manager.jsonl");
    fs::write(
        &transcript,
        "{\"type\":\"assistant\",\"message\":{\"usage\":{\"input_tokens\":500000}}}\n",
    )
    .expect("a transcript");
    let input = format!(
        r#"{{"hook_event_name": "PreCompact", "trigger": "auto", "session_id": "claude-manager", "transcript_path": {transcript:?}}}"#
    );
    let ran = case.co("manager", &["hook", "compact"], &input);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""));
    assert!(
        ran.out.contains("is compacted once a call read 600000"),
        "{}",
        ran.out
    );
}

/// Breaks: shorten a conversation of a review where one of work is; hold one of work as long; shorten it where the daemon does not
/// say what it holds; or name no next piece to a member whose review has room for more.
#[test]
fn a_conversation_that_holds_a_review_is_compacted_later() {
    let case = Case::new();
    let transcript = case.home.path().join("dev-9.jsonl");
    case.hire("dev-9", "developer");
    let role =
        Lines::of(&Home::at(case.home.path())).renew("claude-dev-9", Some("developer"));
    role.expect("its role");
    let hook = |event: &str, args: &[&str]| {
        let input = format!(
            r#"{{"hook_event_name": "{event}", "session_id": "claude-dev-9", "transcript_path": {transcript:?}}}"#
        );
        let ran = case.co("dev-9", args, &input);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    };
    let waits = |tokens: u64| {
        let usage = format!(r#"{{"usage":{{"input_tokens":{tokens}}}}}"#);
        let call = format!("{{\"type\":\"assistant\",\"message\":{usage}}}\n");
        fs::write(&transcript, call).expect("a transcript");
        let said = hook("PreCompact", &["hook", "compact"]);
        assert!(
            said.is_empty() || said.contains("compacted once a call read 600000"),
            "{said}"
        );
        !said.is_empty()
    };
    let names_piece = || hook("Stop", &["hook", "stop"]).contains(PIECE);
    assert!(waits(390_000), "no daemon says what it holds");
    let post = case.daemon();
    assert!(!waits(390_000), "it works on a row");
    assert!(!names_piece(), "it is nearly full");
    post.1.lock().expect("the queue").reviews = Some("claude-dev-9".to_owned());
    assert!(!waits(600_000), "it has the size of a review");
    assert!(waits(390_000), "it reviews");
    assert!(names_piece(), "it has room");
}

/// Break: start the marks over at each start, and a chat that comes back to its conversation is told all of it again.
#[test]
fn a_conversation_that_is_resumed_keeps_its_marks_and_a_compacted_one_does_not() {
    let case = Case::new();
    let _post = case.daemon();
    let mark = case.home.path().join(".cache/co/lines/claude-manager/rust");
    for (source, stays) in [("resume", true), ("compact", false)] {
        fs::create_dir_all(mark.parent().expect("a folder")).expect("the marks");
        fs::write(&mark, "").expect("a mark");
        let start = format!(
            r#"{{"hook_event_name": "SessionStart", "source": "{source}", "session_id": "claude-manager"}}"#
        );
        let ran = case.co("manager", &["staff", "card", "--hook"], &start);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        assert_eq!(mark.exists(), stays, "{source}");
    }
}

/// Breaks: hold the turn of a chat with a lent conversation over what its member left, over its next piece, a review or the news;
/// ask it for the summaries of its member; let it end while it has not read what the lent one is asked; or keep it so once the
/// member's own conversation is back.
#[test]
fn a_chat_with_a_lent_conversation_is_held_for_nothing_of_its_member_s() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    let asked = Item::Unread {
        id: "M-0012".parse::<MessageId>().expect("an id"),
        from: member_name("co-watch"),
        at: "2026-12-17T11:00:00+00:00".parse::<At>().expect("a moment"),
        wake: Wake::Now,
        quiet: false,
        landed: None,
    };
    {
        let mut queue = post.1.lock().expect("the queue");
        queue.rest = Some(GivenRest {
            member: "local_dev-9".to_owned(),
            rows: BTreeSet::new(),
            line: "What you left".to_owned(),
        });
        queue.news = Some(GivenNews {
            member: "local_dev-9".to_owned(),
            tasks: vec![case.task.clone()],
            line: "News of the tasks you run".to_owned(),
        });
        queue.review = Some("A request waits for a review".to_owned());
    }
    let ends = |open: &[Item], kept_going: bool| {
        post.1.lock().expect("the queue").open = open.to_vec();
        let input = format!(
            r#"{{"hook_event_name": "Stop", "session_id": "claude-dev-9", "stop_hook_active": {kept_going}}}"#
        );
        let ran = case.co("dev-9", &["hook", "stop"], &input);
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    };
    post.1.lock().expect("the queue").lent = true;
    assert_eq!((ends(&[], false), ends(&[], true)), Default::default());
    let held = ends(slice::from_ref(&asked), false);
    assert!(held.contains("M-0012"), "{held}");
    assert!(!held.contains("What you left"), "{held}");
    post.1.lock().expect("the queue").lent = false;
    let own = ends(&[], false);
    assert!(own.contains("What you left"), "{own}");
}

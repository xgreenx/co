//! A transcript read on from where the last read ended, and a turn's and an agent's span.

use std::{
    fs,
    sync::Arc,
};

use co_store::board::Listed;
use co_usage::{
    Ask,
    Tally,
    Tokens,
    log::{
        Cursor,
        Entry,
        Kind,
        Log as Read,
        PIECE,
    },
    refs::Words,
    turn::{
        ClosedTurn,
        Turn,
    },
};
use jiff::Timestamp;
use serde::Serialize;

use crate::fixture::{
    Company,
    Counts,
    Line,
    Log,
    Reading,
    listed,
    seat,
};

#[test]
fn a_transcript_is_read_on_from_the_last_whole_line() {
    let company = Company::new();
    let transcript = company.transcript("s");
    let rest = [
        Line::assistant("a2", 2, vec![], ""),
        Line::user("T-0002", "12:00"),
        Line::assistant("a3", 4, vec![], ""),
    ];
    let line = serde_json::to_string(&rest[0]).unwrap_or_else(|e| panic!("{e}")) + "\n";
    transcript.write(&[
        Line::user("T-0001", "12:00"),
        Line::assistant("a1", 1, vec![], ""),
    ]);
    transcript.append_bytes(&line.as_bytes()[..10]);

    let mut log = Read::new(Kind::Session);
    log.read_on(&transcript.0, PIECE);
    assert_eq!(log.turns(), vec![(vec!["T-0001".to_owned()], 1)]);

    transcript.append_bytes(&line.as_bytes()[10..]);
    transcript.append(&rest[1..]);
    log.read_on(&transcript.0, PIECE);
    assert_eq!(
        log.turns(),
        vec![
            (vec!["T-0001".to_owned()], 1 + 2),
            (vec!["T-0002".to_owned()], 4)
        ]
    );
    assert_eq!(
        log.cursor.offset(),
        fs::metadata(&transcript.0).map_or(0, |meta| meta.len())
    );
}

#[test]
fn logs_whose_turns_name_one_task_hold_its_text_once() {
    let turn = || Entry::Turn(Turn::new(None, vec!["T-0001".to_owned()], false).into());
    let mut words = Words::default();
    let logs = [(); 2].map(|()| {
        let mut log = Read::new(Kind::Session);
        log.add(&[turn()], &mut words);
        log
    });
    let [first, second] = logs.map(|log| Arc::clone(&log.turns[0].named()[0]));
    assert_eq!(*first, *"T-0001");
    assert!(Arc::ptr_eq(&first, &second));
}

/// Breaks: keep each request of a long turn; count a record that a later one of its request replaces; or leave those
/// that an earlier build kept.
#[test]
fn an_open_turn_holds_its_last_requests_alone_and_counts_them_all() {
    let held = |turn: &Turn| {
        let stored = serde_json::to_string(turn).unwrap_or_else(|e| panic!("{e}"));
        stored.matches(r#""request-"#).count()
    };
    let mut turn = Turn::new(None, Vec::new(), false);
    for number in 0..100 {
        for output in [1, number] {
            turn.request(
                format!("request-{number}"),
                Tokens::counted(0, 0, 0, output),
            );
        }
    }
    assert_eq!((turn.total().output, held(&turn)), (4950, 4));

    let kept: Vec<_> = (0..100)
        .map(|number| {
            (
                format!("request-{number}"),
                Tokens::counted(0, 0, 0, number),
            )
        })
        .collect();
    let kept = serde_json::to_string(&kept).unwrap_or_else(|e| panic!("{e}"));
    let kept = format!(
        r#"{{"agent":{{"offset":1,"read":{{"turn":{{"open":{{"requests":{kept}}}}}}}}}}}"#
    );
    let mut log = Read::new(Kind::Agent);
    log.cursor = serde_json::from_str(&kept).unwrap_or_else(|e| panic!("{e}"));
    log.trim();
    let Cursor::Agent { read, .. } = &log.cursor else {
        panic!("{:?}", log.cursor);
    };
    assert_eq!((read.turn.total().output, held(&read.turn)), (4950, 4));
}

#[test]
fn a_closed_turn_takes_three_fifths_of_the_room_and_is_stored_as_the_turn_it_was() {
    assert!(size_of::<ClosedTurn>() * 5 <= size_of::<Turn>() * 3);
    let stored = concat!(
        r#"{"at":"2026-11-01T10:00:00Z","end":"2026-11-01T10:06:00Z","named":["T-0001"],"used":["T-0002"],"#,
        r##""notice":true,"acted":true,"agents":["call"],"asked":["#7"],"##,
        r#""tokens":{"input":1,"cache_write":2,"cache_read":3,"output":4,"usd":0.5,"unpriced":["new"]}}"#,
    );
    let turn: ClosedTurn = serde_json::from_str(stored).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        serde_json::to_string(&turn).unwrap_or_else(|e| panic!("{e}")),
        stored
    );
}

/// The developer `local_d`, whose Claude id is `d`, on two tasks.
fn developer() -> Ask {
    let task = |id: &str| Listed {
        members: vec![seat("local_d", "developer")],
        ..listed(id)
    };
    Ask {
        tasks: vec![task("T-0001"), task("T-0002")],
        staff: Some(Vec::new()),
        since: None,
    }
}

#[test]
fn a_rewritten_transcript_is_read_from_the_start() {
    let company = Company::new();
    let transcript = company.transcript("d");
    transcript.write(&[
        Line::user("T-0001", "12:00"),
        Line::assistant("a1", 1, vec![], ""),
        Line::user("T-0002", "12:00"),
        Line::assistant("a2", 2, vec![], ""),
    ]);
    let tally = company.tally();
    tally.first_pass();
    let ask = developer();
    assert_eq!(
        tally.answer(&ask, Timestamp::UNIX_EPOCH).inputs(),
        vec![("T-0001".to_owned(), 1), ("T-0002".to_owned(), 2)]
    );

    transcript.write(&[
        Line::user("T-0001", "12:00"),
        Line::assistant("b1", 5, vec![], ""),
    ]);
    assert_eq!(
        tally.answer(&ask, Timestamp::UNIX_EPOCH).inputs(),
        vec![("T-0001".to_owned(), 5)]
    );
}

/// Breaks: tell a log by its path and length alone, and what the conversation before cost stays with the one that took its
/// place; or forget which file was read once the daemon starts again.
#[test]
fn another_file_under_the_same_name_is_another_transcript() {
    let company = Company::new();
    let transcript = company.transcript("d");
    transcript.write(&[
        Line::user("T-0001", "12:00"),
        Line::assistant("a1", 1, vec![], ""),
    ]);
    let ask = developer();
    let first = company.tally();
    first.first_pass();
    let inputs = |tally: &Tally| tally.answer(&ask, Timestamp::UNIX_EPOCH).inputs();
    assert_eq!(inputs(&first), vec![("T-0001".to_owned(), 1)]);

    let longer = Log(transcript.0.with_extension("new"));
    longer.write(&[
        Line::user("T-0002", "12:00"),
        Line::assistant("b1", 5, vec![], ""),
        Line::assistant("b2", 7, vec![], ""),
    ]);
    fs::rename(&longer.0, &transcript.0).expect("moved");
    let other = vec![("T-0002".to_owned(), 12)];
    let again = company.tally();
    again.first_pass();
    assert_eq!(inputs(&again), other);
    assert_eq!(inputs(&first), other);
}

/// A line as `session` wrote it.
#[derive(Serialize)]
struct Written {
    #[serde(rename = "sessionId")]
    session: &'static str,
    #[serde(flatten)]
    line: Line,
}

/// A prompt on `task` and an answer of `tokens` tokens, by `session`.
fn told(session: &'static str, task: &str, tokens: u64) -> [Written; 2] {
    let id = format!("{session}{task}{tokens}");
    let lines = [
        Line::user(task, "12:00"),
        Line::assistant(&id, tokens, vec![], ""),
    ];
    lines.map(|line| Written { session, line })
}

/// Breaks: leave a conversation out while no chat holds it; count it twice as it moves; or give a member that of another whose
/// row has the same name.
#[test]
fn a_conversation_that_no_chat_holds_is_counted_once() {
    let company = Company::new();
    let ask = developer();
    let first = company.tally();
    let transcript = company.transcript("d");
    transcript.write(&told("d", "T-0001", 3));
    first.first_pass();
    let holds = |tasks: &[(&str, u64)]| {
        let again = company.tally();
        again.first_pass();
        let tasks: Vec<_> = tasks.iter().map(|(id, n)| ((*id).to_owned(), *n)).collect();
        for tally in [&first, &again] {
            assert_eq!(tally.answer(&ask, Timestamp::UNIX_EPOCH).inputs(), tasks);
        }
    };
    holds(&[("T-0001", 3)]);

    let stored = company.places().stored;
    let row = Log(stored.join("developer/work/T-0001/Menu.jsonl"));
    fs::create_dir_all(row.0.parent().expect("a folder")).expect("made");
    fs::rename(&transcript.0, &row.0).expect("moved");
    holds(&[("T-0001", 3)]);
    transcript.write(&told("d", "T-0002", 5));
    holds(&[("T-0001", 3), ("T-0002", 5)]);

    Log(stored.join("architect/work/T-0002/Menu.jsonl")).write(&told("x", "T-0002", 11));
    Log(stored.join(".unnamed/local_d/1.jsonl")).write(&told("d", "T-0002", 20));
    holds(&[("T-0001", 3), ("T-0002", 25)]);

    // A look finds the same file in both places where it moves in between.
    fs::remove_file(&transcript.0).expect("removed");
    fs::hard_link(&row.0, &transcript.0).expect("linked");
    holds(&[("T-0001", 3), ("T-0002", 20)]);
}

#[test]
fn a_turn_runs_until_its_last_record_and_an_agent_from_its_first_to_its_last() {
    let company = Company::new();
    let transcript = company.transcript("s");
    transcript.write(&[
        Line::user("T-0001", "10:00"),
        Line::assistant("a1", 1, vec![], "10:01"),
        Line::result("x", "ok", "10:05"),
        Line::assistant("a2", 1, vec![], "10:06"),
        Line::user("T-0002", "11:00"),
        Line::assistant("a3", 1, vec![], "11:02"),
    ]);
    let on = |hhmm: &str| format!("2026-11-01T{hhmm}:00Z").parse::<Timestamp>().ok();
    let mut log = Read::new(Kind::Session);
    log.read_on(&transcript.0, PIECE);
    let spans: Vec<_> = log.every_turn().map(|turn| (turn.at, turn.end)).collect();
    assert_eq!(
        spans,
        vec![(on("10:00"), on("10:06")), (on("11:00"), on("11:02"))]
    );

    let agent = Log(transcript.0.with_file_name("agent-x.jsonl"));
    agent.write(&[
        Line::user("Review T-0001", "10:02"),
        Line::assistant("s1", 1, vec![], "10:09"),
    ]);
    let mut log = Read::new(Kind::Agent);
    log.read_on(&agent.0, PIECE);
    let Cursor::Agent { read, .. } = &log.cursor else {
        panic!("a subagent's cursor reads {:?}", log.cursor.kind());
    };
    assert_eq!((read.start, read.end), (on("10:02"), on("10:09")));
}

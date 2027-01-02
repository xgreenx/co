//! A reading against a `claude` that prints a stream a test wrote: what the session is given, and which answers are a
//! verdict.

use std::{
    cell::RefCell,
    io,
    path::PathBuf,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Config,
    Done,
    Env,
    RunError,
    System,
    company::OWNER,
};
use co_reader::{
    Asked,
    EventIs,
    Judged,
    Mended,
    Opened,
    ReadError,
    Reader,
    ReaderToml,
    Screen,
    Unproved,
    Verdict,
};
use serde::Serialize;

use crate::caught::Caught;

/// A note as a ledger would hand it.
#[derive(Serialize)]
struct Note {
    text: &'static str,
}

const NOTE: Note = Note {
    text: "run waits 30 s",
};
const LIVE: Verdict = Verdict::Live {
    mended: None,
    fallen: None,
};

/// A `claude` that prints `stream`, keeping the command lines it was given.
struct Claude {
    stream: String,
    seen: RefCell<Vec<Vec<String>>>,
}

/// What the caller holds and the session must not get.
const SECRETS: [(&str, &str); 4] = [
    ("GH_TOKEN", "gh-secret"),
    ("ANTHROPIC_API_KEY", "sk-secret"),
    ("CLAUDE_CODE_OAUTH_TOKEN", "real-token"),
    ("ALL_PROXY", "http://other:1"),
];

impl CommandRunner for Claude {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        let shown = format!("{command:?}");
        assert!(
            shown.contains("CLAUDE_CODE_DISABLE_ATTACHMENTS"),
            "attachments are on: {shown}"
        );
        for (name, _) in SECRETS {
            assert!(!shown.contains(name), "{name} reached the session: {shown}");
        }
        self.seen.borrow_mut().push(command.argv().to_vec());
        Ok(Done {
            program: "claude".to_owned(),
            code: Some(0),
            signal: None,
            stdout: self.stream.clone().into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// One answered look-up, #1, one that failed, #2, and the answer `said`.
fn stream(said: &str) -> String {
    [
        r##"{"type":"system","subtype":"init","tools":["mcp__look__read"]}"##,
        r##"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"mcp__look__read","input":{}}]}}"##,
        r##"{"type":"user","message":{"content":[{"type":"tool_result","content":[{"type":"text","text":"#1\nfn run"}]}]}}"##,
        r##"{"type":"user","message":{"content":[{"type":"tool_result","is_error":true,"content":"#2\nfailed"}]}}"##,
        &format!(
            r#"{{"type":"result","is_error":false,"result":"","total_cost_usd":0.12,"modelUsage":{{"claude-opus-5-6":{{"inputTokens":3,"outputTokens":4,"cacheReadInputTokens":5,"cacheCreationInputTokens":6}}}},"structured_output":{said}}}"#
        ),
    ]
    .join("\n")
}

/// An answer: each question by name with whether it holds and its look-up, then `say` and `changes`.
fn answer(checks: &[(&str, bool, &str)], say: &str, changes: &str) -> String {
    let checks: String = checks
        .iter()
        .map(|(name, holds, proof)| {
            format!(r#""{name}":{{"holds":{holds},"why":"w","proof":[{proof}]}},"#)
        })
        .collect();
    format!(
        r#"{{{checks}"places":[],"event":"","topic":{{"topic":"t","question":"q"}},"program":"","say":"{say}","changes":[{changes}]}}"#
    )
}

fn read(said: &str) -> (Result<Judged, ReadError>, Vec<String>) {
    run(stream(said), &NOTE, Vec::new(), EventIs::All)
}

/// The reading of `note`, which `replaces` others, by a session that prints `stream`, and its command line.
fn run(
    stream: String,
    note: &Note,
    replaces: Vec<&Note>,
    event_is: EventIs,
) -> (Result<Judged, ReadError>, Vec<String>) {
    let claude = Claude {
        stream,
        seen: RefCell::new(Vec::new()),
    };
    let config = ReaderToml::of(&Build::compiled()).expect("build/reader.toml");
    let mut env = Env::current();
    env.0
        .extend(SECRETS.map(|(name, value)| (name.into(), value.into())));
    let reader = Reader {
        runner: &claude,
        program: PathBuf::from("claude"),
        config: &config,
        server: vec!["/bin/co".to_owned(), "memory".to_owned(), "look".to_owned()],
        env,
        folder: PathBuf::from("/"),
    };
    let asked = Asked {
        note,
        text: note.text,
        have: Vec::new(),
        replaces,
        opened: vec![Opened {
            place: "session".to_owned(),
            text: "timed out".to_owned(),
        }],
        event: None,
        event_is,
        fired: Some(3),
        places: Vec::new(),
    };
    let judged = reader.read(&asked);
    let argv = claude.seen.borrow().first().cloned().unwrap_or_default();
    (judged, argv)
}

const ALL: [(&str, bool, &str); 6] = [
    ("new", true, ""),
    ("worth", true, ""),
    ("source", true, ""),
    ("today", true, "1"),
    ("decisions", true, "1"),
    ("moment", true, ""),
];

/// Break: write the input's `@` as it is.
#[test]
fn a_notes_at_sign_is_escaped() -> io::Result<()> {
    let claude = Caught::printing("no answer")?;
    let config = ReaderToml::of(&Build::compiled()).expect("build/reader.toml");
    let reader = Reader {
        runner: &System::default(),
        config: &config,
        server: vec!["/bin/co".to_owned()],
        program: claude.program(),
        env: claude.env(),
        folder: PathBuf::from("/"),
    };
    let note = Note {
        text: "ask @ada first",
    };
    let asked = Asked {
        note: &note,
        text: note.text,
        have: Vec::new(),
        replaces: Vec::new(),
        opened: Vec::new(),
        event: None,
        event_is: EventIs::Absent,
        fired: None,
        places: Vec::new(),
    };

    assert!(reader.read(&asked).is_err());

    claude.escaped("ada")
}

#[test]
fn a_note_that_passes_goes_live_and_its_cost_is_told() {
    let (judged, argv) = read(&answer(&ALL, "", ""));

    let judged = judged.expect("a verdict");
    assert_eq!(judged.verdict, LIVE);
    assert_eq!(
        (judged.looked, judged.spent.usd, judged.spent.cache_write),
        (1, 0.12, 6)
    );
    let after = |flag: &str| {
        argv.iter()
            .skip_while(|arg| *arg != flag)
            .nth(1)
            .map(String::as_str)
    };
    let prompt = after("--system-prompt").expect("a prompt");
    assert!(
        prompt.contains(&format!("a decision of {OWNER}'s, the owner,")),
        "{prompt}"
    );
    assert!(!prompt.contains("{owner}"), "{prompt}");
    assert_eq!(
        after("--tools"),
        Some(""),
        "the session has no tool but the look-ups"
    );
    assert_eq!(after("--effort"), Some("medium"));
    assert_eq!(after("--allowedTools"), Some("mcp__look"));
    assert_eq!(after("--setting-sources"), Some(""));
    assert_eq!(
        after("--mcp-config"),
        Some(
            r#"{"mcpServers":{"look":{"command":"/bin/co","args":["memory","look"],"alwaysLoad":true}}}"#
        )
    );
}

#[test]
fn one_no_turns_the_note_away_with_its_reason() {
    let mut checks = ALL;
    checks[3].1 = false;
    let (judged, _) = read(&answer(&checks, "It waits 60 s.", ""));
    let refused = Verdict::Refused {
        why: "It waits 60 s.".to_owned(),
        text: None,
    };
    assert_eq!(judged.expect("a verdict").verdict, refused);

    let (judged, _) = read(&answer(&[("worth", false, "")], "Nobody needs it.", ""));
    let refused = Verdict::Refused {
        why: "Nobody needs it.".to_owned(),
        text: None,
    };
    assert_eq!(judged.expect("a verdict").verdict, refused);
}

/// Without an event nobody is asked for its moment, and what we have already ends the note at the first answer: the reader stops
/// there. Breaks: ask for the answers that it left out; or let the note live, which its event alone would do.
#[test]
fn a_note_without_an_event_ends_where_we_have_it() {
    let read = |said: &str, event_is| {
        let (judged, _) = run(stream(said), &NOTE, Vec::new(), event_is);
        judged.map(|judged| judged.verdict)
    };
    let unasked = answer(&ALL[..5], "", "");
    assert_eq!(read(&unasked, EventIs::Absent).expect("a verdict"), LIVE);
    assert!(
        read(&unasked, EventIs::Extra).is_err(),
        "it has one to judge"
    );

    let had = answer(&[("new", false, "")], "", "");
    let refused = Verdict::Refused {
        why: "We have it already: w".to_owned(),
        text: None,
    };
    assert_eq!(read(&had, EventIs::Absent).expect("a verdict"), refused);
    assert!(read(&had, EventIs::Extra).is_err(), "its event may save it");
}

/// Break: let a no on the event alone pass, and the note goes live with no moment.
#[test]
fn a_note_whose_event_mostly_fires_for_nobody_is_turned_away() {
    let at = |useful: &[bool], moment: bool| {
        let places: Vec<String> = useful
            .iter()
            .zip(1..)
            .map(|(useful, place)| {
                format!(r#"{{"place":{place},"useful":{useful},"why":"w"}}"#)
            })
            .collect();
        let mut checks = ALL;
        checks[5].1 = moment;
        let said = answer(&checks, "", "").replace(
            r#""places":[],"event":"""#,
            &format!(r#""places":[{}],"event":"add refused""#, places.join(",")),
        );
        read(&said).0.expect("a verdict").verdict
    };
    let down = |why: &str| Verdict::Refused {
        why: format!("Its event does not bring it when it is needed: {why}"),
        text: None,
    };

    assert_eq!(at(&[true, false], true), LIVE);
    let noise = down("w It helps at 1 of 3 places. Better: add refused");
    assert_eq!(at(&[true, false, false], true), noise);
    assert_eq!(at(&[], false), down("w Better: add refused"));
}

#[test]
fn an_answer_no_look_up_bears_out_is_no_verdict() {
    let bare = |at: usize, proof: &'static str| {
        let mut checks = ALL;
        checks[at].2 = proof;
        checks
    };
    let unread = answer(&ALL[..5], "", "");
    let silent = answer(&[("worth", false, "")], " ", "");
    let cases = [
        (answer(&bare(3, ""), "", ""), Unproved::Bare("today")),
        (answer(&bare(4, "2"), "", ""), Unproved::Bare("decisions")),
        (answer(&bare(3, "9"), "", ""), Unproved::Bare("today")),
        (unread, Unproved::Missing("moment")),
        (silent, Unproved::Silent),
    ];
    for (said, why) in cases {
        let (judged, _) = read(&said);
        match judged {
            Err(ReadError::Unproved { source, spent }) => {
                assert_eq!((source, spent.usd), (why, 0.12), "{said}")
            }
            other => panic!("{said}: {other:?}"),
        }
    }
}

#[test]
fn an_answer_of_a_session_without_the_look_ups_is_no_verdict() {
    let blind =
        stream(&answer(&ALL, "", "")).replace("mcp__look__read", "StructuredOutput");
    match run(blind, &NOTE, Vec::new(), EventIs::All).0 {
        Err(ReadError::Unserved { spent }) => assert_eq!(spent.usd, 0.12),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_note_that_replaces_another_goes_live_only_on_a_yes_about_that_one() {
    let old = Note {
        text: "run waits 10 s",
    };
    let read = |replaces: &[(&str, bool, &str)]| {
        let checks = [&ALL[..], replaces].concat();
        run(
            stream(&answer(&checks, "It ends a note on another matter.", "")),
            &NOTE,
            vec![&old],
            EventIs::All,
        )
        .0
    };

    match read(&[]) {
        Err(ReadError::Unproved { source, .. }) => {
            assert_eq!(source, Unproved::Missing("replaces"))
        }
        other => panic!("{other:?}"),
    }
    let verdict =
        |holds: bool| read(&[("replaces", holds, "")]).expect("a verdict").verdict;
    assert_eq!(verdict(true), LIVE);
    let refused = Verdict::Refused {
        why: "It ends a note on another matter.".to_owned(),
        text: None,
    };
    assert_eq!(verdict(false), refused);
}

#[test]
fn a_note_that_says_what_we_have_goes_live_only_at_its_event() {
    let read = |moment: bool| {
        let mut checks = ALL;
        checks[0].1 = false;
        checks[5].1 = moment;
        read(&answer(&checks, "", "")).0.expect("a verdict").verdict
    };

    let turned = Verdict::Refused {
        why: "We have it already, and its event does not bring it when it is needed: w"
            .to_owned(),
        text: None,
    };
    assert_eq!(read(false), turned);
    assert_eq!(read(true), LIVE, "its event brings it");
}

#[test]
fn a_half_right_note_goes_live_with_each_changed_part_shown() {
    let read = |changes: &str, same: Option<bool>| {
        let mut checks = ALL.to_vec();
        checks[3].1 = false;
        checks.extend(same.map(|same| ("same", same, "")));
        run(
            stream(&answer(&checks, "It waits 60 s.", changes)),
            &NOTE,
            Vec::new(),
            EventIs::All,
        )
        .0
    };
    let to = |was: &str, now: &str, quote: &str| {
        format!(r#"{{"was":"{was}","now":"{now}","proof":1,"quote":"{quote}"}}"#)
    };
    let shown = to("30 s", "60 s", "fn run");

    let live = |text: &str| Verdict::Live {
        mended: Some(Mended {
            text: text.to_owned(),
            why: "It waits 60 s.".to_owned(),
        }),
        fallen: None,
    };
    assert_eq!(
        read(&shown, Some(true)).expect("a verdict").verdict,
        live("run waits 60 s")
    );
    let shorter = to("waits 30 s", "waits", "");
    let judged = read(&shorter, Some(true)).expect("words left out need no proof");
    assert_eq!(judged.verdict, live("run waits"));
    let back = Verdict::Refused {
        why: "It waits 60 s.".to_owned(),
        text: Some("run waits 60 s".to_owned()),
    };
    assert_eq!(
        read(&shown, Some(false)).expect("a verdict").verdict,
        back,
        "it tells members to do something else"
    );

    let unproved = |changes: &str, same: Option<bool>| match read(changes, same) {
        Err(ReadError::Unproved { source, .. }) => source,
        other => panic!("{changes}: {other:?}"),
    };
    assert_eq!(
        unproved(&to("30 s", "60 s", "sleep(60)"), Some(true)),
        Unproved::Bare("a change")
    );
    assert_eq!(
        unproved(&to("40 s", "60 s", "fn run"), Some(true)),
        Unproved::Unplaced
    );
    assert_eq!(unproved(&shown, None), Unproved::Missing("same"));
}

#[test]
fn an_opened_text_with_a_credential_is_left_out() {
    let build = Build::compiled();
    let config = Config::load(&build).expect("the configuration");
    let screen = Screen {
        approvals: &config.approvals,
        closed: &build.closed_tasks().expect("the closed tasks"),
    };
    let token = format!("ghp_{}", "a".repeat(36));
    let shown = |text: &str| {
        let place = "session".to_owned();
        let text = text.to_owned();
        Opened { place, text }.shown(&screen).text
    };

    assert_eq!(shown("timed out"), "timed out");
    let said = shown(&format!("export TOKEN={token}"));
    assert!(
        said.contains("credential") && !said.contains(&token),
        "{said}"
    );
    for text in [
        "T-0008 says so",
        "cat lead-1/t8/notes.md",
        "on branch T8-notes",
        "lead-1/t8fix/x.md",
    ] {
        assert!(shown(text).contains("names T-0008"), "{text}");
    }
    assert_eq!(shown("T-0080 and rust8"), "T-0080 and rust8");
}

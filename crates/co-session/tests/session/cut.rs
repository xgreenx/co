//! A cut of the staff told from a person's stop of one session, from the members' transcripts alone.

use std::{
    fs,
    io::ErrorKind,
    time::SystemTime,
};

use co_core::company::OWNER;
use co_session::{
    conversation::{
        Conversations,
        Reads,
        Unreadable,
    },
    cuts::Stopped,
    mark::Mark,
    summon::Summon,
    transcript::Transcript,
};

use crate::{
    asked::{
        CO,
        Fields,
        Shape,
    },
    company::{
        Company,
        LATER,
        LINE,
        LOOK,
        NINE,
        T,
        at,
        instant,
        uid,
    },
    fixture::Line,
};

/// An entry after SINCE, which dates a line that does not parse after it.
fn later() -> String {
    Fields::typed("g", "later", T).written() + "\n"
}

/// A line that may be a marker and does not parse.
const BROKEN: &str = "{\"type\":\"user\",\"x\":\"[Request interrupted by user]\"\n";

#[test]
fn nine_members_in_one_instant_are_a_cut_of_the_staff() {
    let company = Company::new();
    company.cut(&NINE);
    assert_eq!(
        company.judged("dev-1"),
        (
            true,
            format!(
                "cut at 14:05:00 UTC with {} (9 within 0.08 s). {LOOK}",
                NINE[1..].join(", ")
            )
        ),
    );
    assert!(
        company
            .judged("dev-9")
            .1
            .starts_with("cut at 14:05:00 UTC with")
    );
}

#[test]
fn one_more_and_the_manager_count_too() {
    let company = Company::new();
    let mut names = NINE.to_vec();
    names.extend(["rev-9", "manager"]);
    company.cut(&names);
    let line = company.judged("dev-1").1;
    assert!(
        line.contains("with dev-2, dev-3, dev-4, dev-5, dev-6, dev-7, dev-8, dev-9, manager, rev-9 (11 within 0.10 s)"),
        "{line}",
    );
}

#[test]
fn both_markers_are_read() {
    let company = Company::new();
    for (n, name) in NINE[..3].iter().enumerate() {
        let words = if n % 2 == 1 {
            "[Request interrupted by user for tool use]\n"
        } else {
            "[Request interrupted by user]"
        };
        company.say(name, &[Fields::marker(name, T, words)]);
    }
    for name in &NINE[..3] {
        company.assert_goes_on(name);
    }
}

#[test]
fn fewer_than_three_or_further_apart_are_stops() {
    let company = Company::new();
    let mut after = T;
    for (names, step, others) in [
        (&NINE[..1], 0.0, "alone"),
        (&NINE[..2], 0.0, "with dev-2"),
        (&NINE[..3], 2.5, "alone"),
        (&NINE[..3], 1.001, "alone"),
    ] {
        after += 60.0;
        company.cut_at(names, after, step);
        let minute = after as u64 / 60 - 10;
        company.assert_stops("dev-1", &format!("2026-11-25 14:{minute:02} UTC"), others);
    }
}

#[test]
fn a_second_from_the_marker_still_counts_and_each_marker_is_judged_from_its_own_time() {
    let company = Company::new();
    company.cut_at(&["dev-1", "dev-2", "dev-3"], T, 1.0);
    company.assert_goes_on("dev-2");
    company.assert_stops("dev-1", LINE, "with dev-2");
}

#[test]
fn members_off_the_staff_do_not_count() {
    let company = Company::new();
    company.cut(&["dev-1", "dev-2", "developer"]);
    company.assert_stops("dev-1", LINE, "with dev-2");
    company.assert_stops("developer", LINE, "with dev-1, dev-2");
}

#[test]
fn one_entry_in_three_members_folders_is_one() {
    let company = Company::new();
    for name in &NINE[..3] {
        company.say(name, &[Fields::cut("the same", T)]);
    }
    company.assert_stops("dev-1", LINE, "alone");
}

#[test]
fn a_member_with_its_own_marker_beside_a_copy_counts_once_each() {
    let company = Company::new();
    company.say(
        "dev-1",
        &[Fields::cut("the same", T), Fields::cut("own", T)],
    );
    company.say("dev-2", &[Fields::cut("the same", T)]);
    company.say("dev-3", &[Fields::cut("third", T)]);
    company.assert_goes_on("dev-1");
}

#[test]
fn a_member_whose_conversations_cannot_be_read_is_left_out() {
    let company = Company::new();
    company.cut(&NINE[..4]);
    company.raw("dev-4", BROKEN);
    assert_eq!(
        company.judged("dev-1").1,
        format!("cut at 14:05:00 UTC with dev-2, dev-3 (3 within 0.02 s). {LOOK}"),
    );
    fs::remove_file(company.path("dev-3")).expect("a removed transcript");
    company.assert_stops("dev-1", LINE, "with dev-2");
}

#[test]
fn a_restart_without_the_tail_or_with_its_copy_keeps_the_cut() {
    let mut company = Company::new();
    company.cut(&NINE);
    for name in &NINE[..7] {
        company.restart(name, &[]);
    }
    company.restart("dev-8", &[Fields::cut(&format!("dev-8 {T}"), T + 0.07)]);
    for name in NINE {
        company.assert_goes_on(name);
    }
}

#[test]
fn a_restart_that_drops_the_tail_keeps_the_stop_until_a_person_s_words_in_either() {
    let mut company = Company::new();
    company.stop("dev-1", T);
    company.restart("dev-1", &[Fields::peer("peer", T + 60.0)]);
    company.assert_stops("dev-1", LINE, "alone");
    company.say("dev-1", &[Fields::typed("owner", "go on", T + 90.0)]);
    assert!(company.stopped("dev-1").is_none());
}

/// A person's words after the newest of two stops answer the older one too, so the judgement asks of the newest alone.
/// Break: go on to the older stop after an answered one, and it asks of both.
#[test]
fn a_person_s_words_after_the_newest_stop_end_the_walk_there() {
    let company = Company::new();
    company.stop("dev-1", T);
    company.stop("dev-1", T + 60.0);
    company.say("dev-1", &[Fields::typed("owner", "go on", T + 90.0)]);
    let staff = company.staff(&[]);
    let reads = Reads::default();
    let cuts = staff.at(instant(LATER), &reads);
    assert!(cuts.stopped("dev-1").is_none());
    assert_eq!(cuts.spent().cuts, 1, "{}", cuts.spent());
}

/// A person's words after a cut answer it whoever else was cut, so nobody else's conversation is read. Break: ask first
/// whether the staff was cut, and the judgement reads every member.
#[test]
fn a_person_s_words_after_a_stop_are_read_before_any_other_member() {
    let company = Company::new();
    company.stop("dev-1", T);
    company.say("dev-1", &[Fields::typed("owner", "go on", T + 60.0)]);
    let staff = company.staff(&[]);
    let reads = Reads::default();
    let cuts = staff.at(instant(LATER), &reads);
    assert!(cuts.stopped("dev-1").is_none());
    assert_eq!(cuts.spent().members, 1, "{}", cuts.spent());
}

/// A safeguard stop is no person's: its refused answer and Claude Code's line that the retry was refused too change
/// neither the stop that stands nor what the member reads.
#[test]
fn a_safeguard_stop_after_a_person_s_stop_leaves_the_stop_as_it_was() {
    let company = Company::new();
    company.stop("dev-1", T);
    let before = (
        Company::stands_from(company.stopped("dev-1")),
        company.judged("dev-1"),
    );
    let refused = [
        Line::answered("r-1", "msg_1", "claude-opus-5-6", "refusal")
            .at(Some(at(T + 60.0))),
        Line::refused_again("r-2", "claude-opus-5-6").at(Some(at(T + 300.0))),
    ];
    company.raw(
        "dev-1",
        &refused.iter().map(Line::written).collect::<String>(),
    );
    assert_eq!(
        (
            Company::stands_from(company.stopped("dev-1")),
            company.judged("dev-1")
        ),
        before
    );
}

#[test]
fn a_copy_under_the_new_conversation_is_one_stop() {
    let mut company = Company::new();
    company.stop("dev-1", T);
    company.restart("dev-1", &[Fields::cut(&format!("dev-1 {T}"), T)]);
    assert_eq!(company.names("dev-1").len(), 1);
    company.assert_stops("dev-1", LINE, "alone");
}

#[test]
fn another_session_in_the_folder_neither_stops_nor_speaks() {
    let company = Company::new();
    let another = company.conversation("dev-1", "another");
    company.write(&another, &[Fields::cut("foreign", T)], "");
    assert_eq!(
        company.judged("dev-1"),
        (
            false,
            format!("cannot tell: no cut in your conversations; wait for {OWNER}")
        ),
    );
    company.stop("dev-1", T);
    company.write(&another, &[Fields::typed("owner", "go on", T + 60.0)], "");
    company.assert_stops("dev-1", LINE, "alone");
}

#[test]
fn no_marker_or_one_before_since_is_no_cut() {
    let company = Company::new();
    let none = (
        false,
        format!("cannot tell: no cut in your conversations; wait for {OWNER}"),
    );
    assert_eq!(company.judged("dev-1"), none);
    company.stop("dev-1", 599.0);
    assert_eq!(company.judged("dev-1"), none);
    company.cut(&NINE);
    company.assert_goes_on("dev-1");
}

#[test]
fn a_marker_at_since_counts() {
    let company = Company::new();
    company.stop("dev-1", 600.0);
    company.assert_stops("dev-1", "2026-11-25 14:00 UTC", "alone");
}

#[test]
fn a_transcript_not_written_since_is_not_read() {
    let mut company = Company::new();
    let old = company.path("dev-1");
    company.say("dev-1", &[Fields::cut("old", T)]);
    company.raw("dev-1", BROKEN);
    company.restart("dev-1", &[]);
    Company::touch(&old, 599.0);
    assert!(
        company
            .judged("dev-1")
            .1
            .contains("no cut in your conversations")
    );
}

#[test]
fn an_earlier_conversation_not_written_since_is_not_read() {
    let mut company = Company::new();
    let first = company.path("dev-1");
    company.restart("dev-1", &[]);
    let current = Transcript::at(company.path("dev-1"));
    let read = |current: &Transcript| {
        let mut paths: Vec<_> =
            Conversations::of(current, &Reads::default(), instant(LATER))
                .expect("conversations")
                .transcripts()
                .iter()
                .map(|transcript| transcript.path().to_owned())
                .collect();
        paths.sort();
        paths
    };
    let mut both = vec![first.clone(), company.path("dev-1")];
    both.sort();
    assert_eq!(read(&current), both);
    Company::touch(&first, 599.0);
    assert_eq!(read(&current), [company.path("dev-1")]);
}

#[test]
fn an_unfinished_last_line_that_is_no_marker_or_a_removed_transcript_reads_as_none() {
    let company = Company::new();
    company.cut(&NINE);
    company.raw("dev-1", "{\"type\":\"assistant\",\"uui");
    company.assert_goes_on("dev-1");
    company.raw(
        "dev-1",
        "\n{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"tool_result\",\"content\":\"a card says \
         [Request interrupted by user",
    );
    company.assert_goes_on("dev-1");
}

#[test]
fn what_is_not_read_says_so() {
    let mut company = Company::new();
    let path = company.path("dev-1");
    let whole = fs::read_to_string(&path).expect("the transcript");
    let not_parse = "a line of {name} does not parse"
        .replace("{name}", &format!("{}.jsonl", uid("c-dev-1")));
    for (said, broken) in [
        (
            "no cut in your conversations".to_owned(),
            format!("{whole}{{\"type\":\"user\",\"uui"),
        ),
        (
            "no cut in your conversations".to_owned(),
            format!("{whole}{{\"type\":\"assis"),
        ),
        (
            not_parse.clone(),
            format!("{whole}{}{BROKEN}{whole}", later()),
        ),
        (
            not_parse,
            format!(
                "{whole}{}{{\"type\":\"user\",\"message\":{{\"content\":\"[Request interrupted by user",
                later()
            ),
        ),
    ] {
        fs::write(&path, &broken).expect("a transcript");
        assert_eq!(
            company.judged("dev-1"),
            (false, format!("cannot tell: {said}; wait for {OWNER}")),
            "{broken}"
        );
    }
    fs::write(&path, "").expect("an empty transcript");
    assert_eq!(
        company.judged("dev-1"),
        (
            false,
            format!("cannot tell: no cut in your conversations; wait for {OWNER}")
        ),
    );
    fs::remove_file(&path).expect("a removed transcript");
    let none = (
        false,
        format!("cannot tell: no transcript of this session; wait for {OWNER}"),
    );
    assert_eq!(company.judged("dev-1"), none);
    company.runs_in("dev-1", "a session that wrote nothing");
    assert_eq!(company.judged("dev-1"), none);
}

#[test]
fn conversations_that_cannot_be_read_stand_as_a_stop_and_a_session_with_none_has_none() {
    let company = Company::new();
    let path = company.path("dev-1");
    let whole = fs::read_to_string(&path).expect("the transcript");
    let why = format!("a line of {}.jsonl does not parse", uid("c-dev-1"));
    for broken in [
        format!("{whole}{}{BROKEN}{whole}", later()),
        format!(
            "{whole}{}{{\"type\":\"user\",\"message\":{{\"content\":\"[Request interrupted by user",
            later()
        ),
    ] {
        fs::write(&path, &broken).expect("a transcript");
        let stop = company.stopped("dev-1").expect("a stop");
        assert_eq!(
            stop.line(str::to_owned),
            format!(
                "cannot tell whether a stop of yours stands: {why}; wait for {OWNER}"
            ),
        );
    }
    fs::remove_file(&path).expect("a removed transcript");
    assert!(
        company.stopped("dev-1").is_none(),
        "a session that has written no transcript yet"
    );
}

/// V10 1: while the projects folder cannot be listed, whether a stop stands cannot be told, and that stands as one.
/// Break: read a failed listing as no transcript, and the member hears and goes on.
#[test]
fn a_projects_folder_that_cannot_be_listed_stands_as_a_stop() {
    let company = Company::new();
    company.projects_mode(0o000);
    let stopped = company.stopped("dev-1");
    let judged = company.judged("dev-1");
    company.projects_mode(0o700);
    let Some(Stopped::Unread { at: None, why }) = stopped else {
        panic!("an unread stop");
    };
    assert!(
        matches!(
            why,
            Unreadable::Io {
                kind: ErrorKind::PermissionDenied,
                ..
            }
        ),
        "{why}"
    );
    assert_eq!(
        judged,
        (false, format!("cannot tell: {why}; wait for {OWNER}"))
    );
}

#[test]
fn another_session_s_transcript_that_does_not_parse_says_nothing_of_the_member() {
    let company = Company::new();
    company.cut(&NINE);
    fs::write(company.conversation("dev-1", "other"), BROKEN)
        .expect("another transcript");
    company.assert_goes_on("dev-1");
    assert!(company.stopped("dev-1").is_none());
}

#[test]
fn a_prompt_that_does_not_parse_after_the_cut_is_unreadable_and_after_a_stop_leaves_it() {
    let company = Company::new();
    company.cut(&NINE);
    company.raw("dev-1", "{\"type\":\"user\",\"uuid\":\n");
    assert_eq!(
        company.judged("dev-1"),
        (
            false,
            format!(
                "cannot tell: a line of {}.jsonl does not parse; wait for {OWNER}",
                uid("c-dev-1")
            )
        ),
    );
    company.stop("rev-9", T + 60.0);
    company.raw("rev-9", "{\"type\":\"user\",\"uuid\":\n");
    assert!(company.stopped("rev-9").is_some());
}

#[test]
fn a_last_line_without_its_end_that_parses_is_read() {
    let company = Company::new();
    company.raw("dev-1", &Fields::cut("m", T).written());
    company.assert_stops("dev-1", LINE, "alone");
}

#[test]
fn a_transcript_written_anew_is_read_from_its_start() {
    let company = Company::new();
    let path = company.path("dev-1");
    let line = Fields::cut("b", T + 60.0).written() + "\n";
    for anew in [line.clone(), format!("{line}{}\n", " ".repeat(2000))] {
        fs::write(&path, "").expect("an empty transcript");
        company.say("dev-1", &[Fields::peer("x", T + 1.0), Fields::cut("a", T)]);
        assert_eq!(company.names("dev-1"), [uid("a")]);
        fs::write(&path, &anew).expect("a transcript written anew");
        assert_eq!(company.names("dev-1"), [uid("b")]);
    }
}

#[test]
fn an_unfinished_last_line_is_read_again_once_it_ends() {
    let company = Company::new();
    company.raw("dev-1", &Fields::cut("a", T).written());
    assert_eq!(company.names("dev-1"), [uid("a")]);
    company.raw("dev-1", "\n");
    company.say("dev-1", &[Fields::cut("b", T + 60.0)]);
    assert_eq!(company.names("dev-1"), [uid("a"), uid("b")]);
}

#[test]
fn a_conversation_sharing_only_its_unfinished_last_line_is_one_of_the_member_s() {
    let company = Company::new();
    let fork = company.conversation("dev-1", "fork");
    let first =
        Fields::said("dev-1 first", Shape::text("start"), 0.0, Some("peer")).written();
    company.write(&fork, &[Fields::peer("other", T)], &first);
    let conversations = Conversations::of(
        &Transcript::at(company.path("dev-1")),
        &Reads::default(),
        instant(LATER),
    )
    .expect("conversations");
    let mut paths: Vec<_> = conversations
        .transcripts()
        .iter()
        .map(|t| t.path().to_owned())
        .collect();
    paths.sort();
    let mut both = vec![company.path("dev-1"), fork];
    both.sort();
    assert_eq!(paths, both);
}

#[test]
fn two_markers_in_one_transcript_are_both_read() {
    let company = Company::new();
    company.say(
        "dev-1",
        &[
            Fields::cut("a", T),
            Fields::peer("x", T + 1.0),
            Fields::cut("b", T + 60.0),
        ],
    );
    assert_eq!(company.names("dev-1"), [uid("a"), uid("b")]);
}

#[test]
fn text_like_the_marker_is_none() {
    let mut company = Company::new();
    let words = "[Request interrupted by user]";
    let marker = || Fields::cut("m", T);
    let tool = Shape::List(vec![Shape::object(Fields {
        kind: Shape::text("tool_result"),
        content: Shape::text(words),
        ..Fields::default()
    })]);
    let with_content = |content: Shape| {
        let message = Fields {
            content,
            ..Fields::default()
        };
        Fields {
            message: Shape::object(message),
            ..marker()
        }
    };
    let likes = [
        ("a person's", marker().from("human")),
        ("a peer's", marker().from("peer")),
        (
            "the app's",
            Fields {
                prompt_source: Shape::text("sdk"),
                ..marker()
            },
        ),
        ("a tool's result", with_content(tool)),
        (
            "a subagent's",
            Fields {
                is_sidechain: Shape::Flag(true),
                ..marker()
            },
        ),
        (
            "a loaded skill's",
            Fields {
                is_meta: Shape::Flag(true),
                ..marker()
            },
        ),
        (
            "a compaction's",
            Fields {
                is_compact_summary: Shape::Flag(true),
                ..marker()
            },
        ),
        ("a plain string", with_content(Shape::text(words))),
        (
            "beside more",
            with_content(Shape::List(vec![
                Shape::block("text", Shape::text(words)),
                Shape::block("text", Shape::text("x")),
            ])),
        ),
        (
            "inside more",
            Fields::marker("m", T, &format!("why {words}?")),
        ),
        (
            "before more",
            Fields::marker("m", T, &format!("{words} again")),
        ),
        (
            "an answer",
            Fields {
                kind: Shape::text("assistant"),
                ..marker()
            },
        ),
    ];
    for (name, like) in likes {
        let conversation = format!("c-{name}");
        company.write(&company.conversation("dev-1", &conversation), &[like], "");
        company.runs_in("dev-1", &conversation);
        assert_eq!(
            company.judged("dev-1").1,
            format!("cannot tell: no cut in your conversations; wait for {OWNER}"),
            "{name}",
        );
    }
}

#[test]
fn a_refused_call_is_no_cut() {
    let company = Company::new();
    for name in &NINE[..2] {
        let refusal = Fields {
            kind: Shape::text("assistant"),
            uuid: Shape::text(&uid(&format!("{name} refused"))),
            timestamp: Shape::text(&at(T)),
            message: Shape::object(Fields {
                content: Shape::blocks("[Request interrupted by user]"),
                ..Fields::default()
            }),
            ..Fields::default()
        };
        company.say(name, &[refusal]);
    }
    assert!(company.judged("dev-1").1.contains("no cut"));
    company.stop("dev-3", T);
    company.assert_stops("dev-3", LINE, "alone");
}

/// What Claude Code writes as a person types `/compact`.
const COMPACT: &str = "<command-name>/compact</command-name>\n            <command-message>compact</command-message>\n            <command-args></command-args>";
/// What it writes once that is done.
const COMPACTED: &str = "<local-command-stdout>Compacted </local-command-stdout>";

/// A lift ends the wait for a prompt of unknown origin before it, and none for one after it.
#[test]
fn a_lift_ends_the_wait_for_a_prompt_of_unknown_origin() {
    let company = Company::new();
    company.cut(&NINE);
    let unknown =
        |name: &str, after: f64| Fields::said(name, Shape::text("go"), after, None);
    let held = |lifted: &[(&str, SystemTime)]| {
        company
            .staff(lifted)
            .at(instant(LATER), &Reads::default())
            .held_since("dev-1")
    };
    assert_eq!(held(&[]), None);
    company.say("dev-1", &[unknown("p", T + 60.0)]);
    assert_eq!(held(&[]), Some(instant(T + 60.0)));
    let lifted = [("dev-1", instant(T + 90.0))];
    assert_eq!(held(&lifted), None);
    let (on, line) = company.judged_lifted("dev-1", &lifted);
    assert!(on && line.starts_with("cut at 14:"), "{line}");
    company.say("dev-1", &[unknown("q", T + 120.0)]);
    assert_eq!(held(&lifted), Some(instant(T + 120.0)));
    assert!(!company.judged_lifted("dev-1", &lifted).0);
}

#[test]
fn what_came_after_a_cut() {
    let company = Company::new();
    company.cut(&NINE);
    let path = company.path("dev-1");
    let cut = fs::read(&path).expect("the transcript");
    let person = format!(
        "a prompt came at 2026-11-25 14:06 UTC: only what stands outside <system-reminder> can be {OWNER}'s; follow \
         that, else wait"
    );
    let unknown = format!(
        "a prompt of unknown origin came at 2026-11-25 14:06 UTC: wait for {OWNER}"
    );
    let (person, unknown) = (Some(person.as_str()), Some(unknown.as_str()));
    let after = T + 60.0;
    let said = |words: &str, kind: Option<&str>| {
        Fields::said("p", Shape::text(words), after, kind)
    };
    let tool = Shape::List(vec![Shape::object(Fields {
        kind: Shape::text("tool_result"),
        content: Shape::text("x"),
        ..Fields::default()
    })]);
    let wake = Summon {
        ids: vec!["M-0412", "M-12345"],
        co: CO,
    }
    .to_string();
    let cases: Vec<(&str, Fields, Option<&str>)> = vec![
        ("a person's", said("go", Some("human")), person),
        (
            "all a reminder",
            said("<system-reminder>go</system-reminder>", Some("human")),
            person,
        ),
        (
            "an app's command",
            said("<command-name>/compact</command-name>", Some("human")),
            person,
        ),
        (
            "the app's note",
            Fields {
                prompt_source: Shape::text("sdk"),
                ..said("go", None)
            },
            unknown,
        ),
        ("of no origin", said("go", None), unknown),
        ("of a new origin", said("go", Some("robot")), unknown),
        ("a peer's", said("go", Some("peer")), None),
        ("a plugin's", said("go", Some("plugin")), None),
        (
            "a notification",
            said("go", Some("task-notification")),
            None,
        ),
        (
            "a loaded skill",
            Fields {
                is_meta: Shape::Flag(true),
                ..said("go", None)
            },
            None,
        ),
        (
            "a compaction",
            Fields {
                is_compact_summary: Shape::Flag(true),
                ..said("go", None)
            },
            None,
        ),
        (
            "a compaction that a person typed",
            said(COMPACT, None),
            None,
        ),
        (
            "a compaction with what it is to keep",
            said(
                &COMPACT.replace("<command-args>", "<command-args>keep the plan"),
                None,
            ),
            None,
        ),
        ("a compaction that is done", said(COMPACTED, None), None),
        (
            "with a word after a compaction",
            said(&format!("{COMPACTED} go"), None),
            unknown,
        ),
        (
            "another command",
            said(&COMPACT.replace("compact", "model"), None),
            unknown,
        ),
        (
            "a compaction that a program sent",
            Fields {
                prompt_source: Shape::text("sdk"),
                ..said(COMPACTED, None)
            },
            unknown,
        ),
        (
            "a tool's result",
            Fields::said("p", tool, after, None),
            None,
        ),
        (
            "a subagent's",
            Fields {
                is_sidechain: Shape::Flag(true),
                ..said("go", None)
            },
            None,
        ),
        (
            "a queued person's",
            Fields::queued_at("p", "go", after, Some("human")),
            person,
        ),
        (
            "a queued peer's",
            Fields::queued_at("p", "go", after, Some("peer")),
            None,
        ),
        (
            "queued of no origin",
            Fields::queued_at("p", "go", after, None),
            unknown,
        ),
        (
            "the watch's wake",
            Fields {
                prompt_source: Shape::text("sdk"),
                ..said(&wake, None)
            },
            None,
        ),
        (
            "with a word after it",
            said(&format!("{wake} go"), None),
            unknown,
        ),
        (
            "a person's, the same words",
            said(&wake, Some("human")),
            person,
        ),
        ("before it", Fields::typed("p", "go", T - 1.0), None),
        (
            "queued before and written after",
            Fields::queued_at("p", "go", T - 1.0, Some("human")),
            None,
        ),
    ];
    for (name, prompt, want) in cases {
        fs::write(&path, &cut).expect("the transcript at its cut");
        company.say("dev-1", &[prompt]);
        match want {
            Some(want) => {
                assert_eq!(company.judged("dev-1"), (false, want.to_owned()), "{name}")
            }
            None => assert!(company.judged("dev-1").0, "{name}"),
        }
    }
}

#[test]
fn a_prompt_written_before_the_marker_is_before_it_whatever_its_time() {
    let mut company = Company::new();
    company.say("dev-1", &[Fields::typed("p", "go", T + 60.0)]);
    company.cut(&NINE);
    company.assert_goes_on("dev-1");
    company.restart("dev-1", &[Fields::typed("p", "go", T + 60.0)]);
    company.assert_goes_on("dev-1");
}

#[test]
fn the_newest_prompt_is_named_and_a_person_s_before_one_of_no_origin() {
    let company = Company::new();
    company.cut(&NINE);
    company.say(
        "dev-1",
        &[
            Fields::typed("a", "x", T + 60.0),
            Fields::typed("b", "x", T + 180.0),
            Fields::said("c", Shape::text("x"), T + 240.0, None),
        ],
    );
    assert!(
        company
            .judged("dev-1")
            .1
            .contains("a prompt came at 2026-11-25 14:08 UTC")
    );
    company.say(
        "dev-2",
        &[
            Fields::said("d", Shape::text("x"), T + 60.0, None),
            Fields::said("e", Shape::text("x"), T + 300.0, None),
            Fields::said("f", Shape::text("x"), T + 120.0, None),
        ],
    );
    assert!(
        company
            .judged("dev-2")
            .1
            .contains("origin came at 2026-11-25 14:10 UTC")
    );
}

#[test]
fn a_stop_stands_under_a_later_cut_until_a_person_s_words() {
    let mut company = Company::new();
    company.stop("dev-1", T);
    company.say(
        "dev-1",
        &[
            Fields::peer("peer", T + 10.0),
            Fields::typed("cmd", "<command-name>/compact</command-name>", T + 11.0),
            Fields::typed("rem", "<system-reminder>go on</system-reminder>", T + 12.0),
            Fields::said("sdk", Shape::text("go on"), T + 13.0, None),
            Fields::said("new", Shape::text("go on"), T + 14.0, Some("robot")),
        ],
    );
    company.cut_at(&NINE, T + 60.0, 0.01);
    company.assert_stops("dev-1", LINE, "alone");
    company.restart("dev-1", &[Fields::typed("owner", "go on", T + 20.0)]);
    company.assert_goes_on("dev-1");
}

#[test]
fn words_before_the_stop_do_not_end_it() {
    let company = Company::new();
    company.say("dev-1", &[Fields::typed("owner", "go on", T - 20.0)]);
    company.stop("dev-1", T);
    company.assert_stops("dev-1", LINE, "alone");
}

#[test]
fn the_newest_of_two_stops_is_named() {
    let company = Company::new();
    company.stop("dev-1", T);
    company.stop("dev-1", T + 120.0);
    company.assert_stops("dev-1", "2026-11-25 14:07 UTC", "alone");
    company.say("dev-1", &[Fields::typed("owner", "go on", T + 60.0)]);
    company.assert_stops("dev-1", "2026-11-25 14:07 UTC", "alone");
}

#[test]
fn an_older_stop_stands_beneath_a_newer_one_that_is_a_cut() {
    let company = Company::new();
    company.stop("dev-1", T);
    company.say("dev-1", &[Fields::typed("owner", "go on", T + 60.0)]);
    company.cut_at(&NINE, T + 120.0, 0.01);
    company.assert_goes_on("dev-1");
}

#[test]
fn it_waits_until_the_marker_is_five_seconds_old() {
    let company = Company::new();
    company.cut_at(&NINE, T, 0.0);
    let staff = company.staff(&[]);
    let kept = Reads::default();
    let early = staff.at(instant(T + 4.0), &kept);
    assert_eq!(early.settles("dev-1"), Company::seconds(1.0));
    assert!(
        early.stopped("dev-1").is_none(),
        "a marker is not judged before it settles"
    );
    let settled = staff.at(instant(T + 5.0), &kept);
    assert_eq!(settled.settles("dev-1"), Company::seconds(0.0));
    assert!(
        settled.judge("dev-1", str::to_owned).on,
        "a cut of the staff"
    );
}

#[test]
fn a_lift_ends_every_stop_before_it_and_none_after_it() {
    let company = Company::new();
    company.stop("dev-1", T);
    company.stop("dev-1", T + 30.0);
    let lifted = [("dev-1", instant(T + 60.0))];
    assert_eq!(
        company.judged_lifted("dev-1", &lifted),
        (
            true,
            format!("your stop at 2026-11-25 14:05 UTC was lifted by {OWNER}. {LOOK}")
        )
    );
    company.stop("dev-1", T + 90.0);
    let stop = company
        .staff(&lifted)
        .at(instant(LATER), &Reads::default())
        .stopped("dev-1");
    assert_eq!(Company::stands_from(stop), Some(instant(T + 90.0)));
}

#[test]
fn a_line_that_does_not_parse_stands_from_when_it_was_written() {
    let company = Company::new();
    company.raw(
        "dev-1",
        &format!(
            "{{\"type\":\"user\",\"x\":\"[Request interrupted by user]\",\"uuid\":\"{}\",\"timestamp\":\"{}\"\n",
            uid("x"),
            at(T),
        ),
    );
    let written = instant(T);
    let stopped = |lifted| {
        company
            .staff(&[("dev-1", lifted)])
            .at(instant(LATER), &Reads::default())
            .stopped("dev-1")
    };
    assert!(stopped(written - Company::seconds(60.0)).is_some());
    assert!(stopped(written + Company::seconds(60.0)).is_none());
    company.stop("dev-1", T + 120.0);
    assert!(matches!(
        stopped(written + Company::seconds(60.0)),
        Some(Stopped::By { at, others }) if at == instant(T + 120.0) && others.is_empty(),
    ));
    company.say("dev-1", &[Fields::typed("g", "later", T + 600.0)]);
    company.raw("dev-1", BROKEN);
    assert_eq!(
        Company::stands_from(stopped(written + Company::seconds(60.0))),
        Some(instant(T + 600.0))
    );
}

#[test]
fn a_lifted_line_that_does_not_parse_lets_the_member_go_on() {
    let company = Company::new();
    company.raw(
        "dev-1",
        &format!(
            "{{\"type\":\"user\",\"x\":\"[Request interrupted by user]\",\"uuid\":\"{}\",\"timestamp\":\"{}\"\n",
            uid("x"),
            at(T),
        ),
    );
    assert_eq!(
        company.judged("dev-1").1,
        format!(
            "cannot tell: a line of {}.jsonl does not parse; wait for {OWNER}",
            uid("c-dev-1")
        ),
    );
    let lifted = [("dev-1", instant(T + 60.0))];
    assert_eq!(
        company.judged_lifted("dev-1", &lifted),
        (
            true,
            format!("your stop that could not be read was lifted by {OWNER}. {LOOK}")
        ),
    );
    company.cut_at(&NINE, T + 120.0, 0.01);
    let (on, line) = company.judged_lifted("dev-1", &lifted);
    assert!(on && line.starts_with("cut at 14:"), "{line}");
}

#[test]
fn a_line_that_cannot_be_a_marker_stops_nothing() {
    let company = Company::new();
    company.raw(
        "dev-1",
        "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"tool_result\",\"content\":\"[Request interrupted by \
         user]\"}]\n",
    );
    assert!(company.stopped("dev-1").is_none());
}

#[test]
fn after_a_lifted_line_that_does_not_parse_prompts_still_count() {
    let company = Company::new();
    company.raw(
        "dev-1",
        &format!(
            "{{\"type\":\"user\",\"x\":\"[Request interrupted by user]\",\"uuid\":\"{}\",\"timestamp\":\"{}\"\n",
            uid("x"),
            at(T),
        ),
    );
    let lifted = [("dev-1", instant(T + 60.0))];
    let stopped = || {
        company
            .staff(&lifted)
            .at(instant(LATER), &Reads::default())
            .stopped("dev-1")
    };
    company.say("dev-1", &[Fields::typed("p", "wait for me", T + 90.0)]);
    assert!(
        company
            .judged_lifted("dev-1", &lifted)
            .1
            .starts_with("a prompt came at")
    );
    company.stop("dev-1", T + 120.0);
    assert!(stopped().is_some());
    company.say("dev-1", &[Fields::typed("p2", "go on", T + 180.0)]);
    assert!(stopped().is_none());
    company.raw(
        "dev-1",
        &format!(
            "{{\"type\":\"user\",\"uuid\":\"{}\",\"timestamp\":\"{}\",\"message\":\n",
            uid("y"),
            at(T + 240.0)
        ),
    );
    assert_eq!(
        company.judged_lifted("dev-1", &lifted).1,
        format!(
            "cannot tell: a line of {}.jsonl does not parse; wait for {OWNER}",
            uid("c-dev-1")
        ),
    );
}

#[test]
fn a_line_that_is_no_entry_or_from_before_since_is_read_alike() {
    let company = Company::new();
    company.raw(
        "dev-1",
        &format!(
            "{{\"type\":\"user\",\"x\":\"[Request interrupted by user]\",\"uuid\":\"{}\",\"timestamp\":\"{}\"\n",
            uid("old"),
            at(-60.0),
        ),
    );
    assert!(company.stopped("dev-1").is_none());
    let no_entry = Fields {
        kind: Shape::text("user"),
        message: Shape::object(Fields {
            content: Shape::text("[Request interrupted by user]"),
            ..Fields::default()
        }),
        ..Fields::default()
    };
    company.say("dev-1", &[Fields::typed("g", "later", T), no_entry]);
    let stop = company.stopped("dev-1").expect("a stop");
    assert_eq!(
        stop.line(str::to_owned),
        format!(
            "cannot tell whether a stop of yours stands: a line of {}.jsonl is no entry; wait for {OWNER}",
            uid("c-dev-1")
        ),
    );
    assert!(
        company
            .judged_lifted("dev-1", &[("dev-1", instant(T + 60.0))])
            .0
    );
}

#[test]
fn a_line_without_its_own_time_stands_from_the_entry_before_it() {
    let company = Company::new();
    company.say("dev-1", &[Fields::typed("g", "later", T)]);
    company.raw(
        "dev-1",
        "{\"type\":\"user\",\"message\":{\"content\":\"[Request interrupted by user",
    );
    company.say("dev-1", &[]);
    company.raw("dev-1", "]\"}}x\n");
    company.say("dev-1", &[Fields::typed("g", "after", T + 600.0)]);
    let written = instant(T);
    let stopped = |lifted| {
        company
            .staff(&[("dev-1", lifted)])
            .at(instant(LATER), &Reads::default())
            .stopped("dev-1")
    };
    assert!(
        stopped(written).is_some(),
        "a lift at the line's very time ends nothing"
    );
    assert!(stopped(written + Company::seconds(1.0)).is_none());
}

#[test]
fn a_line_without_its_own_time_is_dated_past_untimed_lines_and_never_before_since() {
    let company = Company::new();
    company.raw("dev-1", BROKEN);
    assert_eq!(
        Company::stands_from(company.stopped("dev-1")),
        Some(instant(600.0))
    );
    company.say("dev-1", &[Fields::typed("g", "later", T)]);
    let untimed = format!(
        "{{\"type\":\"file-history-snapshot\",\"snapshot\":{{\"timestamp\":\"{}\"}}}}\n",
        at(0.0)
    );
    company.raw("dev-1", &(untimed.repeat(80) + BROKEN));
    assert_eq!(
        Company::stands_from(company.stopped("dev-1")),
        Some(instant(T))
    );
}

#[test]
fn an_unreadable_line_stands_over_a_newer_cut_of_the_staff() {
    let company = Company::new();
    company.say("dev-1", &[Fields::typed("g", "later", T)]);
    company.raw("dev-1", BROKEN);
    company.cut_at(&NINE[..3], T + 100.0, 0.01);
    assert!(matches!(
        company.stopped("dev-1"),
        Some(Stopped::Unread { .. })
    ));
}

#[test]
fn a_lift_of_an_unread_line_must_follow_a_newer_cut() {
    let company = Company::new();
    company.say("dev-1", &[Fields::typed("g", "later", T)]);
    company.raw(
        "dev-1",
        &format!(
            "{{\"type\":\"user\",\"x\":\"[Request interrupted by user]\",\"uuid\":\"{}\",\"timestamp\":\"{}\"\n",
            uid("x"),
            at(T),
        ),
    );
    company.say("dev-1", &[Fields::cut("c", T + 600.0)]);
    assert_eq!(
        Company::stands_from(company.stopped("dev-1")),
        Some(instant(T + 600.0))
    );
}

#[test]
fn a_line_takes_its_own_time_over_a_nested_entry_s() {
    let company = Company::new();
    company.say("dev-1", &[Fields::typed("g", "later", T)]);
    let inner = format!(
        "{{\"uuid\":\"{}\",\"timestamp\":\"{}\"}}",
        "0".repeat(36),
        at(T - 600.0)
    );
    let own = format!(
        "\"uuid\":\"{}\",\"timestamp\":\"{}\"",
        "1".repeat(36),
        at(T + 120.0)
    );
    company.raw(
        "dev-1",
        &format!("{{\"type\":\"user\",\"message\":{{\"content\":[{inner},\"[Request interrupted by user]\"]}},{own},\"cut\":}}\n"),
    );
    let lifted = [("dev-1", instant(T + 60.0))];
    assert!(
        company
            .staff(&lifted)
            .at(instant(LATER), &Reads::default())
            .stopped("dev-1")
            .is_some()
    );
}

#[test]
fn a_line_cut_short_before_its_own_time_takes_no_nested_one() {
    let company = Company::new();
    company.say("dev-1", &[Fields::typed("g", "later", T + 120.0)]);
    let inner = format!(
        "{{\"uuid\":\"{}\",\"timestamp\":\"{}\"}}",
        "0".repeat(36),
        at(T - 600.0)
    );
    company.raw(
        "dev-1",
        &format!("{{\"type\":\"user\",\"message\":{{\"content\":[{inner},\"[Request interrupted by user]\"]"),
    );
    let lifted = [("dev-1", instant(T + 60.0))];
    assert!(
        company
            .staff(&lifted)
            .at(instant(LATER), &Reads::default())
            .stopped("dev-1")
            .is_some()
    );
}

#[test]
fn a_lifted_unreadable_line_dated_with_a_cut_gives_the_cut_s_word() {
    let company = Company::new();
    company.cut_at(&NINE[..3], T, 0.01);
    company.raw("dev-1", BROKEN);
    let found = company.marks("dev-1");
    let [.., unparsed, Mark::Cut(cut)] = found.as_slice() else {
        panic!("the marker last");
    };
    assert_eq!(unparsed.at(), cut.at);
}

#[test]
fn what_is_said_of_a_line_that_does_not_parse_holds_none_of_its_bytes() {
    let company = Company::new();
    let payload = "q7Zx-payload-Wk3v";
    company.say("dev-1", &[Fields::typed("g", "later", T)]);
    company.raw(
        "dev-1",
        &format!(
            "{{\"type\":\"user\",\"x\":\"[Request interrupted by user] {payload}\",\n"
        ),
    );
    let Some(Stopped::Unread { why, .. }) = company.stopped("dev-1") else {
        panic!("an unread stop");
    };
    let stop = company.stopped("dev-1").expect("a stop");
    let said = [
        why.to_string(),
        format!("{why:?}"),
        stop.line(str::to_owned),
        company.judged("dev-1").1,
    ];
    let line = format!("{payload}\"Request interrupted");
    for text in said {
        for piece in line.as_bytes().windows(4) {
            let piece = std::str::from_utf8(piece).expect("ascii");
            assert!(!text.contains(piece), "{text:?} holds {piece:?}");
        }
    }
}

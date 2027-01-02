//! Task log lines: the bytes a log holds, and the versions a reader refuses.
//!
//! `fixtures/event/every-kind.jsonl` is one line of every kind as the live logs hold it: field order, defaults and
//! escapes. A new kind adds its line; a line there never changes, since the logs keep it.

use std::collections::BTreeSet;

use co_core::{
    Became,
    Body,
    ChangeId,
    Decision,
    Event,
    EventError,
    Fix,
    RestsOn,
    Scope,
    Severity,
    ShapeAsked,
    Tags,
    Trigger,
    Verdict,
    json_lines,
};
use co_fixtures::{
    assert_alike,
    tasks::commit_id,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Edge {
    newer: String,
    unversioned: String,
    zero: String,
    unknown_kind: String,
    no_moment: String,
    no_session: String,
}

fn edge() -> Edge {
    toml::from_str(include_str!("../fixtures/event/edge.toml"))
        .expect("the fixture parses")
}

fn verdict(line: &str) -> Verdict {
    match Event::from_json(line)
        .expect("a line")
        .expect("a known kind")
        .body
    {
        Body::Verdict(v) => *v,
        other => panic!("not a verdict: {other:?}"),
    }
}

/// Breaks: read "none" as a proposal in any of the ways an answer writes it; or take a line from the middle for the last.
#[test]
fn a_shape_s_answer_proposes_what_its_last_line_names() {
    let proposes = |answer: Option<&str>| {
        let asked = ShapeAsked {
            row: "Core".into(),
            pr: None,
            head: None,
            answer: answer.map(str::to_owned),
            failed: None,
            seconds: 90,
        };
        asked.proposes().map(str::to_owned)
    };
    for none in [
        "Another main object: none",
        "`Another main object: none`\n",
        "**Another main object:** None.",
        "Another main object: the block; falls away: a rule\nThat is all.",
        "",
    ] {
        assert_eq!(proposes(Some(none)), None, "{none}");
    }
    assert_eq!(proposes(None), None);
    let block = "It is large.\n\n`Another main object: the block; falls away: a rule; costs: a day`\n";
    let object = "the block; falls away: a rule; costs: a day";
    assert_eq!(proposes(Some(block)).as_deref(), Some(object));
}

/// Every kind reads and comes back byte for byte: field order, defaults and escapes.
#[test]
fn each_kind_comes_back_as_written() {
    let text = include_str!("../fixtures/event/every-kind.jsonl");
    let lines = json_lines(text);
    assert_eq!(lines.len(), 88);
    for line in lines {
        let event = Event::from_json(line)
            .expect("reads")
            .expect("a known kind");
        assert_eq!(event.to_json().expect("writes"), line);
    }
}

/// Once a number is a change's first name, each record that may hold it does: the kinds that keep a link are those that
/// name a pull request of GitHub's. Break: forget a kind, and a part of a change's history stays under its link.
#[test]
fn each_record_that_may_hold_a_change_s_number_takes_it() {
    let number: ChangeId = "C-0001".parse().expect("a number");
    let mut kept = BTreeSet::new();
    for line in json_lines(include_str!("../fixtures/event/every-kind.jsonl")) {
        let event = Event::from_json(line)
            .expect("reads")
            .expect("a known kind");
        let kind = event.body.kind();
        let named = Event {
            body: event.body.by_first_name(|_| Some(number)),
            ..event
        };
        if named.to_json().expect("writes").contains("/pull/") {
            kept.insert(kind);
        }
    }
    let of_github = [
        "act-granted",
        "change-shown",
        "finished",
        "granted",
        "held",
        "merged",
        "outside",
        "push-counts",
        "reviews-judged",
    ];
    assert_eq!(kept, BTreeSet::from(of_github));
}

/// `fixtures/event/subjects.jsonl`: a verdict and a message on each form a subject has, and a grant on a release.
///
/// Break: write a push as `pushed:`, and its lines come back changed.
#[test]
fn each_form_of_a_subject_comes_back_as_written() {
    for line in json_lines(include_str!("../fixtures/event/subjects.jsonl")) {
        let event = Event::from_json(line)
            .expect("reads")
            .expect("a known kind");
        assert_eq!(event.to_json().expect("writes"), line);
    }
}

/// `fixtures/event/unnamed-roles.jsonl`: a verdict in a role that no settings name, and one in an empty role.
///
/// Break: refuse an empty text in `RoleKey`, and the second line does not read.
#[test]
fn a_verdict_in_a_role_no_settings_name_comes_back_as_written() {
    for line in json_lines(include_str!("../fixtures/event/unnamed-roles.jsonl")) {
        let event = Event::from_json(line)
            .expect("reads")
            .expect("a known kind");
        assert_eq!(event.to_json().expect("writes"), line);
    }
}

/// `fixtures/event/misnamed.jsonl`: a line of each kind that is on a pull request or another subject, with a link that
/// names none, and one for each commit a kind names, with a text that names none. Each is passed over, so the rest of its
/// log reads.
///
/// Break: refuse such a line as any other that does not read, and the first ends its log.
#[test]
fn a_line_whose_link_or_commit_names_nothing_is_passed_over() {
    for line in json_lines(include_str!("../fixtures/event/misnamed.jsonl")) {
        assert_alike!(Event::from_json(line).expect(line), None);
    }
}

/// A line of a newer format is refused, not read as this version would misread it.
#[test]
fn a_newer_version_is_refused() {
    match Event::from_json(&edge().newer) {
        Err(EventError::Newer { found }) => assert_eq!(found, Event::VERSION + 1),
        other => panic!("read a newer line: {other:?}"),
    }
}

/// A line without a version, or with one no co wrote, is refused.
#[test]
fn a_line_without_a_version_is_refused() {
    let edge = edge();
    for line in [edge.unversioned, edge.zero] {
        assert!(
            matches!(Event::from_json(&line), Err(EventError::Unversioned { .. })),
            "{line}"
        );
    }
}

/// A kind this version does not know is skipped: writers at newer commits share the log.
#[test]
fn an_unknown_kind_reads_as_none() {
    assert_alike!(
        Event::from_json(&edge().unknown_kind).expect("a line"),
        None
    );
}

/// A known kind without its session is refused.
#[test]
fn a_known_kind_without_its_session_is_refused() {
    assert!(matches!(
        Event::from_json(&edge().no_session),
        Err(EventError::Envelope {
            field: "session",
            ..
        })
    ));
}

/// A line of a known kind whose `at` is no moment in co's form is refused, naming its kind.
///
/// Break: read `at` with jiff's own parser, which takes a time to the minute with a `Z`.
#[test]
fn a_known_kind_at_no_moment_is_refused() {
    match Event::from_json(&edge().no_moment) {
        Err(EventError::At { kind, .. }) => assert_eq!(kind, "pinned"),
        other => panic!("read a line at no moment: {other:?}"),
    }
}

/// `fixtures/event/faulty.jsonl`: a verdict, a grant and a run, each with the empty text its line may have for a commit,
/// and another fault. The fault is told, not passed over.
///
/// Break: take the empty text for one that names nothing.
#[test]
fn a_line_with_no_commit_and_another_fault_is_refused() {
    let lines = json_lines(include_str!("../fixtures/event/faulty.jsonl"));
    assert_eq!(lines.len(), 3);
    for line in lines {
        Event::from_json(line).expect_err(line);
    }
}

/// `fixtures/event/unread-fields.jsonl`: verdicts as an older co wrote them, with the base branch, the pass, the run and
/// the sha256 of a since-run's diff, which nothing reads. They read as before, an empty base tip as none.
///
/// Break: read `base_sha` without `none_when_empty`, and a verdict with no base tip is passed over.
#[test]
fn a_verdict_with_fields_nothing_reads_reads_without_them() {
    let read: Vec<_> = json_lines(include_str!("../fixtures/event/unread-fields.jsonl"))
        .into_iter()
        .map(verdict)
        .map(|v| (v.decision, v.base_sha, v.since, v.since_bytes))
        .collect();
    assert_eq!(
        read,
        [
            (Decision::Approve, Some(commit_id("def")), None, 0),
            (Decision::Changes, None, None, 0),
            (Decision::Changes, None, Some(commit_id("0123")), 12),
        ]
    );
}

/// Breaks: read the first of several decisions alone; read none of several; or take a no for a yes.
#[test]
fn checks_say_of_each_decision_whether_it_covers_a_change() {
    let says = |checks: &[&str], id: &str| {
        let checks: Vec<String> =
            checks.iter().map(|check| (*check).to_owned()).collect();
        let id = id.parse().expect("an id");
        (Verdict::covers(&checks, id), Verdict::denies(&checks, id))
    };
    let two = ["build", "covers:P-0002", "covers:P-0003"];
    assert_eq!(says(&two, "P-0002"), (true, false));
    assert_eq!(says(&two, "P-0003"), (true, false));
    assert_eq!(says(&two, "P-0001"), (false, false));
    let noes = ["covers:P-0001", "not-covered:P-0002", "not-covered:P-0003"];
    assert_eq!(says(&noes, "P-0003"), (false, true));
    assert_eq!(says(&noes, "P-0001"), (true, false));
}

/// A `covers:` check names one decision id in the form the ledger writes it; a check of another kind is not read.
#[test]
fn a_covers_check_names_one_decision_id() {
    let named = ["covers:P-0002", "covers:P-12345"];
    let misnamed = [
        "covers:",
        "covers:P-42",
        "covers:P-00427",
        "covers:P-0000",
        "covers:the drop",
        "covers:p-0427",
        "covers:P-0427x",
        "covers:P-٠١٢٣",
        "covers: P-0002",
        "covers:P-0002,P-0003",
        "covers:P-0002\n",
    ];
    let covers = |check: &str, id: &str| {
        let id = id.parse().expect("an id");
        Verdict::covers(&["build".to_owned(), check.to_owned()], id)
    };
    for check in named {
        let id = check.strip_prefix(Verdict::COVERS).expect("the word");
        assert!(covers(check, id), "{check}");
    }
    for check in misnamed.into_iter().chain(["P-0002", "cover:P-0001"]) {
        for id in ["P-0001", "P-0002", "P-0042", "P-0427", "P-12345"] {
            assert!(!covers(check, id), "{check:?}: {id}");
        }
    }
}

/// `fixtures/event/typed.jsonl`: two verdicts as the live logs hold them, a typed review of the whole change and a
/// since-read. Every key reads, `findings` in the order the thread numbers them.
#[test]
fn a_typed_verdict_reads_its_findings_and_what_it_read() {
    let lines = json_lines(include_str!("../fixtures/event/typed.jsonl"));
    let [whole, since] = [lines[0], lines[1]].map(verdict);
    assert_eq!(
        whole.findings,
        [
            Tags {
                place: "src/a.rs:12".into(),
                severity: None,
                mend: None,
                goes_out: None,
                trigger: Trigger::Realistic,
                fix: Fix::Small,
                rule: "D-122".into(),
                text: "A finding.\nIts second line.".into(),
            },
            Tags {
                place: "src/b.rs:3".into(),
                severity: None,
                mend: None,
                goes_out: None,
                trigger: Trigger::Crafted,
                fix: Fix::Costly,
                rule: "none".into(),
                text: String::new(),
            },
        ]
    );
    assert_eq!((whole.read, whole.since_base), (Some(Scope::Whole), None));
    assert_eq!(
        (
            since.findings.len(),
            since.read,
            since.since_base,
            since.since_bytes
        ),
        (0, Some(Scope::Since), Some(commit_id("abc")), 12)
    );
}

/// The typed keys are written after `base_sha`, each only while it holds more than its default, so a verdict without them
/// writes the line it wrote before (`each_kind_comes_back_as_written`).
#[test]
fn a_typed_verdict_writes_its_findings_and_reads_back_equal() {
    let line = r#"{"v":1,"at":"2026-12-17T10:00:00+00:00","kind":"verdict","session":"local_s","subject":"https://github.com/o/r/pull/1","sha":"abc0000000000000000000000000000000000000","role":"developer","decision":"changes","checks":[],"note":"","required":[],"name":"","base_sha":"def0000000000000000000000000000000000000","findings":[{"where":"src/a.rs:12","trigger":"realistic","fix":"small","rule":"D-122","text":"A finding."}],"read":"since","since_base":"abc0000000000000000000000000000000000000","since_bytes":12}"#;
    let event = Event::from_json(line)
        .expect("reads")
        .expect("a known kind");
    assert_eq!(event.to_json().expect("writes"), line);
}

/// Breaks: rename a word that the store holds; or say of an older verdict, which names none, what it rests on.
#[test]
fn a_verdict_says_what_it_rests_on_and_an_older_one_nothing() {
    let older = r#"{"v":1,"at":"2026-12-17T10:00:00+00:00","kind":"verdict","session":"local_s","subject":"https://github.com/o/r/pull/1","sha":"abc0000000000000000000000000000000000000","role":"developer","decision":"approve"}"#;
    let given = verdict(older);
    assert_eq!((given.rests_on, given.basis()), (None, ""));
    for (word, rests_on) in [
        ("whole", RestsOn::Whole),
        ("summary", RestsOn::Summary),
        ("part", RestsOn::Part),
    ] {
        let line = older.replace("\"}", &format!("\",\"rests_on\":\"{word}\"}}"));
        let given = verdict(&line);
        assert_eq!(given.rests_on, Some(rests_on));
        assert_eq!(given.basis().is_empty(), rests_on == RestsOn::Whole);
    }
}

/// `fixtures/event/judged.jsonl`: a verdict that names a finding of each severity and says what ended each of four earlier
/// ones.
///
/// Break: rename a severity or an end, and the lines of the store read no more.
#[test]
fn a_verdict_says_how_severe_its_findings_are_and_what_ended_earlier_ones() {
    let line = json_lines(include_str!("../fixtures/event/judged.jsonl"))[0];
    let given = verdict(line);
    let severities: Vec<Option<Severity>> =
        given.findings.iter().map(|one| one.severity).collect();
    assert_eq!(
        severities,
        [Severity::High, Severity::Medium, Severity::Low].map(Some)
    );
    let became: Vec<Became> = given.judged.iter().map(|one| one.became.clone()).collect();
    assert_eq!(
        became,
        [
            Became::Fixed,
            Became::Withdrawn("I misread the line.".to_owned()),
            Became::Wrong("M-0007".to_owned()),
            Became::Decided("P-0001".parse().expect("an id")),
        ]
    );
    let event = Event::from_json(line)
        .expect("reads")
        .expect("a known kind");
    assert_eq!(event.to_json().expect("writes"), line);
}

/// Break: print a tag in another word than the findings file writes it.
#[test]
fn each_tag_of_a_finding_prints_as_the_file_writes_it() {
    assert_eq!(
        [
            Trigger::Realistic.to_string(),
            Trigger::Crafted.to_string(),
            Fix::Small.to_string(),
            Fix::Costly.to_string(),
            Severity::High.to_string(),
            Severity::Medium.to_string(),
            Severity::Low.to_string(),
        ],
        [
            "realistic",
            "crafted",
            "small",
            "costly",
            "high",
            "medium",
            "low"
        ]
    );
}

/// A finding without `text` reads it empty.
#[test]
fn a_finding_without_its_text_reads_it_empty() {
    let line = r#"{"v":1,"at":"2026-12-17T10:00:00+00:00","kind":"verdict","session":"local_s","subject":"https://github.com/o/r/pull/1","sha":"abc0000000000000000000000000000000000000","role":"developer","decision":"approve","findings":[{"where":"src/a.rs:12","trigger":"crafted","fix":"costly","rule":"none"}],"read":"whole"}"#;
    assert_eq!(
        verdict(line)
            .findings
            .iter()
            .map(|f| f.text.as_str())
            .collect::<Vec<_>>(),
        [""]
    );
}

/// A typed verdict's line comes back byte for byte: the key order and the sparse `findings`, `read`, `since_base` and
/// `since_bytes`.
#[test]
fn a_typed_line_comes_back_as_written() {
    for line in json_lines(include_str!("../fixtures/event/typed.jsonl")) {
        let event = Event::from_json(line)
            .expect("reads")
            .expect("a known kind");
        assert_eq!(event.to_json().expect("writes"), line);
    }
}

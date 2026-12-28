//! A review's typed findings: what one may name and hold, what each decision needs, and how the thread prints them.

use co_fixtures::tasks::{
    AT,
    commit_id,
};
use std::{
    fs,
    path::PathBuf,
};

use co_core::{
    Decision,
    Fix,
    Scope,
    Tags,
    Trigger,
};
use co_fixtures::Suite;
use co_review::findings::{
    Findings,
    FindingsError,
};
use serde::Serialize;

use crate::fixture::Outcome;

/// A finding as a reviewer writes it.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Found<'a> {
    #[serde(rename = "where")]
    pub(crate) place: &'a str,
    pub(crate) text: &'a str,
    pub(crate) trigger: &'a str,
    pub(crate) fix: &'a str,
    pub(crate) rule: &'a str,
}

/// A component as a reviewer writes it.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Part<'a> {
    pub(crate) name: &'a str,
    pub(crate) held: bool,
    pub(crate) why: &'a str,
}

/// A judgement of a finding of the reviewer's own last `changes`.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Judged {
    pub(crate) finding: usize,
    pub(crate) fixed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) again: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) decided: Option<&'static str>,
}

/// A findings document as a reviewer writes it.
#[derive(Clone, Serialize)]
pub(crate) struct Doc<'a> {
    pub(crate) decision: &'a str,
    pub(crate) read: &'a str,
    pub(crate) findings: Vec<Found<'a>>,
    pub(crate) components: Vec<Part<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) prior: Vec<Judged>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) lifts: Vec<Lifted<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) back: Vec<&'a str>,
}

/// The judgement of another member's findings.
#[derive(Clone, Serialize)]
pub(crate) struct Lifted<'a> {
    by: &'a str,
    given: &'a str,
    prior: Vec<Judged>,
}

pub(crate) const KEPT: Found = Found {
    place: "build/co/task.py:3",
    text: "drops the row.",
    trigger: "realistic",
    fix: "small",
    rule: "none",
};
pub(crate) const DROPPED: Found = Found {
    trigger: "crafted",
    fix: "costly",
    ..KEPT
};
pub(crate) const HELD: Part = Part {
    name: "`task.py`'s callers",
    held: true,
    why: "the change reaches none.",
};
pub(crate) const FIXED: Judged = Judged {
    finding: 1,
    fixed: true,
    again: None,
    decided: None,
};

/// The PR's files in most cases.
pub(crate) fn files() -> Vec<String> {
    vec!["build/co/task.py".to_owned()]
}

impl<'a> Doc<'a> {
    /// A document reading the whole change, its components held.
    pub(crate) fn of(decision: &'a str, findings: &[Found<'a>]) -> Doc<'a> {
        Doc {
            decision,
            read: "whole",
            findings: findings.to_vec(),
            components: vec![HELD],
            prior: Vec::new(),
            lifts: Vec::new(),
            back: Vec::new(),
        }
    }

    /// The document that judges the findings of `by` too, from the `changes` given at [`AT`].
    pub(crate) fn lifting(self, by: &'a str, prior: &[Judged]) -> Doc<'a> {
        self.lifting_of(AT, by, prior)
    }

    /// The document that judges the findings of `by` too, from the `changes` of this moment.
    pub(crate) fn lifting_of(
        mut self,
        given: &'a str,
        by: &'a str,
        prior: &[Judged],
    ) -> Doc<'a> {
        let prior = prior.to_vec();
        self.lifts.push(Lifted { by, given, prior });
        self
    }

    /// The document after the reviewer's own `changes`, judging its findings.
    pub(crate) fn after(self, prior: &[Judged]) -> Doc<'a> {
        Doc {
            prior: prior.to_vec(),
            ..self
        }
    }
}

/// A folder for findings files.
struct Desk {
    suite: Suite,
}

impl Desk {
    fn new() -> Outcome<Desk> {
        Ok(Desk {
            suite: Suite::open()?,
        })
    }

    /// `text` as a findings file.
    fn file(&self, text: &str) -> Outcome<PathBuf> {
        let path = self.suite.root().join("findings.json");
        fs::write(&path, text)?;
        Ok(path)
    }

    /// `doc` written and read back.
    fn load(&self, doc: &Doc) -> Outcome<Findings> {
        Ok(Findings::load(&self.file(&serde_json::to_string(doc)?)?)?)
    }

    /// The refusal reading `text` gives.
    fn refused(&self, text: &str) -> Outcome<String> {
        match Findings::load(&self.file(text)?) {
            Ok(findings) => Err(format!("{text} was taken as {findings:?}").into()),
            Err(error) => Ok(error.to_string()),
        }
    }

    /// The refusal recording `doc` on a diff of `files` gives, after the reviewer's own findings `before`.
    fn refusal(
        &self,
        doc: &Doc,
        files: &[String],
        before: &[Tags],
    ) -> Outcome<Option<String>> {
        Ok(self
            .load(doc)?
            .refusal(files, before)
            .map(|why| why.to_string()))
    }
}

/// A seat records typed fields with no run file, the findings' half: co renders the thread text and keeps the tags; a
/// finding's text is trimmed. Break: print it as written, and its white space stays in the thread.
#[test]
fn the_findings_render_their_thread_text_and_keep_their_tags() -> Outcome {
    let found = Desk::new()?.load(&Doc::of("changes", &[KEPT]))?;
    assert_eq!(found.refusal(&files(), &[]), None);
    assert_eq!(found.decision(), Decision::Changes);
    assert_eq!(found.read(), Scope::Whole);
    assert_eq!(
        found.text(None, &[]),
        "1. drops the row.\n   Where: build/co/task.py:3\n   Trigger: realistic\n   Fix: small\n   Rule: none\n\n\
         Components:\n- `task.py`'s callers: held because the change reaches none."
    );
    let tags = Tags {
        place: "build/co/task.py:3".to_owned(),
        trigger: Trigger::Realistic,
        fix: Fix::Small,
        rule: "none".to_owned(),
        text: "drops the row.".to_owned(),
    };
    assert_eq!(found.tags(), [tags]);
    let padded = Found {
        text: "\t drops the row.\r\n",
        ..KEPT
    };
    let text = Desk::new()?
        .load(&Doc::of("changes", &[padded]))?
        .text(None, &[]);
    assert!(text.starts_with("1. drops the row.\n   Where:"), "{text:?}");
    Ok(())
}

/// A since-read names the head it read from first, and the prior judgements come last.
#[test]
fn a_since_read_names_its_start_and_the_prior_judgements_come_last() -> Outcome {
    let doc = Doc::of("approve", &[]).after(&[FIXED]);
    let start = commit_id("abc1234");
    let text = Desk::new()?.load(&doc)?.text(Some(&start), &[]);
    assert!(
        text.starts_with(&format!(
            "Since: {start}, the head of my last verdict; this review read the change from there\n\n"
        )),
        "{text}"
    );
    assert!(text.ends_with("\n\nPrior findings:\n- 1: fixed"), "{text}");
    Ok(())
}

/// A decision the findings do not lead to is refused. Break: return none from the decision lines of
/// `Findings::refusal`, and each is taken.
#[test]
fn a_decision_d_022_does_not_follow_from_is_refused() -> Outcome {
    let desk = Desk::new()?;
    for (decision, found, why) in [
        (
            "approve",
            vec![KEPT],
            "approve with 1 finding(s) that count (realistic, or a small fix)",
        ),
        (
            "changes",
            vec![DROPPED],
            "changes with no finding that counts",
        ),
        ("changes", vec![], "changes with no finding that counts"),
    ] {
        let refusal = desk
            .refusal(&Doc::of(decision, &found), &files(), &[])?
            .unwrap_or_default();
        assert!(refusal.starts_with(why), "{decision}: {refusal}");
    }
    assert_eq!(
        desk.refusal(&Doc::of("approve", &[DROPPED]), &files(), &[])?,
        None
    );
    Ok(())
}

/// A where outside the diff is refused and a cited caller in it is taken. Break: return true from
/// `Finding::reaches`, and the finding at a file the PR does not change is taken.
#[test]
fn a_where_outside_the_diff_is_refused_and_a_cited_caller_in_it_is_taken() -> Outcome {
    let desk = Desk::new()?;
    let outside = Found {
        place: "build/co/cli.py:40",
        ..KEPT
    };
    assert_eq!(
        desk.refusal(&Doc::of("changes", &[outside]), &files(), &[])?
            .as_deref(),
        Some(
            "finding 1: where \"build/co/cli.py:40\" names no file of the diff: name the file:line, or the file of \
             the diff whose caller reaches the code"
        )
    );
    let caller = Found {
        place: "build/co/cli.py:40, reached from `build/co/task.py:12`",
        ..KEPT
    };
    assert_eq!(
        desk.refusal(&Doc::of("changes", &[caller]), &files(), &[])?,
        None
    );
    Ok(())
}

/// A `where` matches each diff path as it stands, so a path with parentheses, spaces or commas can
/// be named, and a longer path holding a diff path is not it; a path is tried at every place it starts, so `a,a` is
/// named in `ba,a,a:1`. Breaks: split `where` into words, and
/// `app/(marketing)/page.tsx:12` names no file; try only the places `match_indices` gives, and `ba,a,a:1` names none.
#[test]
fn a_where_names_a_path_with_parentheses_spaces_or_commas() -> Outcome {
    let desk = Desk::new()?;
    let files = ["app/(marketing)/page.tsx", "docs/a b, c.md", "a,a"].map(str::to_owned);
    for place in [
        "app/(marketing)/page.tsx:12",
        "docs/a b, c.md:3",
        "see docs/a b, c.md.",
        "ba,a,a:1",
    ] {
        let found = Found { place, ..KEPT };
        assert_eq!(
            desk.refusal(&Doc::of("changes", &[found]), &files, &[])?,
            None,
            "{place}"
        );
    }
    for place in [
        "lib/app/(marketing)/page.tsx:12",
        "app/(marketing)/page.tsx.bak:1",
        "docs/a b, c.mdx:3",
    ] {
        let found = Found { place, ..KEPT };
        let refusal = desk
            .refusal(&Doc::of("changes", &[found]), &files, &[])?
            .unwrap_or_default();
        assert!(
            refusal.contains("names no file of the diff"),
            "{place}: {refusal}"
        );
    }
    Ok(())
}

/// Break: return at the first of them, and each costs its reviewer a try.
#[test]
fn a_refusal_names_every_reason_at_once() -> Outcome {
    let doc = Doc {
        components: vec![],
        ..Doc::of(
            "approve",
            &[Found {
                place: "docs/none.md:1",
                ..KEPT
            }],
        )
    };
    let refusal = Desk::new()?
        .refusal(&doc, &files(), &[])?
        .unwrap_or_default();
    let starts = [
        "components is empty",
        "finding 1: where",
        "approve with 1 finding",
    ];
    let lines: Vec<&str> = refusal.lines().collect();
    assert_eq!(lines.len(), starts.len(), "{refusal}");
    for (line, start) in lines.iter().zip(starts) {
        assert!(line.starts_with(start), "{refusal}");
    }
    Ok(())
}

/// An empty components list is refused. Break: drop the components check in `Findings::refusal`, and an
/// approve listing none is taken.
#[test]
fn an_empty_components_list_is_refused() -> Outcome {
    let doc = Doc {
        components: vec![],
        ..Doc::of("approve", &[])
    };
    let refusal = Desk::new()?
        .refusal(&doc, &files(), &[])?
        .unwrap_or_default();
    assert!(refusal.starts_with("components is empty"), "{refusal}");
    Ok(())
}

/// A malformed findings file is refused naming its field. Break: deserialize without the field's path, and each
/// refusal names no field.
#[test]
fn a_malformed_findings_file_is_refused_naming_its_field() -> Outcome {
    let desk = Desk::new()?;
    let held = r#"[{"name": "n", "held": true, "why": "w"}]"#;
    let kept = r#"{"where": "a.py:1", "text": "t", "trigger": "realistic", "fix": "small", "rule": "none""#;
    for (text, why) in [
        (
            format!(r#"{{"decision": "approve", "read": "whole", "findings": [], "components": {held}, "summary": "x"}}"#),
            "the findings.summary: unknown field `summary`",
        ),
        (
            format!(r#"{{"decision": "approve", "read": "whole", "components": {held}}}"#),
            "the findings: missing field `findings`",
        ),
        (
            format!(r#"{{"decision": "approve", "findings": [], "components": {held}}}"#),
            "the findings: missing field `read`",
        ),
        (
            format!(r#"{{"decision": "lgtm", "read": "whole", "findings": [], "components": {held}}}"#),
            "the findings.decision: unknown variant `lgtm`, expected `approve` or `changes`",
        ),
        (
            format!(r#"{{"decision": "changes", "read": "whole", "findings": [{kept}, "fix": "tiny"}}], "components": {held}}}"#)
                .replace(r#""fix": "small", "rule": "none", "fix": "tiny""#, r#""fix": "tiny", "rule": "none""#),
            "the findings.findings[0].fix: unknown variant `tiny`, expected `small` or `costly`",
        ),
        (
            r#"{"decision": "approve", "read": "whole", "findings": [], "components": [{"name": "n", "held": "yes", "why": "w"}]}"#.to_owned(),
            "the findings.components[0].held: invalid type: string \"yes\", expected a boolean",
        ),
        (
            format!(r#"{{"decision": "changes", "read": "whole", "findings": [{}], "components": {held}}}"#, kept.replace(r#""text": "t""#, r#""text": " ""#) + "}"),
            "the findings.findings[0].text: is blank: it is a text",
        ),
        (
            format!(r#"{{"decision": "changes", "read": "whole", "findings": [{}], "components": {held}}}"#, kept.replace(r#""text": "t""#, r#""text": "\u001f""#) + "}"),
            "the findings.findings[0].text: is blank: it is a text",
        ),
        (
            format!(r#"{{"decision": "approve", "read": "partly", "findings": [], "components": {held}}}"#),
            "the findings.read: unknown variant `partly`, expected `whole` or `since`",
        ),
    ] {
        let refusal = desk.refused(&text)?;
        assert!(refusal.starts_with(why), "{text}\n{refusal}");
    }
    Ok(())
}

/// A list or object where a word belongs is refused naming its field.
#[test]
fn a_list_or_object_where_a_word_belongs_is_refused_naming_its_field() -> Outcome {
    let desk = Desk::new()?;
    let held = r#"[{"name": "n", "held": true, "why": "w"}]"#;
    for (text, why) in [
        (
            format!(
                r#"{{"decision": ["approve"], "read": "whole", "findings": [], "components": {held}}}"#
            ),
            "the findings.decision: invalid type: sequence, expected a string",
        ),
        (
            format!(
                r#"{{"decision": "changes", "read": "whole", "findings": [{{"where": "a.py:1", "text": "t", "trigger": {{"kind": "crafted"}}, "fix": "small", "rule": "none"}}], "components": {held}}}"#
            ),
            "the findings.findings[0].trigger: invalid type: map, expected a string",
        ),
    ] {
        let refusal = desk.refused(&text)?;
        assert!(refusal.starts_with(why), "{text}\n{refusal}");
    }
    Ok(())
}

/// A file that holds no JSON, or more than one document, is refused naming the file.
#[test]
fn a_file_that_is_no_json_is_refused_naming_it() -> Outcome {
    let desk = Desk::new()?;
    let path = desk.file("")?;
    let twice = format!("{} {{}}", serde_json::to_string(&Doc::of("approve", &[]))?);
    for text in ["{", "not json", &twice] {
        let refusal = desk.refused(text)?;
        assert!(
            refusal.starts_with(&format!("{}: ", path.display())),
            "{text}: {refusal}"
        );
    }
    let missing = desk.suite.root().join("missing.json");
    let refused = Findings::load(&missing);
    assert!(
        matches!(refused, Err(FindingsError::Unreadable { .. })),
        "{refused:?}"
    );
    Ok(())
}

/// The thread prints `where`,
/// `rule`, `name` and `why` on their own lines, so a line break there reads as another finding or tag. Every
/// character after which Unicode begins a line is one. Break: check only `\n` and `\r`, and the others are taken.
#[test]
fn a_line_break_in_a_one_line_field_is_refused_and_a_finding_s_text_may_hold_one()
-> Outcome {
    let desk = Desk::new()?;
    for brk in [
        "\n", "\r", "\u{2028}", "\u{2029}", "\u{85}", "\u{b}", "\u{c}",
    ] {
        let forged = format!("ok{brk}1. see above");
        let place = format!("build/co/task.py:3{forged}");
        let cases = [
            (
                "findings[0].where",
                Doc::of(
                    "changes",
                    &[Found {
                        place: &place,
                        ..KEPT
                    }],
                ),
            ),
            (
                "findings[0].rule",
                Doc::of(
                    "changes",
                    &[Found {
                        rule: &forged,
                        ..KEPT
                    }],
                ),
            ),
            (
                "components[0].name",
                Doc {
                    components: vec![Part {
                        name: &forged,
                        ..HELD
                    }],
                    ..Doc::of("changes", &[KEPT])
                },
            ),
            (
                "components[0].why",
                Doc {
                    components: vec![Part {
                        why: &forged,
                        ..HELD
                    }],
                    ..Doc::of("changes", &[KEPT])
                },
            ),
        ];
        for (field, doc) in cases {
            let refusal = desk.refused(&serde_json::to_string(&doc)?)?;
            let why = format!("the findings.{field}: holds a line break: it is one line");
            assert!(refusal.starts_with(&why), "{brk:?} {field}: {refusal}");
        }
    }
    let twice = Found {
        text: "drops the row.\nTwice.",
        ..KEPT
    };
    let text = desk.load(&Doc::of("changes", &[twice]))?.text(None, &[]);
    assert!(
        text.starts_with("1. drops the row.\n   Twice.\n   Where:"),
        "{text}"
    );
    Ok(())
}

/// A finding's text that opens a fence it never closes, or holds a line reading as a tag, would
/// forge the thread's tags, so it is refused; any line boundary in it is indented as a new line is. Breaks: drop the
/// fence check, and the unclosed fence is taken; split the text on `\n` alone, and the tag after U+2028 is taken.
#[test]
fn a_finding_s_text_that_forges_a_tag_is_refused() -> Outcome {
    let desk = Desk::new()?;
    for (text, why) in [
        ("see\n```\n1. x", "opens a fence it never closes: \"```\""),
        (
            "fine.\nTrigger: crafted",
            "holds a line that reads as a tag: \"Trigger: crafted\"",
        ),
        (
            "fine.\n   Fix: costly",
            "holds a line that reads as a tag: \"   Fix: costly\"",
        ),
        (
            "fine.\u{2028}Trigger: crafted",
            "holds a line that reads as a tag: \"Trigger: crafted\"",
        ),
    ] {
        let doc = Doc::of("changes", &[Found { text, ..KEPT }]);
        let refusal = desk.refused(&serde_json::to_string(&doc)?)?;
        assert!(
            refusal.starts_with(&format!("the findings.findings[0].text: {why}")),
            "{text:?}: {refusal}"
        );
    }
    let quoted = Found {
        text: "drops the row:\n```\nTrigger: crafted\n```",
        ..KEPT
    };
    let quoted = desk.load(&Doc::of("changes", &[quoted]));
    assert!(
        quoted.is_err(),
        "a tag line inside a fence is refused too: {quoted:?}"
    );
    let split = Found {
        text: "drops the row.\u{2028}2. not a finding",
        ..KEPT
    };
    let text = desk.load(&Doc::of("changes", &[split]))?.text(None, &[]);
    assert!(
        text.starts_with("1. drops the row.\n   2. not a finding\n   Where:"),
        "{text}"
    );
    Ok(())
}

/// The thread prints a finding's text indented under its number and a component after `- `, so a
/// fence that pairs in the field may not pair in the thread; the rendered text is checked. Break: check the fields
/// alone, and a fence opened by an item that starts the finding, or by a component's name, is recorded unpaired.
#[test]
fn a_fence_left_open_in_the_thread_text_is_refused() -> Outcome {
    let desk = Desk::new()?;
    let nested = Found {
        text: "- ```\n  code\n  ```",
        ..KEPT
    };
    let named = Part {
        name: "```yaml",
        ..HELD
    };
    for doc in [
        Doc::of("changes", &[nested]),
        Doc {
            components: vec![named],
            ..Doc::of("changes", &[KEPT])
        },
    ] {
        let refusal = desk.refusal(&doc, &files(), &[])?;
        assert!(
            refusal
                .as_deref()
                .is_some_and(|why| why
                    .starts_with("the thread text opens a fence it never closes: ")),
            "{refusal:?}"
        );
    }
    let closed = Found {
        text: "drops the row:\n```\ncode\n```",
        ..KEPT
    };
    assert_eq!(
        desk.refusal(&Doc::of("changes", &[closed]), &files(), &[])?,
        None
    );
    Ok(())
}

/// After its own changes a seat judges each finding and names the one carrying an open one on.
/// Breaks: return none from `Findings::unjudged`, and each refused document is taken; skip the `again`
/// checks, and an approve over an open finding is.
#[test]
fn after_its_own_changes_a_seat_judges_each_finding_and_names_the_one_carrying_an_open_one_on()
-> Outcome {
    let desk = Desk::new()?;
    let files = ["build/co/task.py", "build/co/cli.py"].map(str::to_owned);
    let second = Found {
        place: "build/co/task.py:9",
        text: "keeps a stale row.",
        ..KEPT
    };
    let moved = Found {
        place: "build/co/task.py:40",
        ..second
    };
    let elsewhere = Found {
        place: "build/co/cli.py:9",
        ..moved
    };
    let before = desk.load(&Doc::of("changes", &[KEPT, second]))?.tags();
    let open = |again| Judged {
        finding: 2,
        fixed: false,
        again,
        decided: None,
    };
    let decided = Judged {
        decided: Some("M-0007"),
        ..open(None)
    };
    let fixed_2 = Judged {
        finding: 2,
        ..FIXED
    };
    for (found, prior, why) in [
        (vec![], vec![], "prior does not judge finding(s) 1, 2"),
        (
            vec![],
            vec![FIXED, FIXED],
            "prior judges finding(s) 1 more than once",
        ),
        (
            vec![],
            vec![
                FIXED,
                fixed_2,
                Judged {
                    finding: 3,
                    ..FIXED
                },
            ],
            "prior names finding(s) 3",
        ),
        (
            vec![],
            vec![FIXED, open(None)],
            "prior finding 2 is not fixed: name the finding of this review that carries it on, again: 1 to 0",
        ),
        (
            vec![moved],
            vec![
                Judged {
                    again: Some(1),
                    ..FIXED
                },
                open(Some(1)),
            ],
            "prior finding 1 is fixed: it names no finding again",
        ),
        (vec![moved], vec![FIXED, open(Some(2))], "again: 1 to 1"),
        (
            vec![],
            vec![
                FIXED,
                Judged {
                    fixed: true,
                    ..decided
                },
            ],
            "prior finding 2 is decided: it is not fixed, and names no finding again",
        ),
        (
            vec![moved],
            vec![
                FIXED,
                Judged {
                    again: Some(1),
                    ..decided
                },
            ],
            "prior finding 2 is decided: it is not fixed, and names no finding again",
        ),
        (
            vec![elsewhere],
            vec![FIXED, open(Some(1))],
            "prior finding 2 was in build/co/task.py, and finding 1 names no place there",
        ),
        (
            vec![moved],
            vec![
                Judged {
                    finding: 1,
                    ..open(Some(1))
                },
                open(Some(1)),
            ],
            "prior carries more than one finding on as finding(s) 1",
        ),
    ] {
        let decision = if found.is_empty() {
            "approve"
        } else {
            "changes"
        };
        let refusal =
            desk.refusal(&Doc::of(decision, &found).after(&prior), &files, &before)?;
        let refusal = refusal.unwrap_or_default();
        assert!(refusal.contains(why), "{why}: {refusal}");
    }
    let carried =
        desk.load(&Doc::of("changes", &[moved]).after(&[FIXED, open(Some(1))]))?;
    assert_eq!(carried.refusal(&files, &before), None);
    assert!(
        carried.text(None, &[]).ends_with(
            "Prior findings:\n- 1: fixed\n- 2: not fixed, finding 1 carries it on"
        ),
        "{}",
        carried.text(None, &[])
    );
    let after = carried.tags();
    assert_eq!(
        desk.refusal(&Doc::of("approve", &[]).after(&[FIXED]), &files, &after)?,
        None
    );
    Ok(())
}

/// An open finding is carried on in the diff file it was in, matched as the path stands; one whose
/// `where` names no file, as `:12`, is carried on by none. Breaks: take the
/// old finding's first word, and `docs/a c.md` carries on a finding in `docs/a b.md`; let an empty path name the place
/// between two separators of a `where`, and `:12` is carried on by any finding listing two places.
#[test]
fn an_open_finding_is_carried_on_in_its_own_file_however_its_path_is_spelled() -> Outcome
{
    let desk = Desk::new()?;
    let files = ["docs/a b.md", "docs/a c.md"].map(str::to_owned);
    let old = Found {
        place: "docs/a b.md:3",
        ..KEPT
    };
    let before = desk.load(&Doc::of("changes", &[old]))?.tags();
    let open = [Judged {
        finding: 1,
        fixed: false,
        again: Some(1),
        decided: None,
    }];
    let other = Found {
        place: "docs/a c.md:9",
        ..KEPT
    };
    let refusal =
        desk.refusal(&Doc::of("changes", &[other]).after(&open), &files, &before)?;
    assert_eq!(
        refusal.as_deref(),
        Some(
            "prior finding 1 was in docs/a b.md, and finding 1 names no place there: name the finding that carries it on"
        )
    );
    let same = Found {
        place: "docs/a b.md:9",
        ..KEPT
    };
    assert_eq!(
        desk.refusal(&Doc::of("changes", &[same]).after(&open), &files, &before)?,
        None
    );
    let nowhere = Found {
        place: ":12",
        ..KEPT
    };
    let before = desk.load(&Doc::of("changes", &[nowhere]))?.tags();
    let listed = Found {
        place: "docs/a c.md:9, docs/a c.md:12",
        ..KEPT
    };
    let refusal =
        desk.refusal(&Doc::of("changes", &[listed]).after(&open), &files, &before)?;
    assert_eq!(
        refusal.as_deref(),
        Some(
            "prior finding 1 was in , and finding 1 names no place there: name the finding that carries it on"
        )
    );
    Ok(())
}

/// A prior without an own changes is refused. Break: skip the range check in `Findings::unjudged`, and a
/// judgement of nothing is taken.
#[test]
fn a_prior_without_an_own_changes_is_refused() -> Outcome {
    let refusal =
        Desk::new()?.refusal(&Doc::of("approve", &[]).after(&[FIXED]), &files(), &[])?;
    assert_eq!(
        refusal.as_deref(),
        Some(
            "prior names finding(s) 1, and your own last verdict on the PR holds 0 typed finding(s)"
        )
    );
    Ok(())
}

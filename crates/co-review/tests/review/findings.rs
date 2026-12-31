//! A review's typed findings: what one may name and hold, what each decision needs, and how the thread prints them.

use co_fixtures::tasks::{
    AT,
    commit_id,
    verdict_of,
};
use std::{
    fs,
    path::PathBuf,
};

use co_core::{
    Decision,
    Fix,
    Mend,
    Scope,
    Severity,
    Tags,
    Trigger,
    Verdict,
};
use co_fixtures::Suite;
use co_review::findings::{
    Findings,
    FindingsError,
};
use co_store::task::Earlier;
use serde::Serialize;

use crate::fixture::Outcome;

/// A finding as a reviewer writes it.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Found<'a> {
    #[serde(rename = "where")]
    pub(crate) place: &'a str,
    pub(crate) text: &'a str,
    pub(crate) severity: &'a str,
    pub(crate) mend: &'a str,
    pub(crate) trigger: &'a str,
    pub(crate) fix: &'a str,
    pub(crate) rule: &'a str,
}

/// A component as a reviewer writes it.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Part<'a> {
    pub(crate) name: &'a str,
    pub(crate) held: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) why: Option<&'a str>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub(crate) shown: &'a [&'a str],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) finding: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) prior: Option<usize>,
}

/// A judgement of an earlier finding.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct Judged {
    pub(crate) finding: usize,
    pub(crate) fixed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) given: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) withdrawn: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) wrong: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) decision: Option<&'static str>,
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
    pub(crate) answered: Vec<AnswerDoc<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) back: Vec<&'a str>,
}

/// What the author of a change says of a finding.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct AnswerDoc<'a> {
    pub(crate) by: &'a str,
    pub(crate) given: &'a str,
    pub(crate) finding: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) commit: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) test: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stays: Option<&'a str>,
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
    severity: "medium",
    mend: "now",
    trigger: "realistic",
    fix: "small",
    rule: "none",
};
pub(crate) const SMALL: Found = Found {
    severity: "low",
    mend: "later",
    ..KEPT
};
pub(crate) const HELD: Part = Part {
    name: "`task.py`'s callers",
    held: true,
    why: Some("the change reaches none."),
    shown: &["build/co/task.py:3"],
    finding: None,
    prior: None,
};
pub(crate) const FIXED: Judged = Judged {
    finding: 1,
    fixed: true,
    given: None,
    withdrawn: None,
    wrong: None,
    decision: None,
};
pub(crate) const OPEN: Judged = Judged {
    fixed: false,
    ..FIXED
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
            answered: Vec::new(),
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

    /// A verdict of the reviewer's own that held these findings.
    fn own(&self, found: &[Found<'_>]) -> Outcome<Verdict> {
        Ok(Verdict {
            findings: self.load(&Doc::of("changes", found))?.tags(),
            ..verdict_of("developer", Decision::Changes)
        })
    }

    /// The refusal reading `text` gives.
    fn refused(&self, text: &str) -> Outcome<String> {
        match Findings::load(&self.file(text)?) {
            Ok(findings) => Err(format!("{text} was taken as {findings:?}").into()),
            Err(error) => Ok(error.to_string()),
        }
    }

    /// The refusal recording `doc` on a diff of `files` gives, after the reviewer's own verdicts `before`.
    fn refusal(
        &self,
        doc: &Doc,
        files: &[String],
        before: &[Earlier<'_>],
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
        "1. drops the row.\n   Where: build/co/task.py:3\n   Severity: medium\n   Mend: now\n   Trigger: realistic\n   Fix: small\n   Rule: none\n\n\
         Components:\n- `task.py`'s callers: held because the change reaches none. (`build/co/task.py:3`)"
    );
    let tags = Tags {
        place: "build/co/task.py:3".to_owned(),
        severity: Some(Severity::Medium),
        mend: Some(Mend::Now),
        goes_out: None,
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

/// Breaks: take an approve whatever its findings cost, and one with a finding of a medium severity passes; or a `changes`
/// that finds nothing for now, and it stops the merge with nothing to mend.
#[test]
fn an_approve_holds_small_findings_alone_and_a_changes_holds_one() -> Outcome {
    let desk = Desk::new()?;
    let high = Found {
        severity: "high",
        ..KEPT
    };
    for (decision, found, why) in [
        (
            "approve",
            vec![KEPT],
            "approve with finding(s) 1 to be mended now",
        ),
        (
            "approve",
            vec![SMALL, high],
            "approve with finding(s) 2 to be mended now",
        ),
        ("changes", vec![], "changes with no finding"),
        (
            "changes",
            vec![SMALL],
            "changes with no finding to be mended now",
        ),
    ] {
        let refusal = desk
            .refusal(&Doc::of(decision, &found), &files(), &[])?
            .unwrap_or_default();
        assert!(refusal.starts_with(why), "{decision}: {refusal}");
    }
    for (decision, found) in [
        ("approve", vec![SMALL, SMALL]),
        ("changes", vec![SMALL, KEPT]),
    ] {
        assert_eq!(
            desk.refusal(&Doc::of(decision, &found), &files(), &[])?,
            None
        );
    }
    let unsaid = serde_json::to_string(&Doc::of("changes", &[KEPT]))?;
    let unsaid = unsaid.replace("\"severity\":\"medium\",", "");
    assert!(desk.refused(&unsaid)?.contains("missing field `severity`"));
    Ok(())
}

/// Breaks: record a finding that its reviewer did not sort, or say it only of the first; or take an approve over a small one that
/// is to be mended now.
#[test]
fn a_recorded_finding_says_what_becomes_of_it() -> Outcome {
    let desk = Desk::new()?;
    let now = Found {
        mend: "now",
        ..SMALL
    };
    let leave = Found {
        mend: "leave",
        ..SMALL
    };
    let sorted = Doc::of("approve", &[SMALL, leave]);
    assert_eq!(desk.refusal(&sorted, &files(), &[])?, None);
    let refused = desk.refusal(&Doc::of("approve", &[SMALL, now]), &files(), &[])?;
    let refused = refused.unwrap_or_default();
    assert!(
        refused.starts_with("approve with finding(s) 2 to be mended now"),
        "{refused}"
    );

    let unsorted = serde_json::to_string(&Doc::of("changes", &[SMALL, KEPT, now]))?;
    let unsorted = unsorted.replace("\"mend\":\"now\",", "");
    let read = Findings::load(&desk.file(&unsorted)?)?;
    let refused = read.refusal(&files(), &[]).map(|why| why.to_string());
    let refused = refused.unwrap_or_default();
    assert!(
        refused.starts_with("finding(s) 2, 3 have no `mend`"),
        "{refused}"
    );
    Ok(())
}

/// Breaks: take a grave finding for later; or offer a smaller severity in place of the mend.
#[test]
fn a_grave_finding_is_for_now_alone() -> Outcome {
    let desk = Desk::new()?;
    for (severity, mend) in [("medium", "later"), ("high", "leave")] {
        let found = Found {
            severity,
            mend,
            ..KEPT
        };
        let text = serde_json::to_string(&Doc::of("changes", &[found]))?;
        assert_eq!(
            desk.refused(&text)?,
            format!(
                "the findings.findings[0].mend: one of a {severity} severity is mended in this request: write `now`"
            )
        );
    }
    Ok(())
}

/// The first of three findings is taken back. Breaks: record it; let a component name the finding before the one that it meant;
/// name the others in a refusal by other numbers than the file's; or take one back without a reason, or under a component.
#[test]
fn a_finding_taken_back_goes_to_nobody() -> Outcome {
    let desk = Desk::new()?;
    let last = Found {
        text: "the last one.",
        ..KEPT
    };
    let broken = |finding| Part {
        held: false,
        why: None,
        shown: &[],
        finding: Some(finding),
        ..HELD
    };
    let taken_back = |why: &str, finding| -> Outcome<PathBuf> {
        let doc = Doc {
            components: vec![broken(finding)],
            ..Doc::of("changes", &[KEPT, SMALL, last])
        };
        let text = serde_json::to_string(&doc)?;
        let withdrawn = format!("{{\"withdrawn\":\"{why}\",\"where\"");
        desk.file(&text.replacen("{\"where\"", &withdrawn, 1))
    };
    let read = Findings::load(&taken_back("the caller checks it", 3)?)?;
    let texts: Vec<String> = read.tags().into_iter().map(|one| one.text).collect();
    assert_eq!(texts, ["drops the row.", "the last one."]);
    let text = read.text(None, &[]);
    assert!(text.contains("2. the last one."), "{text}");
    assert!(text.contains("not held: finding 2"), "{text}");
    let refused = read.refusal(&["other.rs".to_owned()], &[]);
    let refused = refused.map(|why| why.to_string()).unwrap_or_default();
    assert!(
        refused.contains("finding 2: where") && refused.contains("finding 3: where"),
        "{refused}"
    );

    for (why, finding, says) in [
        ("", 3, "the findings.findings[0].withdrawn: is blank"),
        (
            "the caller checks it",
            1,
            "the findings.components[0].finding: finding 1 is withdrawn",
        ),
    ] {
        let refused = Findings::load(&taken_back(why, finding)?);
        let refused = refused.err().ok_or("it is taken")?.to_string();
        assert!(refused.starts_with(says), "{refused}");
    }
    Ok(())
}

/// Breaks: take one that holds without a line that shows it; one that does not without its finding; or a number that
/// names none.
#[test]
fn a_component_names_the_line_that_shows_it_or_its_finding() -> Outcome {
    let desk = Desk::new()?;
    let broken = Part {
        held: false,
        why: None,
        shown: &[],
        finding: Some(1),
        ..HELD
    };
    let with = |part| Doc {
        components: vec![part],
        ..Doc::of("changes", &[KEPT])
    };
    for (part, why) in [
        (
            Part { shown: &[], ..HELD },
            "a component that holds says why",
        ),
        (
            Part { why: None, ..HELD },
            "a component that holds says why",
        ),
        (
            Part {
                finding: Some(1),
                ..HELD
            },
            "a component that holds names no finding",
        ),
        (
            Part {
                finding: None,
                ..broken
            },
            "names the number of its finding",
        ),
        (
            Part {
                prior: Some(1),
                ..broken
            },
            "names the number of its finding",
        ),
        (
            Part {
                why: HELD.why,
                ..broken
            },
            "names the number of its finding",
        ),
        (
            Part {
                shown: &["build/co/task.py"],
                ..HELD
            },
            "names no line",
        ),
        (
            Part {
                shown: &["build/co/task.py:0"],
                ..HELD
            },
            "names no line",
        ),
    ] {
        let refused = desk.refused(&serde_json::to_string(&with(part))?)?;
        assert!(refused.contains(why), "{why}: {refused}");
    }
    for (part, why) in [
        (
            Part {
                finding: Some(2),
                ..broken
            },
            "names finding 2, and this review holds 1",
        ),
        (
            Part {
                finding: None,
                prior: Some(1),
                ..broken
            },
            "leaves no finding of that number open",
        ),
    ] {
        let refusal = desk
            .refusal(&with(part), &files(), &[])?
            .unwrap_or_default();
        assert!(refusal.contains(why), "{why}: {refusal}");
    }
    let found = desk.load(&with(broken))?;
    assert_eq!(found.refusal(&files(), &[]), None);
    assert!(
        found
            .text(None, &[])
            .contains("- `task.py`'s callers: not held: finding 1")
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
        "approve with finding(s) 1",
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
    let held = r#"[{"name": "n", "held": true, "why": "w", "shown": ["a.py:1"]}]"#;
    let kept = r#"{"where": "a.py:1", "text": "t", "severity": "low", "mend": "later", "trigger": "realistic", "fix": "small", "rule": "none""#;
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

/// Break: name the first gap of a file alone, so that its reviewer hands it in once for each.
#[test]
fn a_file_with_several_gaps_is_refused_once_naming_each() -> Outcome {
    let text = r#"{"decision": "", "read": "whole",
        "findings": [{"where": "a.py:1", "text": "", "severity": "low", "mend": "later", "trigger": "realistic", "fix": "small", "rule": "none"}],
        "components": [{"name": "n", "held": true, "why": "w", "shown": ["a.py:1"]}, {"name": "m", "held": true, "why": ""}],
        "prior": [{"finding": 1, "fixed": true}, {"finding": 2, "fixed": null}],
        "own": [{"question": "cost", "shown": ""}],
        "traces": [{"trace": 1, "cannot": ""}],
        "back": []}"#;
    let refusal = Desk::new()?.refused(text)?;
    let starts = [
        "the findings.decision: ",
        "the findings.findings[0].text: is blank",
        "the findings.components[1].why: is blank",
        "the findings.components[1]: a component that holds says why, and names in shown",
        "the findings.prior[1].fixed: ",
        "the findings.own[0].shown: is blank",
        "the findings.traces[0].cannot: is blank",
        "the findings.back: is empty",
    ];
    let lines: Vec<&str> = refusal.lines().collect();
    assert_eq!(lines.len(), starts.len(), "{refusal}");
    for (line, start) in lines.iter().zip(starts) {
        assert!(line.starts_with(start), "{start}: {refusal}");
    }
    Ok(())
}

/// Breaks: stop at the first wrong field of a finding or of a component, or at a key it does not know; name a missing one
/// without what it takes; or tell a component that holds of its finding alone, and not of the why it lacks.
#[test]
fn an_entry_with_several_wrong_fields_is_refused_once_naming_each() -> Outcome {
    let text = r#"{"decision": "changes", "read": "whole",
        "findings": [{"where": "a.py:1", "text": "", "severity": "big", "trigger": "real"},
                     {"where": "a.py:2", "text": "t", "severity": "low", "mend": "later", "trigger": "crafted", "fix": "small", "rule": "none"},
                     {"where": "a.py:3", "title": "t", "severity": "big", "trigger": "crafted", "rule": "none", "line": 3}],
        "components": [{"held": "yes", "shown": "a.py:1"},
                       {"name": "m", "held": true, "why": "w", "shown": ["a.py", "a.py:1", "b.py:0"]},
                       {"name": "n", "held": false, "finding": "1"},
                       {"name": "o", "held": true, "finding": 1, "reason": "w"}]}"#;
    let refusal = Desk::new()?.refused(text)?;
    let starts = [
        "the findings.findings[0].text: is blank",
        "the findings.findings[0].severity: unknown variant `big`, expected one of `low`, `medium`, `high`",
        "the findings.findings[0].trigger: unknown variant `real`, expected `realistic` or `crafted`",
        r#"the findings.findings[0]: missing field `fix`, `rule` of {"where": "path:line", "#,
        "the findings.findings[2].severity: unknown variant `big`, expected one of `low`, `medium`, `high`",
        r#"the findings.findings[2]: unknown field `line`, `title`, missing field `text`, `fix` of {"where": "path:line", "#,
        "the findings.components[0].held: invalid type: string",
        "the findings.components[0].shown: invalid type: string \"a.py:1\", expected a sequence",
        r#"the findings.components[0]: missing field `name` of {"name": "#,
        "the findings.components[1].shown[0]: shown \"a.py\" names no line",
        "the findings.components[1].shown[2]: shown \"b.py:0\" names no line",
        "the findings.components[2].finding: invalid type: string",
        r#"the findings.components[3]: unknown field `reason` of {"name": "#,
        "the findings.components[3]: a component that holds names no finding",
        "the findings.components[3]: a component that holds says why, and names in shown",
    ];
    let lines: Vec<&str> = refusal.lines().collect();
    assert_eq!(lines.len(), starts.len(), "{refusal}");
    for (line, start) in lines.iter().zip(starts) {
        assert!(line.starts_with(start), "{start}: {refusal}");
    }
    Ok(())
}

/// A list or object where a word belongs is refused naming its field.
#[test]
fn a_list_or_object_where_a_word_belongs_is_refused_naming_its_field() -> Outcome {
    let desk = Desk::new()?;
    let held = r#"[{"name": "n", "held": true, "why": "w", "shown": ["a.py:1"]}]"#;
    for (text, why) in [
        (
            format!(
                r#"{{"decision": ["approve"], "read": "whole", "findings": [], "components": {held}}}"#
            ),
            "the findings.decision: invalid type: sequence, expected a string",
        ),
        (
            format!(
                r#"{{"decision": "changes", "read": "whole", "findings": [{{"where": "a.py:1", "text": "t", "severity": "low", "mend": "later", "trigger": {{"kind": "crafted"}}, "fix": "small", "rule": "none"}}], "components": {held}}}"#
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
                        why: Some(&forged),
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
        name: "~~~yaml",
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

/// `verdict` as it stands with these of its findings open.
fn held<'t>(at: &str, verdict: &'t Verdict, open: &[usize]) -> Outcome<Earlier<'t>> {
    Ok(Earlier {
        at: at.parse()?,
        verdict,
        open: open.to_vec(),
    })
}

/// Breaks: return none from `Findings::unjudged`, and each refused document is taken; let a judgement name two ends; or
/// take one that names no verdict for one of an older.
#[test]
fn a_seat_judges_each_open_finding_of_its_own_once() -> Outcome {
    const OLDER: &str = "2026-12-17T09:00:00+00:00";
    let desk = Desk::new()?;
    let (older, last) = (desk.own(&[KEPT])?, desk.own(&[KEPT, SMALL])?);
    let before = [held(OLDER, &older, &[1])?, held(AT, &last, &[1, 2])?];
    let second = |judged: Judged| Judged {
        finding: 2,
        ..judged
    };
    let of_older = |judged: Judged| Judged {
        given: Some(OLDER),
        ..judged
    };
    let all = [FIXED, second(FIXED), of_older(FIXED)];
    for (prior, why) in [
        (
            vec![],
            "does not judge finding(s) 1 of 2026-12-17T09:00:00+00:00, 1, 2 of your own",
        ),
        (
            vec![FIXED, second(FIXED)],
            "does not judge finding(s) 1 of 2026-12-17T09",
        ),
        (
            [&all[..], &[FIXED]].concat(),
            "prior judges finding(s) 1 more than once",
        ),
        (
            [
                &all[..],
                &[Judged {
                    finding: 3,
                    ..FIXED
                }],
            ]
            .concat(),
            "prior names finding(s) 3 of your own verdicts on the PR",
        ),
    ] {
        let refusal =
            desk.refusal(&Doc::of("approve", &[]).after(&prior), &files(), &before)?;
        let refusal = refusal.unwrap_or_default();
        assert!(refusal.contains(why), "{why}: {refusal}");
    }
    let done = Doc::of("approve", &[]).after(&all);
    assert_eq!(desk.refusal(&done, &files(), &before)?, None);
    for twofold in [
        Judged {
            wrong: Some("M-0007"),
            ..FIXED
        },
        Judged {
            withdrawn: Some("a slip"),
            wrong: Some("M-0007"),
            ..OPEN
        },
        Judged {
            wrong: Some("M-0007"),
            decision: Some("P-0001"),
            ..OPEN
        },
    ] {
        let doc = Doc::of("approve", &[]).after(&[twofold]);
        let refused = desk.refused(&serde_json::to_string(&doc)?)?;
        assert!(refused.contains("finding 1 is "), "{refused}");
    }
    Ok(())
}

/// Breaks: ask a new finding of each `changes`, and a mended half sends its reader to write the other half again; or let it rest
/// on one that is for later.
#[test]
fn a_changes_may_rest_on_an_earlier_finding_that_is_still_open() -> Outcome {
    let desk = Desk::new()?;
    let last = desk.own(&[KEPT, KEPT])?;
    let before = [held(AT, &last, &[1, 2])?];
    let open = Judged { finding: 2, ..OPEN };
    let broken = Part {
        held: false,
        why: None,
        shown: &[],
        prior: Some(2),
        ..HELD
    };
    let doc = Doc {
        components: vec![broken],
        ..Doc::of("changes", &[]).after(&[FIXED, open])
    };
    let found = desk.load(&doc)?;
    assert_eq!(found.refusal(&files(), &before), None);
    let text = found.text(None, &[]);
    assert!(
        text.ends_with(
            "not held: prior finding 2\n\nPrior findings:\n- 1: fixed\n- 2: still open"
        ),
        "{text}"
    );
    let ended = Doc::of("changes", &[]).after(&[
        FIXED,
        Judged {
            finding: 2,
            ..FIXED
        },
    ]);
    let refusal = desk.refusal(&ended, &files(), &before)?.unwrap_or_default();
    assert!(refusal.starts_with("changes with no finding"), "{refusal}");

    let last = desk.own(&[SMALL])?;
    let before = [held(AT, &last, &[1])?];
    let waits = Doc::of("changes", &[]).after(&[OPEN]);
    let refusal = desk.refusal(&waits, &files(), &before)?.unwrap_or_default();
    assert!(refusal.starts_with("changes with no finding"), "{refusal}");
    Ok(())
}

/// Breaks: ask an approve alone, and the next approve passes over what a `changes` left open; take a finding at another file
/// for the old one's; or one finding for two.
#[test]
fn a_finding_that_says_no_severity_stays_open_as_a_new_one_alone() -> Outcome {
    let desk = Desk::new()?;
    let mut last = desk.own(&[KEPT, KEPT])?;
    for tags in &mut last.findings {
        tags.severity = None;
    }
    let before = [held(AT, &last, &[1, 2])?];
    let elsewhere = Found {
        place: "build/co/plan.py:3",
        ..KEPT
    };
    let files = [files(), vec!["build/co/plan.py".to_owned()]].concat();
    let one = [
        OPEN,
        Judged {
            finding: 2,
            ..FIXED
        },
    ];
    let both = [OPEN, Judged { finding: 2, ..OPEN }];
    for (decision, found, prior, left) in [
        ("approve", &[][..], &one, Some(1)),
        ("changes", &[elsewhere], &one, Some(1)),
        ("changes", &[KEPT], &both, Some(2)),
        ("approve", &[SMALL], &one, None),
        ("changes", &[KEPT], &one, None),
        ("changes", &[KEPT, KEPT], &both, None),
    ] {
        let refusal =
            desk.refusal(&Doc::of(decision, found).after(prior), &files, &before)?;
        let refusal = refusal.unwrap_or_default();
        let start = left.map(|number| {
            format!(
                "finding {number} of your own verdicts stays open and says no severity"
            )
        });
        match start {
            Some(start) => assert!(refusal.starts_with(&start), "{refusal}"),
            None => assert_eq!(refusal, ""),
        }
    }
    Ok(())
}

/// Break: skip the check for findings that nobody raised, and a judgement of nothing is taken.
#[test]
fn a_prior_without_an_own_open_finding_is_refused() -> Outcome {
    let refusal =
        Desk::new()?.refusal(&Doc::of("approve", &[]).after(&[FIXED]), &files(), &[])?;
    assert_eq!(
        refusal.as_deref(),
        Some("prior names finding(s) 1 of your own verdicts on the PR, and none is open")
    );
    Ok(())
}

//! The form of a review: what `co` writes into it, and what reads as a gap.

use std::{
    collections::BTreeSet,
    fs,
    thread,
};

use co_core::{
    Decision,
    Env,
    Scope,
    TaskId,
};
use co_fixtures::tasks::{
    URL,
    pull,
};
use co_review::{
    answers::{
        Callers,
        NoCallers,
    },
    form::{
        Answers,
        Approves,
        DraftWords,
        Form as _,
        FormAt,
        Moved,
        ReviewForm,
        ToAnswer,
    },
    live::{
        Live,
        Reads,
    },
    reading::{
        Beside,
        Printed,
        Reading,
    },
};

use co_store::task::NoReviews;

use crate::{
    answers::{
        ANSWERS,
        Case,
        OwnEntry,
    },
    findings::Found,
    fixture::Outcome,
    ways::{
        FILE,
        Index,
        LATER,
        reaches,
        way,
    },
};

/// A question that an approve alone waits for, beside one for each decision.
const BOTH: &str = r#"
author = "Show each."
reviewer = "Before your verdict."
asked_at_once = { small = 3, large = 4, lines = 10, review = 2 }
[[set]]
name = "own-general"
role = "developer"
any = true
[[set.question]]
name = "past"
text = "What stands past the limit?"
card = "cards/developer.md:6"
[[set]]
name = "own-approve"
any = true
approve = true
[[set.question]]
name = "rests"
text = "What is left?"
card = "cards/developer.md:7"
"#;

/// A push that changed `file`.
fn files(file: &str) -> Moved {
    Moved::Files(BTreeSet::from([file.to_owned()]))
}

/// A component that held, as a form's list has it.
const HELD: &str = r#""components": [{"name": "the call", "held": true, "why": "it has a limit", "shown": ["src/net.rs:3"]}]"#;

impl Case {
    /// The form that `key` gets of the request, its callers followed by `callers`.
    fn form(&self, key: &str, callers: &dyn Callers) -> Outcome<ReviewForm> {
        Ok(self.form_asking(key, callers)?.0)
    }

    /// The same, with what it asks to be answered.
    pub(crate) fn form_asking(
        &self,
        key: &str,
        callers: &dyn Callers,
    ) -> Outcome<(ReviewForm, ToAnswer)> {
        let pr = pull(URL);
        let asked = self.asked_by(key, callers)?.unwrap_or_default();
        let reads = Reads {
            github: &self.github,
            config: self.desk.config(),
            approvals: &NoReviews,
        };
        let live = Live::read(&reads, &pr, Some(&self.head)).ok_or("no head")?;
        let at = FormAt {
            pr: &pr,
            head: &self.head,
            live: live.at(&self.head).ok_or("another head")?,
            linted: None,
            kept: None,
            on_behalf: None,
        };
        let to_answer = asked.to_answer;
        let co = self.desk.co(key);
        let form = co.review_form(&self.github, at, &to_answer, None)?;
        Ok((form, to_answer))
    }

    /// `old`, a form of an earlier head, brought to the head now by a push that changed `file`: its text.
    pub(crate) fn brought(
        &self,
        key: &str,
        old: &ReviewForm,
        callers: &dyn Callers,
        file: &str,
    ) -> Outcome<String> {
        let (fresh, to_answer) = self.form_asking(key, callers)?;
        let heads = (&old.head, &self.head);
        let co = self.desk.co(key);
        let to_answer =
            co.numbered_before(to_answer, (&fresh.task, &fresh.request), heads, None)?;
        let kept = fresh.keeping(old.clone(), &to_answer, Some(&files(file)))?;
        let path =
            ReviewForm::path(&self.desk.store().root().join("new"), &kept.request, None);
        kept.write(&path)?;
        Ok(fs::read_to_string(&path)?)
    }

    /// `form` as its reviewer leaves it: each text of `filled` once in place of the blank before it.
    pub(crate) fn filled(
        &self,
        form: &ReviewForm,
        filled: &[(&str, &str)],
    ) -> Outcome<ReviewForm> {
        let folder = self.desk.store().root().join("member");
        let path = ReviewForm::path(&folder, &form.request, None);
        form.write(&path)?;
        let mut text = fs::read_to_string(&path)?;
        for (blank, said) in filled {
            assert_eq!(text.matches(blank).count(), 1, "{blank} in {text}");
            text = text.replace(blank, said);
        }
        fs::write(&path, text)?;
        Ok(ReviewForm::read(&path)?)
    }
}

/// Why the company does not merge a request goes with a check that did not pass. Breaks: keep the reason of an earlier call once
/// each check passed, and no call hands the form in; or drop it while one did not.
#[test]
fn a_reason_leaves_the_form_once_each_check_passed() -> Outcome {
    let case = Case::of_traces()?;
    let ways = [way("co one", 10, &[])];
    let mut form = case.form("peer", &reaches(&[("rule::typed", &ways)]))?;
    form.gives(Scope::Whole)?;
    let asks = r#""checks": [{"check": "not-critical", "passed": null}]"#;
    let mut form = case.filled(&form, &[(r#""checks": []"#, asks)])?;
    let call = |answers: &str, checks: &[&str], critical: Option<&str>| -> Outcome<_> {
        Ok(Approves {
            answers: answers.parse()?,
            checks: checks.iter().map(|&check| check.to_owned()).collect(),
            critical: critical.map(str::to_owned),
            sha: Some(case.head.clone()),
        })
    };
    let answers = "held=the call: it holds (src/net.rs:3)\ntrace 1=it reads nothing";
    let why = Some("it says who may merge");
    for (line, passed, reason) in [
        (call(answers, &[], why)?, &[][..], why),
        (call("", &[], None)?, &[], why),
        (call("", &["not-critical"], None)?, &["not-critical"], None),
    ] {
        form.approves(&line)?;
        let filled = form.filled()?;
        assert_eq!(filled.checks, passed);
        assert_eq!(filled.critical.as_deref(), reason);
    }
    Ok(())
}

/// Breaks: write a blank answer that reads as given; leave out a question; name the first gap alone; or ask again what the
/// form answered.
#[test]
fn a_form_asks_all_that_is_open_and_each_blank_is_a_gap() -> Outcome {
    let case = Case::by_role()?;
    let form = case.form("peer", &NoCallers)?;
    assert_eq!(form.decision(), None);
    let gaps = form.filled().err().ok_or("a blank form is filled")?;
    let gaps = gaps.to_string();
    let lines: Vec<&str> = gaps.lines().collect();
    let starts = [
        "the findings.decision: ",
        "the findings.read: ",
        "the findings.own[0].shown: is blank",
        "the findings.own[1].shown: is blank",
    ];
    assert_eq!(lines.len(), starts.len(), "{gaps}");
    for (line, start) in lines.iter().zip(starts) {
        assert!(line.starts_with(start), "{start}: {gaps}");
    }

    let form = case.filled(
        &form,
        &[
            (r#""decision": """#, r#""decision": "approve""#),
            (r#""read": """#, r#""read": "whole""#),
            (r#""components": []"#, HELD),
            (
                r#""asks":"Who reads it?","shown":"""#,
                r#""asks":"Who reads it?","cannot":"nothing is stored""#,
            ),
            (
                r#""asks":"Which input is untried?","shown":"""#,
                r#""asks":"Which input is untried?","shown":"src/net.rs:1""#,
            ),
        ],
    )?;
    assert_eq!(form.decision(), Some(Decision::Approve));
    let filled = form.filled()?;
    let weighed = case.weighed_typed("peer", &filled.findings, &filled.checks)?;
    assert!(weighed.refused.is_none(), "{weighed:?}");
    assert_eq!(case.recorded("review-answered")?.len(), 1);
    let again = case.form("peer", &NoCallers)?.filled();
    let again = again.err().ok_or("a blank form is filled")?.to_string();
    assert!(!again.contains(".own["), "{again}");
    Ok(())
}

/// Breaks: hold a `changes` up for what an approve alone waits for; or let an approve through without it.
#[test]
fn a_changes_leaves_blank_what_waits_for_an_approve() -> Outcome {
    let case = Case::by_role()?;
    case.set("questions.toml", BOTH)?;
    let blank = case.form("peer", &NoCallers)?;
    let said = |decision: &str| {
        let filled = [
            (r#""decision": """#, format!(r#""decision": "{decision}""#)),
            (r#""read": """#, r#""read": "whole""#.to_owned()),
            (r#""components": []"#, HELD.to_owned()),
            // The empty `shown` beside a reason may stay.
            (
                r#"limit?","shown":"""#,
                r#"limit?","shown":"","cannot":"it has none""#.to_owned(),
            ),
        ];
        let filled = filled
            .each_ref()
            .map(|(blank, said)| (*blank, said.as_str()));
        Ok::<_, Box<dyn std::error::Error>>(case.filled(&blank, &filled)?.filled())
    };
    assert!(said("changes")?.is_ok());
    let gaps = said("approve")?.err().ok_or("the approve has no gap")?;
    assert_eq!(
        gaps.to_string().lines().count(),
        1,
        "the question of an approve alone: {gaps}"
    );
    assert!(gaps.to_string().contains(".own["), "{gaps}");
    Ok(())
}

/// Breaks: leave a question out of the line, or ask there for what is answered; lose what a refused line said; fill in by the
/// numbers of another commit, or by none; take an answer to what nobody asks; judge a finding otherwise than as mended; print
/// an answer where a shell reads it; or offer the call while something is left that it can't say.
#[test]
fn a_plain_approve_is_said_in_one_line() -> Outcome {
    let case = Case::of_traces()?;
    let ways = [way("co one", 10, &[]), way("co two", 20, &[])];
    let index = reaches(&[("rule::typed", &ways)]);
    let mut form = case.form("peer", &index)?;
    form.gives(Scope::Whole)?;
    let blank = form.line().ok_or("a line answers it all")?;
    let all = format!(
        "co verdict {URL} approve --last --sha {} --answers - <<'EOF'\nheld=<what the change can affect>: <why it holds> \
         (<path:line>)\ntrace 1,2=<one file:line, or a reason in words>\nEOF",
        case.head
    );
    assert_eq!(blank, all);

    let says = |held: &[&str], says: &[&str], sha: bool| -> Outcome<Approves> {
        Ok(Approves {
            answers: held
                .iter()
                .map(|one| format!("held={one}\n"))
                .chain(says.iter().map(|one| format!("{one}\n")))
                .collect::<String>()
                .parse()?,
            sha: sha.then(|| case.head.clone()),
            ..Approves::default()
        })
    };
    let mut unread = case.form("peer", &index)?;
    assert_eq!(unread.line(), None, "it does not say what was read");
    unread.gives(Scope::Whole)?;
    assert!(unread.line().is_some());
    let wrong = "held=the call holds"
        .parse::<Answers>()
        .err()
        .ok_or("no place")?;
    assert!(
        wrong.to_string().starts_with("`held=the call holds`: "),
        "{wrong}"
    );
    for blank in [
        "held=<what the change can affect>: <why it holds> (<path:line>)",
        "trace 1,2=<one file:line, or a reason in words>",
        "reads=<one file:line, or a reason in words>",
        "bond 1= <what you compared, in words> ",
    ] {
        let refused = blank.parse::<Answers>().err().ok_or(blank)?.to_string();
        assert!(refused.contains("this is the blank"), "{refused}");
    }
    let first = "trace 1=it reads nothing";
    for (line, why) in [
        (says(&[], &[first], false)?, "hold at one commit"),
        (
            says(&[], &["trace 7=it reads nothing"], true)?,
            "`trace 7` names no",
        ),
        (says(&[], &["reads=it is stored"], true)?, "asks no `reads`"),
        (
            says(&[], &["finding 1=open"], true)?,
            "`finding <number>=fixed` alone",
        ),
        (
            Approves {
                sha: Some("c".repeat(40).parse()?),
                ..Approves::default()
            },
            "hold at one commit",
        ),
    ] {
        let refused = form.clone().approves(&line);
        let refused = refused.err().ok_or(why)?.to_string();
        assert!(refused.contains(why), "{why}: {refused}");
    }

    form.approves(&says(&[], &[first], true)?)?;
    assert_eq!(form.decision(), Some(Decision::Approve));
    let gaps = form.filled().err().ok_or("two gaps")?.to_string();
    assert_eq!(gaps.lines().count(), 2, "{gaps}");
    let left = form.line().ok_or("a line answers the rest")?;
    assert!(
        left.contains("\ntrace 2=") && left.contains("\nheld="),
        "{left}"
    );
    // A shell would run what stands in backticks.
    let held = "the call: `touch it` and $(it) aren't run (src/net.rs:3, src/net.rs:4)";
    form.approves(&says(&[held], &["trace 2=src/net.rs:1"], true)?)?;
    let done = format!("co verdict {URL} approve --last --sha {}", case.head);
    assert_eq!(form.line(), Some(done));
    let filled = form.filled()?;
    let weighed = case.weighed_typed("peer", &filled.findings, &filled.checks)?;
    assert!(weighed.refused.is_none(), "{weighed:?}");
    Ok(())
}

/// A trace is put to a reviewer by its number, and a list put anew may number them otherwise. Break: take an answer by its
/// number alone, and it answers a trace that its reviewer never judged.
#[test]
fn an_answer_goes_to_no_other_trace_of_its_number() -> Outcome {
    let case = Case::of_traces()?;
    let ways = [way("co one", 10, &[]), way("co two", 20, &[])];
    let index = reaches(&[("rule::typed", &ways)]);
    let form = case.form("peer", &index)?;
    let form = case.filled(
        &form,
        &[
            (r#""decision": """#, r#""decision": "approve""#),
            (r#""read": """#, r#""read": "whole""#),
            (r#""components": []"#, HELD),
            (
                r#""trace":1,"asks":"command `co one`"#,
                r#""trace":2,"asks":"command `co one`"#,
            ),
            (
                r#""trace":2,"asks":"command `co two`"#,
                r#""trace":1,"asks":"command `co two`"#,
            ),
        ],
    )?;
    let path = ReviewForm::path(
        &case.desk.store().root().join("member"),
        &form.request,
        None,
    );
    let text = fs::read_to_string(&path)?;
    fs::write(
        &path,
        text.replace(r#""shown":"""#, r#""cannot":"it reads nothing""#),
    )?;
    let filled = ReviewForm::read(&path)?.filled()?;
    let weighed = case.weighed_typed("peer", &filled.findings, &filled.checks)?;
    let refused = weighed.refused.ok_or("went through")?.to_string();
    for number in [1, 2] {
        let other = format!("trace {number} is another one than the entry says");
        assert!(refused.contains(&other), "{refused}");
    }
    assert!(
        refused
            .contains("no verdict is recorded: 2 trace(s) of the change have no answer."),
        "{refused}"
    );
    assert_eq!(case.recorded("traces-answered")?.len(), 0);
    Ok(())
}

/// Breaks: take a review whose reviewer did not have a part of the change printed; name one part alone of three; ask for a
/// part again that was printed; let two calls that print at once take a mark from each other, or what the form says; or have an
/// approve after a push say that a change was read of which a part was never printed.
#[test]
fn a_form_names_each_part_of_the_change_that_was_not_printed() -> Outcome {
    let case = Case::by_role()?;
    let mut form = case.form("peer", &NoCallers)?;
    form.gives(Scope::Since)?;
    let path = case.desk.store().root().join("form.json");
    form.write(&path)?;
    let written = fs::read_to_string(&path)?;
    assert!(written.contains(r#""read": "since""#), "{written}");
    let unread = || -> Outcome<Vec<String>> {
        let form = ReviewForm::of(&path, &pull(URL))?;
        let gaps = form.filled().err().ok_or("a gap")?.to_string();
        let gaps = gaps.lines().filter(|gap| gap.contains(".unread"));
        Ok(gaps.map(str::to_owned).collect())
    };
    assert_eq!(unread()?, Vec::<String>::new(), "no text lies there");
    let folder = ReviewForm::text(&path);
    let long = "a line\n".repeat(10_000);
    let text = Reading::of(&long, "", &Beside::default(), Printed::of(&Env::default()));
    assert_eq!(text.write(&folder)?.len(), 3);
    let all = unread()?;
    for (number, gap) in (1..).zip(&all) {
        assert!(gap.contains(&format!("`co pr take {URL} --part {number}`")));
    }
    assert_eq!(all.len(), 3);
    thread::scope(|calls| {
        for number in [2, 3] {
            let folder = &folder;
            calls.spawn(move || Reading::prints(folder, number));
        }
    });
    assert_eq!(unread()?, all[..1]);
    assert_eq!(fs::read_to_string(&path)?, written);
    text.write(&folder)?;
    assert_eq!(unread()?, all, "another text");

    let says_read = |moved: &Moved| -> Outcome<bool> {
        let old = ReviewForm::of(&path, &pull(URL))?;
        let (fresh, to_answer) = case.form_asking("peer", &NoCallers)?;
        let mut kept = fresh.keeping(old, &to_answer, Some(moved))?;
        assert!(!kept.is_given(), "nobody read the new head yet");
        kept.approves(&Approves {
            sha: Some(case.head.clone()),
            ..Approves::default()
        })?;
        Ok(kept.is_given())
    };
    let none = Moved::Files(BTreeSet::new());
    assert!(!says_read(&none)?, "no part was printed");
    for number in 1..=3 {
        Reading::prints(&folder, number)?;
    }
    assert!(says_read(&none)?, "each part was printed");
    for moved in [files("src/other.rs"), Moved::Unknown] {
        assert!(!says_read(&moved)?, "the push may have changed a file");
    }
    Ok(())
}

/// Breaks: lose the findings that were given on a draft, or read them into other fields; drop its other words when the form is
/// made anew; or hand it in while they stand outside the fields.
#[test]
fn what_was_said_of_a_draft_stands_in_its_form() -> Outcome {
    let case = Case::by_role()?;
    let words = DraftWords {
        sha: case.head.clone(),
        decision: None,
        note: String::new(),
        text: None,
        findings: Some(format!(
            r#"{{"decision": "approve", "read": "whole", "findings": [], {HELD}}}"#
        )),
    };
    let task: TaskId = "T-0001".parse()?;
    let typed = words.clone().form(task.clone(), &pull(URL), None)?;
    assert!(typed.draft);
    let filled = typed.filled().map_err(|gaps| gaps.to_string())?;
    assert_eq!(filled.findings.decision(), Decision::Approve);

    let bare = DraftWords {
        decision: Some(Decision::Changes),
        note: "a race".to_owned(),
        text: Some("It stands in the menu.".to_owned()),
        findings: None,
        ..words
    };
    let (fresh, to_answer) = case.form_asking("peer", &NoCallers)?;
    let bare = bare.form(task, &pull(URL), None)?;
    let again = fresh.keeping(bare, &to_answer, None)?;
    assert_eq!(again.decision(), Some(Decision::Changes));
    let gaps = again.filled().err().ok_or("no gap")?.to_string();
    assert!(gaps.contains("the findings.words: "), "{gaps}");
    let path = case.desk.store().root().join("form.json");
    again.write(&path)?;
    let text = fs::read_to_string(&path)?;
    assert!(text.contains(r"a race\n\nIt stands in the menu."), "{text}");
    Ok(())
}

/// Break: name the file by its request alone, and the review that a manager records for a position takes the place of its
/// own.
#[test]
fn a_form_for_a_position_has_a_file_of_its_own() -> Outcome {
    let case = Case::by_role()?;
    let folder = case.desk.store().root().join("member");
    let own = ReviewForm::path(&folder, &pull(URL), None);
    let position = ReviewForm::path(&folder, &pull(URL), Some("architect"));
    assert_ne!(own, position);
    let refused = ReviewForm::read(&own).err().ok_or("a form")?.to_string();
    assert!(refused.starts_with("no form at "), "{refused}");
    Ok(())
}

/// Breaks: leave the author's answers out of the form, and an approve is refused a second time for them; hold a `changes`
/// up for them; or show no number by which a call names one.
#[test]
fn a_form_asks_its_reviewer_to_judge_the_authors_answers() -> Outcome {
    let case = Case::open("held")?;
    case.link("developer", Some(&ANSWERS))?;
    let blank = case.form("peer", &NoCallers)?;
    let said = [
        (r#""decision": """#, r#""decision": "approve""#),
        (r#""read": """#, r#""read": "whole""#),
        (r#""components": []"#, HELD),
    ];
    let form = case.filled(&blank, &said)?;
    let gaps = form.filled().err().ok_or("no answer waits")?.to_string();
    assert_eq!(gaps.lines().count(), ANSWERS.len(), "{gaps}");
    assert!(gaps.starts_with("the findings.answers[0]"), "{gaps}");

    let path = ReviewForm::path(
        &case.desk.store().root().join("member"),
        &form.request,
        None,
    );
    let text = fs::read_to_string(&path)?;
    let numbers: Vec<String> = (1..=ANSWERS.len()).map(|n| n.to_string()).collect();
    for number in &numbers {
        assert!(
            text.contains(&format!(r#"{{"number":{number},"set""#)),
            "{text}"
        );
    }
    let mut said = form;
    let answers = format!("answer {}=held", numbers.join(","));
    said.approves(&Approves {
        answers: answers.parse()?,
        sha: Some(case.head.clone()),
        ..Approves::default()
    })?;
    said.filled()?;
    fs::write(&path, text.replace(r#""held":null"#, r#""held":true"#))?;
    let judged = ReviewForm::read(&path)?;
    let filled = judged.filled()?;
    let (fresh, to_answer) = case.form_asking("peer", &NoCallers)?;
    fresh.keeping(judged.clone(), &to_answer, None)?.filled()?;
    let kept = |file: &str| -> Outcome<String> {
        let (fresh, to_answer) = case.form_asking("peer", &NoCallers)?;
        let kept = fresh.keeping(judged.clone(), &to_answer, Some(&files(file)))?;
        Ok(kept.filled().err().ok_or("nothing is asked")?.to_string())
    };
    assert!(!kept("src/other.rs")?.contains(".answers["));
    assert!(kept("src/net.rs")?.contains(".answers[0]"));
    let weighed = case.weighed_typed("peer", &filled.findings, &filled.checks)?;
    assert!(weighed.refused.is_none(), "{weighed:?}");

    let changes = [
        (r#""decision": """#, r#""decision": "changes""#),
        (r#""read": """#, r#""read": "whole""#),
    ];
    assert!(case.filled(&blank, &changes)?.filled().is_ok());
    Ok(())
}

/// Breaks: keep the word that a finding is mended where its file changed since, or that it is not, which a mend in another
/// file changes; empty what stands in files that no push
/// touched; keep the decision, by which nobody read the new head; or keep an answer about a trace, whose number is another
/// one's now.
#[test]
fn a_form_brought_to_a_new_head_keeps_what_still_stands() -> Outcome {
    let mut case = Case::by_role()?;
    let found = |place| Found {
        place,
        text: "it waits for ever",
        severity: "medium",
        mend: "now",
        trigger: "realistic",
        fix: "small",
        rule: "none",
    };
    let answers = ["reads", "case"].map(|question| OwnEntry {
        question,
        shown: None,
        cannot: Some("it has none"),
        finding: None,
    });
    case.changes(
        "peer",
        &[found("src/net.rs:1"), found("src/net.rs:2")],
        &answers,
    )?;
    case.push(LATER, FILE);
    let blank = case.form("peer", &NoCallers)?;
    let old = case.filled(
        &blank,
        &[
            (r#""decision": """#, r#""decision": "approve""#),
            (r#""read": """#, r#""read": "whole""#),
            (r#""components": []"#, HELD),
        ],
    )?;
    let path =
        ReviewForm::path(&case.desk.store().root().join("member"), &old.request, None);
    let text = fs::read_to_string(&path)?;
    assert_eq!(text.matches(r#""fixed":null"#).count(), 2, "{text}");
    let text = text.replacen(r#""fixed":null"#, r#""fixed":true"#, 1);
    fs::write(&path, text.replace(r#""fixed":null"#, r#""fixed":false"#))?;
    let old = ReviewForm::read(&path)?;
    let gaps = |moved: &Moved| -> Outcome<String> {
        let (fresh, to_answer) = case.form_asking("peer", &NoCallers)?;
        let kept = fresh.keeping(old.clone(), &to_answer, Some(moved))?;
        Ok(kept.filled().err().ok_or("it is whole")?.to_string())
    };
    let elsewhere = gaps(&files("src/other.rs"))?;
    for field in [".decision", ".read", ".prior[1].fixed"] {
        assert!(elsewhere.contains(field), "{elsewhere}");
    }
    for field in [".prior[0]", ".components"] {
        assert!(!elsewhere.contains(field), "{elsewhere}");
    }
    for moved in [files("src/net.rs"), Moved::Unknown] {
        let there = gaps(&moved)?;
        for field in [".prior[0].fixed", ".prior[1].fixed", ".components[0]"] {
            assert!(there.contains(field), "{field}: {there}");
        }
    }
    Ok(())
}

/// Break: keep the answer to a question of the role by a line that a push changed.
#[test]
fn an_answer_that_names_a_changed_file_is_asked_again() -> Outcome {
    let case = Case::by_role()?;
    let blank = case.form("peer", &NoCallers)?;
    let old = case.filled(
        &blank,
        &[
            (
                r#""asks":"Who reads it?","shown":"""#,
                r#""asks":"Who reads it?","shown":"src/net.rs:1""#,
            ),
            (
                r#""asks":"Which input is untried?","shown":"""#,
                r#""asks":"Which input is untried?","cannot":"it has none""#,
            ),
        ],
    )?;
    for (file, open) in [("src/other.rs", false), ("src/net.rs", true)] {
        let (fresh, to_answer) = case.form_asking("peer", &NoCallers)?;
        let kept = fresh.keeping(old.clone(), &to_answer, Some(&files(file)))?;
        let gaps = kept.filled().err().ok_or("no review")?.to_string();
        assert_eq!(gaps.contains(".own[0]"), open, "{file}: {gaps}");
        assert!(!gaps.contains(".own[1]"), "{file}: {gaps}");
    }
    Ok(())
}

/// Break: name no finding whose file a push changed, or one that stands where nothing did.
#[test]
fn a_push_names_each_finding_whose_file_it_changed() -> Outcome {
    let case = Case::by_role()?;
    let blank = case.form("peer", &NoCallers)?;
    let two = r#""findings": [{"where": "src/other.rs:4"}, {"where": "src/net.rs:1"}]"#;
    let form = case.filled(&blank, &[(r#""findings": []"#, two)])?;
    let moved = form.moved(&files("src/net.rs"));
    assert_eq!(moved, [(2, "src/net.rs:1".to_owned())]);
    assert_eq!(form.moved(&files("src/last.rs")), []);
    assert_eq!(form.moved(&Moved::Unknown).len(), 2);
    Ok(())
}

/// The callers of a change are often followed only after its reviewer took it. Breaks: leave the traces out of the form for
/// good, or without a word; or empty what the reviewer filled in where they come, or what they say of a trace where the
/// callers can't be followed any more.
#[test]
fn a_form_of_the_same_head_takes_in_the_traces_that_came_later() -> Outcome {
    let case = Case::of_traces()?;
    let ways = [way("co one", 10, &[])];
    let index = reaches(&[("rule::typed", &ways)]);
    let lacks = |callers: &dyn Callers| -> Outcome<String> {
        Ok(case
            .asked_by("peer", callers)?
            .map_or_else(String::new, |asked| asked.lacks))
    };
    let awaited = Index::awaited();
    assert!(lacks(&awaited)?.starts_with("no trace is known yet: "));
    let blank = case.form("peer", &awaited)?;
    let old = case.filled(
        &blank,
        &[
            (r#""decision": """#, r#""decision": "approve""#),
            (r#""read": """#, r#""read": "whole""#),
            (r#""components": []"#, HELD),
        ],
    )?;
    assert_eq!(lacks(&index)?, "");
    let (fresh, to_answer) = case.form_asking("peer", &index)?;
    let kept = fresh.keeping(old, &to_answer, None)?;
    let gaps = kept.filled().err().ok_or("no trace is asked")?.to_string();
    assert_eq!(gaps.lines().count(), 1, "{gaps}");
    assert!(gaps.contains(".traces[0]"), "{gaps}");

    let answered = case.filled(
        &kept,
        &[(r#""shown":"""#, r#""cannot":"it reads nothing""#)],
    )?;
    let (fresh, to_answer) = case.form_asking("peer", &awaited)?;
    let kept = fresh.keeping(answered, &to_answer, None)?;
    kept.filled()?;
    assert!(serde_json::to_string(&kept)?.contains("it reads nothing"));
    Ok(())
}

/// Break: take the form of one request for the review of another.
#[test]
fn a_form_of_another_request_is_refused() -> Outcome {
    let case = Case::by_role()?;
    let form = case.form("peer", &NoCallers)?;
    let other = pull("https://github.com/xgreenx/co/pull/1");
    let path = ReviewForm::path(&case.desk.store().root().join("member"), &other, None);
    form.write(&path)?;
    let refused = ReviewForm::of(&path, &other).err().ok_or("it is taken")?;
    let said = format!("is of {URL}, not of {other}");
    assert!(refused.to_string().contains(&said), "{refused}");
    ReviewForm::of(&path, &pull(URL))?;
    Ok(())
}

/// Breaks: ask about every trace again after each push; keep an answer by its number alone, which is another trace's now; keep
/// it where the changed function, a file of the callers or the file that it names is another one; or lose the one that
/// answers several.
#[test]
fn an_answer_about_a_trace_stays_while_neither_side_changes() -> Outcome {
    let mut case = Case::of_traces()?;
    let [one, two] = [way("co one", 10, &[]), way("co two", 20, &[])];
    let index = reaches(&[("rule::typed", &[one, two.clone()])]);
    let blank = case.form("peer", &index)?;
    case.filled(&blank, &[])?;
    let folder = case.desk.store().root().join("member");
    let path = ReviewForm::path(&folder, &blank.request, None);
    let text = fs::read_to_string(&path)?;
    let (above, traces) = text.split_once(r#""traces": ["#).ok_or("no trace")?;
    let (_, below) = traces.split_once(']').ok_or("no end")?;
    let answered = |entries: &str| -> Outcome<ReviewForm> {
        fs::write(&path, format!(r#"{above}"traces": [{entries}]{below}"#))?;
        Ok(ReviewForm::read(&path)?)
    };
    let both = answered(r#"{"trace": [1, 2], "cannot": "it reads nothing"}"#)?;
    let named = answered(
        r#"{"trace": 1, "shown": "src/net.rs:1"}, {"trace": 2, "shown": "src/two.rs:1", "finding": 1}"#,
    )?;

    // Beside the function: the second trace is the first one now, and a new one comes behind it.
    let index = reaches(&[("rule::typed", &[two, way("co zed", 30, &[])])]);
    case.push(LATER, &["fn go() {}", "fn test_of_go() { go() }"]);
    let answers = |old: &ReviewForm, file: &str| -> Outcome<Vec<bool>> {
        let text = case.brought("peer", old, &index, file)?;
        let entries = (1..=2).map(|number| {
            let begins = format!(r#"{{"trace":{number},"#);
            let entry = text.split_once(&begins).map(|(_, rest)| rest);
            let entry = entry.and_then(|rest| Some(rest.split_once('}')?.0));
            entry.map(|entry| !entry.contains(r#""shown":"""#))
        });
        let entries: Option<Vec<bool>> = entries.collect();
        Ok(entries.ok_or(text)?)
    };
    assert_eq!(answers(&both, "src/net.rs")?, [true, false]);
    assert_eq!(answers(&both, "src/cmd.rs")?, [false, false]);
    assert_eq!(answers(&named, "src/net.rs")?, [true, false]);
    assert_eq!(answers(&named, "src/two.rs")?, [false, false]);
    let kept = case.brought("peer", &named, &index, "src/net.rs")?;
    assert!(
        kept.contains(r#""shown":"src/two.rs:1","finding":1}"#),
        "{kept}"
    );

    // In the function.
    case.push(&"d".repeat(40), &["fn go() { strict() }", "fn test() {}"]);
    let text = case.brought("peer", &both, &index, "src/net.rs")?;
    assert_eq!(text.matches(r#""shown":"""#).count(), 2, "{text}");
    Ok(())
}

/// A memory is looked for by what the reviewer found and by the change itself, which stands behind a long text about the request. Who
/// searches reads the first 3,000 characters alone, and who judges the first 4,000 and the last 2,000. Breaks: give the text about the
/// request in place of the change; look for the change in the first part alone; let long findings take all the room, or a long change
/// push the components out; or name what was taken back.
#[test]
fn a_review_is_told_by_its_findings_and_its_change() -> Outcome {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("form.json");
    let long = "+    bake(bread);\n".repeat(2_000);
    let diff = format!(
        "diff --git a/src/oven.rs b/src/oven.rs\n@@ -1 +1,2001 @@\n+fn opens_at_nine() {{}}\n{long}"
    );
    let finding = |text: &str, more: &str| {
        format!(r#"{{"where":"src/oven.rs:1","text":"{text}"{more}}}"#)
    };
    let taken_back = finding("It burns.", r#","withdrawn":"it is cold""#);
    let found = finding(&format!("It opens early. {}", "so ".repeat(2_000)), "");
    for (findings, about) in [
        (String::new(), 20_000),
        (String::new(), 60_000),
        (format!("{found},{taken_back}"), 20_000),
    ] {
        let form = format!(
            r#"{{"request":"{URL}","task":"T-0001","head":"{}","review":{{"decision":"","read":"","findings":[{findings}],
                "components":[{{"name":"the shop's hours","held":true,"why":"nobody reads them"}}]}}}}"#,
            "a".repeat(40)
        );
        fs::write(&path, form)?;
        let text = Reading::of(
            &"How to hand it in.\n".repeat(about / 19),
            &diff,
            &Beside::default(),
            Printed::said(None),
        );
        text.write(&ReviewForm::text(&path))?;
        let words = ReviewForm::of(&path, &pull(URL))?.in_words(&path);
        let begins: String = words.chars().take(3_000).collect();
        assert!(begins.contains("fn opens_at_nine()"), "{begins}");
        assert_eq!(begins.contains("It opens early."), !findings.is_empty());
        assert!(!words.contains("How to hand it in."), "{begins}");
        assert!(!words.contains("It burns."), "{begins}");
        let ends = "- the shop's hours: nobody reads them\n";
        assert!(
            words.ends_with(ends) && words.len() < 20_000,
            "{}",
            words.len()
        );
    }
    let bare = folder.path().join("bare.json");
    fs::copy(&path, &bare)?;
    let words = ReviewForm::of(&bare, &pull(URL))?.in_words(&bare);
    assert!(words.contains("It opens early."), "{words}");
    Ok(())
}

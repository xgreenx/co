//! The form of a review: what `co` writes into it, and what reads as a gap.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::Decision;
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

/// A component that held, as a form's list has it.
const HELD: &str = r#""components": [{"name": "the call", "held": true, "why": "it has a limit", "shown": ["src/net.rs:3"]}]"#;

impl Case {
    /// The form that `key` gets of the request, its callers followed by `callers`.
    fn form(&self, key: &str, callers: &dyn Callers) -> Outcome<ReviewForm> {
        Ok(self.form_asking(key, callers)?.0)
    }

    /// The same, with what it asks to be answered.
    fn form_asking(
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
            on_behalf: None,
        };
        let to_answer = asked.to_answer;
        let co = self.desk.co(key);
        let form = co.review_form(&self.github, at, &to_answer, None)?;
        Ok((form, to_answer))
    }

    /// `form` as its reviewer leaves it: each text of `filled` once in place of the blank before it.
    fn filled(&self, form: &ReviewForm, filled: &[(&str, &str)]) -> Outcome<ReviewForm> {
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
            (
                r#"limit?","shown":"""#,
                r#"limit?","cannot":"it has none""#.to_owned(),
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

/// Breaks: leave the author's answers out of the form, and an approve is refused a second time for them; or hold a `changes`
/// up for them.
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
    fs::write(&path, text.replace(r#""held":null"#, r#""held":true"#))?;
    let filled = ReviewForm::read(&path)?.filled()?;
    let weighed = case.weighed_typed("peer", &filled.findings, &filled.checks)?;
    assert!(weighed.refused.is_none(), "{weighed:?}");

    let changes = [
        (r#""decision": """#, r#""decision": "changes""#),
        (r#""read": """#, r#""read": "whole""#),
    ];
    assert!(case.filled(&blank, &changes)?.filled().is_ok());
    Ok(())
}

/// Breaks: keep the word that a finding is mended where its file changed since; empty what stands in files that no push
/// touched; keep the decision, by which nobody read the new head; or keep an answer about a trace, whose number is another
/// one's now.
#[test]
fn a_form_brought_to_a_new_head_keeps_what_still_stands() -> Outcome {
    let mut case = Case::by_role()?;
    let found = |place| Found {
        place,
        text: "it waits for ever",
        severity: "medium",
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
    fs::write(&path, text.replace(r#""fixed":null"#, r#""fixed":true"#))?;
    let old = ReviewForm::read(&path)?;
    let gaps = |moved: &Moved| -> Outcome<String> {
        let (fresh, to_answer) = case.form_asking("peer", &NoCallers)?;
        let kept = fresh.keeping(old.clone(), &to_answer, moved)?;
        Ok(kept.filled().err().ok_or("it is whole")?.to_string())
    };
    let files = |file: &str| Moved::Files(BTreeSet::from([file.to_owned()]));
    let elsewhere = gaps(&files("src/other.rs"))?;
    for field in [".decision", ".read"] {
        assert!(elsewhere.contains(field), "{elsewhere}");
    }
    for field in [".prior", ".components"] {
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

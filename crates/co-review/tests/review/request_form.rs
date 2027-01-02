//! The form of a request: what `co` writes into it, what reads as a gap, and what a push leaves of it.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::PullRequestRef;
use co_fixtures::tasks::{
    URL,
    pull,
};
use co_review::{
    answers::{
        AskedAt,
        NoCallers,
    },
    form::{
        Form as _,
        Moved,
        RequestAt,
        RequestForm,
    },
};

use crate::{
    answers::{
        Case,
        ONE,
        OwnEntry,
    },
    findings::Found,
    fixture::Outcome,
};

/// The head after a push.
const NEXT: &str = "cccccccccccccccccccccccccccccccccccccccc";
/// What the author writes in place of each blank.
const SAID: &[(&str, &str)] = &[
    (r#""look":"""#, r#""look":"co --version""#),
    (r#""shows":"""#, r#""shows":"the new version""#),
    (r#""read": """#, r#""read": "whole""#),
    (
        r#""components": []"#,
        r#""components": [{"name": "the call", "held": true, "why": "it has a limit", "shown": ["src/net.rs:3"]}]"#,
    ),
    (
        r#""what":"""#,
        r#""what":"A page that never answers no longer holds a reader up.""#,
    ),
    (r#""by_itself":null"#, r#""by_itself":true"#),
];

/// The one row `name`.
fn rows(name: &str) -> [String; 1] {
    [name.to_owned()]
}

impl Case {
    fn at<'a>(&'a self, pr: &'a PullRequestRef) -> AskedAt<'a> {
        AskedAt {
            task_id: &self.desk.task,
            pr,
            sha: &self.head,
            callers: &NoCallers,
            linted: None,
            kept: None,
        }
    }

    /// The form of the request that the developer gets, with nothing filled in.
    fn request_form(&self) -> Outcome<RequestForm> {
        self.form_for(&rows("Core"))
    }

    /// The same for `rows`.
    fn form_for(&self, rows: &[String]) -> Outcome<RequestForm> {
        let pr = pull(URL);
        let co = self.desk.co("developer");
        let asked = co.asks_of_author(&self.github, self.at(&pr), rows)?;
        let at = RequestAt {
            request: &pr,
            head: &self.head,
            files: &["src/net.rs".to_owned()],
            has_text: false,
            rows: (&self.desk.task.parse()?, rows),
        };
        Ok(co.request_form(&at, &asked)?)
    }

    /// `form` with each text of `said` in place of the blank before it, and each open question answered by a line.
    fn filled_in(
        &self,
        form: &RequestForm,
        said: &[(&str, &str)],
    ) -> Outcome<RequestForm> {
        let folder = self.desk.store().root().join("member");
        let path = RequestForm::path(&folder, &form.request);
        form.write(&path)?;
        let mut text = fs::read_to_string(&path)?;
        text = text.replace(r#""shown":"""#, r#""shown":"src/net.rs:3""#);
        text = text.replace(r#""text": """#, r#""text": "Why it is there.""#);
        for (blank, now) in said {
            text = text.replace(blank, now);
        }
        fs::write(&path, text)?;
        Ok(RequestForm::read(&path)?)
    }

    /// How many lines the task's logs hold.
    fn logged(&self) -> Outcome<usize> {
        Ok(self.record()?.lines().count())
    }
}

/// Breaks: write a blank that reads as said; name the first gap alone; ask the author nothing before the link; record a
/// question or an answer while the form is only written or checked.
#[test]
fn a_request_s_form_asks_all_at_once_and_writes_nothing() -> Outcome {
    let case = Case::open("held")?;
    let form = case.request_form()?;
    let gaps = form
        .filled()
        .err()
        .ok_or("a blank form is filled")?
        .to_string();
    for gap in [
        "the form.text: is empty",
        "the form.rows[0].look: ",
        "the form.rows[0].shows: ",
        "the form.answers[0]: is empty",
        "the form.answers[1]: is empty: answer it in `shown`: one `file:line`, or a reason in words",
        "the form's review.read: ",
        r#"the form's review.components: is empty: each component that the change can affect: {"name": "#,
        "the form.merge.what: is empty",
        "the form.merge.by_itself: is empty",
    ] {
        assert!(gaps.contains(gap), "{gap}: {gaps}");
    }
    assert!(
        !gaps.contains(".decision"),
        "it is handed in by an approve: {gaps}"
    );

    let filled = case.filled_in(&form, SAID)?.filled()?;
    let answers = filled.answers.ok_or("no answer")?;
    let pr = pull(URL);
    let co = case.desk.co("developer");
    co.may_answer(&case.github, case.at(&pr), &filled.rows, &answers.given)?;
    assert!(!fs::exists(case.record_path())?, "nothing is recorded");
    assert_eq!(filled.rows, ["Core"]);
    assert_eq!(filled.looks.len(), 1);
    assert!(
        filled
            .merge
            .by_itself
            .is_some_and(|word| word.after.is_empty())
    );
    assert!(
        filled
            .merge
            .text
            .starts_with("What: A page that never answers")
    );

    let wrong = answers.text.replace("src/net.rs:3", "src/net.rs:99");
    let refused =
        co.may_answer(&case.github, case.at(&pr), &filled.rows, &wrong.parse()?);
    assert!(refused.is_err(), "a line that is not there answers nothing");

    let given = answers.given;
    let answering = case.desk.answering(Some(&given));
    co.ask_author(&case.github, case.at(&pr), answering, false)?;
    let logged = case.logged()?;
    let again = case.request_form()?;
    let again = again.filled().err().ok_or("a blank form")?.to_string();
    assert!(!again.contains(".answers["), "{again}");
    assert_eq!(case.logged()?, logged);
    Ok(())
}

/// Breaks: ask about the owner's points only once the request is linked for the row that builds them; or refuse the answers
/// before that link.
#[test]
fn a_request_s_form_asks_about_the_points_of_a_row_before_its_link() -> Outcome {
    let case = Case::unnamed("off")?;
    let stream = rows("Stream");
    let form = case.form_for(&stream)?;
    let gaps = form.filled().err().ok_or("a blank form")?.to_string();
    assert_eq!(gaps.matches("the form.answers[").count(), 2, "{gaps}");
    // A point takes no reason alone, and says so before one is written.
    assert_eq!(gaps.matches("nor with a reason alone").count(), 2, "{gaps}");

    let answers = case.filled_in(&form, SAID)?.filled()?.answers;
    let given = answers.ok_or("no answer")?.given;
    let pr = pull(URL);
    let co = case.desk.co("developer");
    co.may_answer(&case.github, case.at(&pr), &stream, &given)?;
    let unasked = co.may_answer(&case.github, case.at(&pr), &[], &given);
    assert!(unasked.is_err(), "no other row asks about these points");
    Ok(())
}

/// Breaks: hand in a review that its author gave of an earlier head; lose what a push left as it was; or keep an answer
/// about a file that it changed.
#[test]
fn a_push_leaves_the_text_and_the_merge_and_asks_the_review_again() -> Outcome {
    let mut case = Case::open("held")?;
    let old = case.filled_in(&case.request_form()?, SAID)?;
    let same = case.request_form()?.keeping(old.clone(), None)?;
    same.filled()?;

    case.push(NEXT, ONE);
    let other = Moved::Files(BTreeSet::from(["src/other.rs".to_owned()]));
    let kept = case.request_form()?.keeping(old.clone(), Some(&other))?;
    assert_eq!(kept.head, case.head);
    assert_ne!(kept.head, old.head);
    let gaps = kept
        .filled()
        .err()
        .ok_or("no review of this head")?
        .to_string();
    let lines: Vec<&str> = gaps.lines().collect();
    assert_eq!(lines.len(), 1, "{gaps}");
    assert!(lines[0].starts_with("the form's review.read: "), "{gaps}");

    let own = Moved::Files(BTreeSet::from(["src/net.rs".to_owned()]));
    let asked = case.request_form()?.keeping(old, Some(&own))?;
    let gaps = asked.filled().err().ok_or("no answer stands")?.to_string();
    assert!(gaps.contains("the form.answers[0]: is empty"), "{gaps}");
    assert!(!gaps.contains(".merge"), "{gaps}");
    Ok(())
}

/// Breaks: send a merge line that waits for its own request, or one that a person merges and that waits for others.
#[test]
fn a_merge_that_can_t_be_is_a_gap() -> Outcome {
    let case = Case::open("held")?;
    let form = case.filled_in(&case.request_form()?, SAID)?;
    let own = format!(r#""after":["{URL}"]"#);
    let gaps = case.filled_in(&form, &[(r#""after":[]"#, &own)])?.filled();
    let gaps = gaps.err().ok_or("it waits for itself")?.to_string();
    assert!(gaps.contains("the form.merge.after: "), "{gaps}");
    let other = r#""after":["https://github.com/xgreenx/co/pull/1"]"#;
    let person = [
        (r#""after":[]"#, other),
        (r#""by_itself":true"#, r#""by_itself":false"#),
    ];
    let gaps = case.filled_in(&form, &person)?.filled();
    let gaps = gaps.err().ok_or("a person's merge waits")?.to_string();
    assert!(
        gaps.contains("only a request that merges by itself"),
        "{gaps}"
    );
    Ok(())
}

/// Breaks: take from the form, with a push, what its author said of a finding; hide the fields that the answer takes; count an
/// empty one as said; or take a line of a file for the name of a test.
#[test]
fn an_answer_to_a_finding_outlasts_a_push() -> Outcome {
    let mut case = Case::by_role()?;
    let found = Found {
        place: "src/net.rs:1",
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
    case.changes("peer", &[found], &answers)?;
    let form = case.request_form()?;
    let refused = |said: &[(&str, &str)]| -> Outcome<String> {
        let gaps = case.filled_in(&form, &[SAID, said].concat())?.filled();
        Ok(gaps.err().map(|gaps| gaps.to_string()).unwrap_or_default())
    };
    let blank = refused(&[])?;
    assert!(
        blank.contains("names the `commit` that mends it"),
        "{blank}"
    );
    let commit = (
        r#""commit":"""#,
        r#""commit":"cccccccccccccccccccccccccccccccccccccccc""#,
    );
    let placed = refused(&[commit, (r#""test":"""#, r#""test":"tests/net.rs:30""#)])?;
    assert!(
        placed.contains(r#"not the place "tests/net.rs:30""#),
        "{placed}"
    );
    let named = refused(&[commit, (r#""test":"""#, r#""test":"a_page_ends""#)])?;
    assert_eq!(named, "");
    let stays = (r#""stays":"""#, r#""stays":"it has a limit""#);
    let old = case.filled_in(&form, &[stays])?;
    case.push(NEXT, ONE);
    let own = Moved::Files(BTreeSet::from(["src/net.rs".to_owned()]));
    for moved in [None, Some(&own)] {
        let kept = case.request_form()?.keeping(old.clone(), moved)?;
        let text = serde_json::to_string(&kept)?;
        assert_eq!(text.matches("it has a limit").count(), 1, "{text}");
    }
    Ok(())
}

/// Breaks: take places alone for a reason, several of them, also joined by a word, or one written with a space, with a
/// word for its line or without its line; or refuse a reason that names a place.
#[test]
fn places_alone_are_no_reason() -> Outcome {
    let case = Case::open("held")?;
    let form = case.request_form()?;
    let says = |shown: &str| {
        let said = [&[("src/net.rs:3", shown)], SAID].concat();
        case.filled_in(&form, &said)
    };
    for places in [
        "src/net.rs:99, src/net.rs:3",
        "src/net.rs:99 src/net.rs:3",
        "src/net.rs 88",
        "src/net.rs: 88",
        "src/net.rs :88",
        "src/net.rs:3, 88",
        "src/net.rs, src/cmd.rs",
        "Makefile: 88",
        "src/net.rs:99 and src/net.rs:3",
        "src/net.rs:99 or src/net.rs:3",
        "src/net.rs:99 & src/net.rs:3",
        "src/net.rs line 88",
        "src/net.rs, line 88",
        "Line 88, src/net.rs",
        "src/net.rs lines 88-90",
        "src/net.rs (line 88)",
        "src/net.rs [88], (src/cmd.rs).",
        ".gitignore (88)",
        "Makefile: (88)",
        "Makefile (:88)",
        "Makefile: (88), (90)",
        "Makefile: (88),(90)",
        "app/(marketing)/page.tsx:12, src/net.rs:3",
        "site/src/pages/[favicon].svg.js: 88",
        "(site/src/pages/[favicon].svg.js:88), app/(marketing)/page.tsx (:12)",
    ] {
        let refused = says(places)?.filled().err().ok_or(places)?.to_string();
        assert_eq!(
            refused.matches("one line goes into each entry").count(),
            2,
            "{refused}"
        );
    }
    for reason in [
        "src/net.rs:3 has the limit already",
        "no caller waits: 3 of them read a file",
        "src/net.rs:3 and src/cmd.rs:1 have the limit",
        "src/net.rs line 3 has the limit already",
        "src/net.rs (line 3) has the limit already",
    ] {
        says(reason)?.filled()?;
    }
    Ok(())
}

/// Breaks: refuse a reason where no line fits; take a word that names no line, or a reason alone about a point of the
/// owner; or name the first answer alone that does not stand.
#[test]
fn a_reason_stands_where_no_line_fits_and_each_wrong_answer_is_named() -> Outcome {
    let case = Case::open("held")?;
    let pr = pull(URL);
    let co = case.desk.co("developer");
    let form = case.request_form()?;
    let says = |shown: &str| {
        let said = [&[("src/net.rs:3", shown)], SAID].concat();
        case.filled_in(&form, &said)
    };
    let reason = says("I searched the callers and found none")?.filled()?;
    let given = reason.answers.ok_or("no answer")?.given;
    co.may_answer(&case.github, case.at(&pr), &reason.rows, &given)?;

    let word = says("src/net.rs")?.filled().err().ok_or("no line")?;
    let word = word.to_string();
    assert_eq!(word.matches("or a reason in words").count(), 2, "{word}");

    let gone = says("src/net.rs:99")?.filled()?;
    let given = gone.answers.ok_or("no answer")?.given;
    let refused = co.may_answer(&case.github, case.at(&pr), &gone.rows, &given);
    let refused = refused.err().ok_or("no such line")?.to_string();
    assert_eq!(
        refused.matches("is no line with text").count(),
        2,
        "{refused}"
    );

    let case = Case::unnamed("off")?;
    let form = case.form_for(&rows("Stream"))?;
    let said = [&[("src/net.rs:3", "it is built as he asked")], SAID].concat();
    let gaps = case.filled_in(&form, &said)?.filled();
    let gaps = gaps.err().ok_or("a reason alone")?.to_string();
    assert_eq!(gaps.matches("nor with a reason alone").count(), 2, "{gaps}");
    Ok(())
}

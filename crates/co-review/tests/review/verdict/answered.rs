//! What the author of a change says of the findings of its reviews.

use co_core::{
    Answer,
    Answered,
    Raised,
};
use co_store::task::Task;

use super::{
    Clone,
    Typed,
};
use crate::{
    findings::{
        AnswerDoc,
        Doc,
        FIXED,
        Found,
        Judged,
        KEPT,
        OPEN,
        SMALL,
    },
    fixture::Outcome,
};

/// A finding in the clone's own file.
const FAULT: Found = Found {
    place: "a.txt:1",
    ..KEPT
};
const NIT: Found = Found {
    place: "a.txt:2",
    ..SMALL
};
/// The author of PR 9 and a reviewer of its role, by their keys, and the reviewer as the task names it.
const AUTHOR: &str = "developer";
const READER: &str = "peer";
const READER_NAME: &str = "dry-peer";

impl Clone {
    /// The change after `READER` found `FAULT` and `NIT` at its first head.
    fn faulted() -> Outcome<(Clone, String)> {
        let clone = Clone::open(100)?;
        let task = clone.says(READER, 0, Doc::of("changes", &[FAULT, NIT]))?;
        let given = task.verdicts().next_back().ok_or("a verdict")?.at;
        Ok((clone, given.to_string()))
    }

    /// `doc` as `key`'s verdict at the head `nth`.
    fn says(&self, key: &str, nth: usize, doc: Doc<'_>) -> Outcome<Task> {
        self.typed(
            key,
            &self.heads[nth],
            Typed {
                doc,
                clone: true,
                on_behalf: None,
                name: "",
            },
        )
    }

    /// What `key` is told whose verdict `doc` at the head `nth` is refused.
    fn refuses(&self, key: &str, nth: usize, doc: Doc<'_>) -> String {
        let refused = self.says(key, nth, doc).err();
        refused.map(|e| e.to_string()).unwrap_or_default()
    }
}

fn approve<'a>(answers: &[AnswerDoc<'a>]) -> Doc<'a> {
    let mut doc = Doc::of("approve", &[]);
    doc.answered = answers.to_vec();
    doc
}

fn answer<'a>(given: &'a str, commit: Option<&'a str>) -> AnswerDoc<'a> {
    AnswerDoc {
        by: READER_NAME,
        given,
        finding: 1,
        commit,
        test: None,
        stays: None,
    }
}

/// Breaks: take the author's approve over a finding without a word on it; ask for one on a small finding too; or lose what
/// the author says on the way to the log, the thread or the next reader.
#[test]
fn the_author_answers_each_finding_before_it_approves() -> Outcome {
    let (clone, given) = Clone::faulted()?;
    let refused = clone.refuses(AUTHOR, 1, approve(&[]));
    assert!(
        refused.contains(&format!("1 of {READER_NAME} at {given} (medium, a.txt:1)"))
            && !refused.contains("a.txt:2"),
        "{refused}"
    );
    let mend = clone.heads[1].clone();
    let tested = AnswerDoc {
        test: Some("b1::line"),
        ..answer(&given, Some(&mend))
    };
    let task = clone.says(AUTHOR, 1, approve(&[tested]))?;
    let last = task.verdicts().next_back().ok_or("a verdict")?;
    let commit = mend.parse()?;
    let said = Answered {
        raised: Raised {
            by: format!("local_{READER}"),
            at: given.parse()?,
            finding: 1,
        },
        answer: Answer::Mended {
            commit,
            test: Some("b1::line".to_owned()),
        },
    };
    assert_eq!(last.body.answered, [said]);
    let shown = format!("mended in {mend}, shown by the test `b1::line`");
    assert!(clone.bench.thread().contains(&format!(
        "Answers to the findings:\n- 1 of {READER_NAME} at {given}: {shown}"
    )));
    let read = clone.diff(READER, false, None)?;
    assert!(
        read.contains(&format!("drops the row.\n   its author says: {shown}")),
        "{read}"
    );
    Ok(())
}

/// Breaks: take a commit that the change lacks, one that was there as the finding was raised, or a test that no file holds; or
/// a finding that nobody raised, one that is answered twice, or an answer that says neither or both.
#[test]
fn an_answer_names_what_is_there() -> Outcome {
    let (clone, given) = Clone::faulted()?;
    let [first, second, third] = [0, 1, 2].map(|nth| clone.heads[nth].clone());
    let good = answer(&given, Some(&second));
    for (answers, why) in [
        (vec![answer(&given, Some(&third))], "does not hold"),
        (vec![answer(&given, Some(&first))], "holds"),
        (
            vec![AnswerDoc {
                test: Some("b1::never_written"),
                ..good
            }],
            "no file of",
        ),
        (vec![AnswerDoc { finding: 3, ..good }], "is not open"),
        (vec![good, good], "answered twice"),
    ] {
        let refused = clone.refuses(AUTHOR, 1, approve(&answers));
        assert!(refused.contains(why), "{why}: {refused}");
    }
    let neither = clone.refuses(AUTHOR, 1, approve(&[answer(&given, None)]));
    assert!(neither.contains("names the `commit`"), "{neither}");
    let both = AnswerDoc {
        stays: Some("as it was"),
        ..good
    };
    let both = clone.refuses(AUTHOR, 1, approve(&[both]));
    assert!(both.contains("names the `commit`"), "{both}");
    let theirs = clone.refuses(
        READER,
        1,
        approve(&[good]).after(&[
            FIXED,
            Judged {
                finding: 2,
                ..FIXED
            },
        ]),
    );
    assert!(
        theirs.contains("the word of the change's author"),
        "{theirs}"
    );
    Ok(())
}

/// Breaks: take an answer from before for one in the review of a later commit; or keep back what the author said then.
#[test]
fn each_review_of_the_author_answers_what_is_still_open() -> Outcome {
    let (clone, given) = Clone::faulted()?;
    let stays = AnswerDoc {
        stays: Some("nobody calls it"),
        ..answer(&given, None)
    };
    clone.says(AUTHOR, 1, approve(&[stays]))?;
    let last = format!(
        "{{\"by\":\"{READER_NAME}\",\"given\":\"{given}\",\"finding\":1,\"stays\":\"nobody calls it\"}}"
    );
    let refused = clone.refuses(AUTHOR, 2, approve(&[]));
    assert!(refused.contains(&last), "{refused}");
    let asked = clone.diff(AUTHOR, false, None)?;
    assert!(
        asked.contains(&format!("{last}\n1. medium, now, a.txt:1: drops the row.")),
        "{asked}"
    );
    let ends = [
        FIXED,
        Judged {
            finding: 2,
            ..FIXED
        },
    ];
    clone.says(READER, 1, Doc::of("approve", &[]).after(&ends))?;
    clone.says(AUTHOR, 2, approve(&[]))?;
    Ok(())
}

/// Break: ask only for the findings of whoever's `changes` stands, and one that another member's rests on has no answer.
#[test]
fn a_finding_that_another_s_changes_leaves_open_is_answered_too() -> Outcome {
    let (clone, given) = Clone::faulted()?;
    let bench = &clone.bench;
    bench.hire("local_dev-8", "dev-8", "developer", super::CLAUDE)?;
    let open = [OPEN, Judged { finding: 2, ..OPEN }];
    let rests = Doc::of("changes", &[]).lifting_of(&given, READER_NAME, &open);
    clone.says("dev-8", 1, rests)?;
    let refused = clone.refuses(AUTHOR, 2, approve(&[]));
    assert!(refused.contains("(medium, a.txt:1)"), "{refused}");
    Ok(())
}

//! Which of its role's questions a reviewer is asked as a row of the plan goes on: at a later head, beside another
//! reviewer, on another pull request.

use std::{
    fs,
    iter,
};

use co_core::{
    Assigned,
    PrLinked,
    PrRow,
    Sha,
    Verdict,
};
use co_fixtures::tasks::{
    HEAD,
    URL,
    pull,
};
use co_review::{
    answers::{
        AskedAt,
        NoCallers,
    },
    outside::ChangedFile,
    scope::HeadFiles,
    sets::Questions,
};

use crate::{
    answers::{
        Case,
        OwnEntry,
    },
    findings::{
        Found,
        SMALL,
    },
    fixture::{
        Outcome,
        approve,
    },
};

/// Seven questions of a developer, three at a time and the first two first.
const PICKS: &str = r#"
author = "Show each."
reviewer = "Before your verdict."
asked_at_once = { small = 3, large = 4, lines = 10, review = 3, first = 2 }
[[set]]
name = "own-first"
role = "developer"
any = true
question = [
    { name = "caller", text = "Who calls it?", card = "cards/developer.md:1" },
    { name = "same", text = "Is it there already?", card = "cards/developer.md:2" },
    { name = "simpler", text = "Is there a simpler way?", card = "cards/developer.md:3" },
]
[[set]]
name = "own-shape"
role = "developer"
scopes = ["stored-shape"]
question = [{ name = "shape", text = "Who reads it?", card = "cards/developer.md:4" }]
[[set]]
name = "own-sql"
role = "developer"
scopes = ["sql"]
question = [{ name = "plan", text = "Which index?", card = "cards/developer.md:5" }]
[[set]]
name = "own-last"
role = "developer"
any = true
question = [
    { name = "names", text = "Is it named for what it is?", card = "cards/developer.md:6" },
    { name = "hack", text = "Is it a hack?", card = "cards/developer.md:7" },
]
"#;
const SCOPES: &str = r#"
comment = '^\s*//'
[[scope]]
name = "stored-shape"
files = ['\.rs$']
added = ['Serialize']
[[scope]]
name = "sql"
files = ['\.rs$']
added = ['SELECT']
"#;
/// The change with a stored shape, and with a statement beside it.
const SHAPE: &[&str] = &["#[derive(Serialize)]", "struct Row;"];
const STATEMENT: &[&str] = &[
    "#[derive(Serialize)]",
    "struct Row;",
    "const Q: &str = \"SELECT 1\";",
];

/// The head called by the digit `n`.
fn head(n: u8) -> String {
    n.to_string().repeat(40)
}

impl Case {
    /// PR 9 with a stored shape, read by the developers `peer` and `second`.
    fn picks() -> Outcome<Case> {
        let mut case = Case::by_role()?;
        case.set("questions.toml", PICKS)?;
        case.set("scopes.toml", SCOPES)?;
        case.push(HEAD, SHAPE);
        let second = Assigned {
            role: "developer".into(),
            member: "local_second".into(),
            name: "dry-second".into(),
            repo: None,
            reviews: "local_developer".into(),
        };
        case.desk.write_to(&case.desk.task, "manager", second)?;
        Ok(case)
    }

    /// Links each pull request but PR 9, and gives each its row.
    fn of_rows(&mut self, prs: &[(&str, Option<&str>)]) -> Outcome {
        for &(url, row) in prs {
            let linked = PrLinked {
                url: pull(url).into(),
                author: String::new(),
            };
            if url != URL {
                self.desk.write_to(&self.desk.task, "developer", linked)?;
                self.github.add(url, HEAD, &["src/net.rs"]);
            }
            if let Some(row) = row {
                let of = PrRow {
                    url: pull(url).into(),
                    row: row.to_owned(),
                    beside: Vec::new(),
                };
                self.desk.write_to(&self.desk.task, "developer", of)?;
            }
        }
        Ok(())
    }

    /// The names of the questions `key` is asked about `url` at the head of the change.
    fn names(&self, key: &str, url: &str) -> Outcome<Vec<String>> {
        Ok(names(&self.said(key, url)?))
    }

    /// What `key` is asked about `url` at the head of the change.
    fn said(&self, key: &str, url: &str) -> Outcome<String> {
        let at = AskedAt {
            task_id: &self.desk.task,
            pr: &pull(url),
            sha: &self.head,
            callers: &NoCallers,
            linted: None,
            kept: None,
        };
        let asked = self.desk.co(key).ask_reviewer(&self.github, at, None)?;
        Ok(asked.ok_or("nothing")?.said)
    }

    /// The approve of `key` on PR 9 at `sha`, on record without an answer.
    fn approved(&self, key: &str, sha: &Sha) -> Outcome {
        let given = Verdict {
            sha: Some(sha.clone()),
            ..approve(URL, "developer", &["developer"])
        };
        self.desk.write_to(&self.desk.task, key, given)
    }
}

/// The questions that `said` lists.
fn names(said: &str) -> Vec<String> {
    let listed = said.lines().filter_map(|line| line.strip_prefix("- "));
    let name = |line: &str| line.split([' ', ':']).next().unwrap_or_default().to_owned();
    listed.map(name).collect()
}

/// Breaks: leave out the role's first two; put one that fits by its scope after those that fit any
/// change.
#[test]
fn a_first_review_is_asked_the_role_s_first_then_what_fits_the_change() -> Outcome {
    let case = Case::picks()?;
    assert_eq!(case.names("peer", URL)?, ["caller", "same", "shape"]);
    Ok(())
}

/// Breaks: order a first look by lines of its own; leave out the scopes of the change.
#[test]
fn a_first_look_without_a_store_asks_what_the_first_review_is_asked() -> Outcome {
    let case = Case::picks()?;
    let asked = case.said("peer", URL)?;
    let questions = Questions::of(&case.desk.build)?.ok_or("no questions")?;
    let change = SHAPE.join("\n");
    let patch = format!("@@ -0,0 +1,{} @@\n+{}", SHAPE.len(), SHAPE.join("\n+"));
    let file = ChangedFile {
        path: "src/net.rs",
        patch: &patch,
        text: &change,
    };

    let first = questions.first_look(&"developer".into(), &[file], &HeadFiles::new());

    assert_eq!(names(&first), ["caller", "same", "shape"]);
    assert!(asked.contains(&first), "{asked}\n---\n{first}");
    Ok(())
}

/// Breaks: count by the reviewer; hand out the picks of a verdict without recording them at once.
#[test]
fn two_reviewers_at_one_head_share_no_question() -> Outcome {
    let case = Case::picks()?;
    case.names("peer", URL)?;
    assert_eq!(case.names("second", URL)?, ["simpler", "names", "hack"]);

    let case = Case::picks()?;
    let peer = names(&case.own_refused("peer", &[], &[])?);
    let second = names(&case.own_refused("second", &[], &[])?);
    assert_eq!(peer, ["caller", "same", "shape"]);
    assert_eq!(second, ["simpler", "names", "hack"]);
    Ok(())
}

/// Breaks: count by the head; put the role's order before what the change since touches; ask at random once all were
/// asked.
#[test]
fn each_later_head_is_asked_what_was_not_asked_yet_then_the_longest_ago() -> Outcome {
    let mut case = Case::picks()?;
    case.names("peer", URL)?;
    case.approved("peer", &case.head)?;
    case.push(&head(1), STATEMENT);
    assert_eq!(case.names("peer", URL)?, ["plan", "simpler", "names"]);
    case.approved("peer", &case.head)?;
    case.push(&head(2), STATEMENT);
    assert_eq!(case.names("peer", URL)?, ["hack", "caller", "same"]);
    Ok(())
}

/// Break: ask one whose scope the change is not in, where nothing else is left that nobody was asked.
#[test]
fn a_question_of_another_scope_is_never_asked() -> Outcome {
    let mut case = Case::picks()?;
    for key in ["peer", "second"] {
        case.names(key, URL)?;
        case.approved(key, &case.head)?;
    }
    case.push(&head(1), SHAPE);
    assert_eq!(case.names("peer", URL)?, ["caller", "same", "shape"]);
    Ok(())
}

/// Break: count a question as asked where its reviewer left without a verdict.
#[test]
fn a_head_left_without_a_verdict_uses_up_no_question() -> Outcome {
    let mut case = Case::picks()?;
    case.names("peer", URL)?;
    case.push(&head(1), SHAPE);
    assert_eq!(case.names("second", URL)?, ["caller", "same", "shape"]);
    Ok(())
}

/// Breaks: pick anew for a reviewer who asks again at one head; record it twice.
#[test]
fn a_reviewer_keeps_its_questions_at_one_head() -> Outcome {
    let case = Case::picks()?;
    let first = case.names("peer", URL)?;
    case.names("second", URL)?;
    assert_eq!(case.names("peer", URL)?, first);
    assert_eq!(names(&case.own_refused("peer", &[], &[])?), first);
    assert_eq!(
        case.recorded("review-asked")?.len(),
        2,
        "once for each reviewer"
    );
    Ok(())
}

/// Breaks: never ask again whether a finding is mended; ask it at each later head.
#[test]
fn a_question_that_led_to_a_finding_comes_back_once() -> Outcome {
    let mut case = Case::picks()?;
    let found = Found {
        place: "src/net.rs:1",
        ..SMALL
    };
    let led = OwnEntry {
        question: "same",
        shown: Some("src/net.rs:1"),
        cannot: None,
        finding: Some(1),
    };
    let asked = case.names("peer", URL)?;
    let rest = asked
        .iter()
        .filter(|name| *name != "same")
        .map(|name| OwnEntry {
            question: name.as_str(),
            shown: None,
            cannot: Some("no line shows it"),
            finding: None,
        });
    let answers: Vec<OwnEntry<'_>> = iter::once(led).chain(rest).collect();
    case.own("peer", &[found], &answers)?;
    let at = case.head.clone();
    case.push(&head(1), SHAPE);
    let said = case.before("second")?.ok_or("nothing")?;
    let mended = format!(
        "- same (by it dry-peer found \"drops the row.\" at {at}: is it mended?): Is it there already?"
    );
    assert!(said.contains(&mended), "{said}");
    assert_eq!(names(&said), ["same", "simpler", "names"]);
    assert_eq!(case.before("second")?, Some(said), "the same head");
    // It picks "hack", "caller" and "shape"; all but "hack" stand answered from the first head.
    assert_eq!(case.names("peer", URL)?, ["hack"]);
    case.approved("second", &case.head)?;
    case.push(&head(2), SHAPE);
    let later = case.before("peer")?.ok_or("nothing")?;
    assert!(!later.contains("mended"), "{later}");
    Ok(())
}

/// Breaks: start each pull request of a row over; count those of another row, or of none.
#[test]
fn another_pull_request_of_the_row_goes_on_where_the_first_stopped() -> Outcome {
    let mut case = Case::picks()?;
    let [ten, eleven, twelve] =
        [10, 11, 12].map(|n| URL.replace("/pull/9", &format!("/pull/{n}")));
    case.of_rows(&[
        (URL, Some("A")),
        (&ten, Some("A")),
        (&eleven, Some("B")),
        (&twelve, None),
    ])?;
    let first = ["caller", "same", "shape"];
    assert_eq!(case.names("peer", URL)?, first);
    assert_eq!(case.names("peer", &ten)?, ["simpler", "names", "hack"]);
    assert_eq!(case.names("peer", &eleven)?, first, "another row");
    assert_eq!(case.names("peer", &twelve)?, first, "no row");
    Ok(())
}

/// Break: read the answers of the whole task for one review, while everybody waits to write.
#[test]
fn a_review_reads_the_answers_of_its_own_row_alone() -> Outcome {
    let mut case = Case::picks()?;
    let [ten, eleven] = [10, 11].map(|n| URL.replace("/pull/9", &format!("/pull/{n}")));
    case.of_rows(&[(URL, Some("A")), (&ten, Some("A")), (&eleven, Some("B"))])?;
    let first = ["caller", "same", "shape"];
    assert_eq!(case.names("peer", URL)?, first);
    assert_eq!(case.names("peer", &eleven)?, first);
    let folder = case.desk.path("answers");
    let of_eleven = fs::read_dir(&folder)?
        .map(|entry| Ok(entry?.path()))
        .collect::<Outcome<Vec<_>>>()?
        .into_iter()
        .find(|path| path.to_string_lossy().ends_with("-11.jsonl"));
    // Whoever reads these fails.
    fs::write(of_eleven.ok_or("no answers of 11")?, "no line\n")?;
    fs::write(case.desk.path("answers.jsonl"), "no line\n")?;
    assert_eq!(case.names("peer", &ten)?, ["simpler", "names", "hack"]);
    assert_eq!(case.names("peer", URL)?, first);
    assert!(case.names("peer", &eleven).is_err());
    Ok(())
}

/// Break: go by the order of the pull requests in the task, and what the later one was asked first counts as the newest.
#[test]
fn the_question_that_waited_longest_comes_first_whichever_pull_request_asked_it()
-> Outcome {
    let mut case = Case::picks()?;
    let ten = URL.replace("/pull/9", "/pull/10");
    case.of_rows(&[(URL, Some("A")), (&ten, Some("A"))])?;
    case.desk.go_to("2026-12-17T11:00:00Z".parse()?);
    let first = case.names("peer", &ten)?;
    case.desk.go_to("2026-12-17T12:00:00Z".parse()?);
    assert_ne!(case.names("peer", URL)?, first);
    case.approved("peer", &case.head)?;

    case.push(&head(1), SHAPE);
    case.desk.go_to("2026-12-17T13:00:00Z".parse()?);
    assert_eq!(case.names("peer", URL)?, first);
    Ok(())
}

/// Break: take lines that name only questions the settings hold no longer for a review of the role.
#[test]
fn questions_of_older_settings_make_no_review_the_later_one() -> Outcome {
    let case = Case::by_role()?;
    case.names("peer", URL)?;
    case.set("questions.toml", PICKS)?;
    case.set("scopes.toml", SCOPES)?;
    assert_eq!(case.names("peer", URL)?, ["caller", "same", "shape"]);
    Ok(())
}

/// Break: ask one question twice in one review, or none, where the role has fewer than a review asks.
#[test]
fn a_role_with_fewer_questions_than_places_is_asked_each_once() -> Outcome {
    let case = Case::picks()?;
    case.set(
        "questions.toml",
        &PICKS.replace("review = 3", "review = 30"),
    )?;
    let all = ["caller", "same", "shape", "simpler", "names", "hack"];
    assert_eq!(case.names("peer", URL)?, all);
    let again = ["caller", "same", "simpler", "shape", "names", "hack"];
    assert_eq!(case.names("second", URL)?, again, "in the file's order");
    Ok(())
}

/// Breaks: round half of seven down; ask one that does not fit before one that does, or say nothing of it; ask it anew
/// before one that nobody was asked.
#[test]
fn half_of_the_list_is_asked_and_filled_with_what_does_not_fit() -> Outcome {
    let mut case = Case::picks()?;
    let half = PICKS.replace("review = 3", "review = \"half\"");
    case.set("questions.toml", &half)?;
    assert_eq!(
        case.names("peer", URL)?,
        ["caller", "same", "shape", "simpler"]
    );

    case.set(
        "questions.toml",
        &half.replace("any = true", "scopes = [\"sql\"]"),
    )?;
    case.push(&head(1), SHAPE);
    let said = case.before("peer")?.ok_or("nothing")?;
    assert_eq!(names(&said), ["shape", "caller", "same", "simpler"]);
    let unfit = "(it does not fit the change: one word answers it)";
    assert!(said.contains(&format!("- caller {unfit}")), "{said}");
    assert_eq!(said.matches(unfit).count(), 3, "{said}");
    assert_eq!(
        case.names("second", URL)?,
        ["shape", "plan", "names", "hack"]
    );
    Ok(())
}

/// Breaks: ask it at the first review alone; ask it after the others; let it take the place of the role's first two.
#[test]
fn a_question_for_each_review_is_asked_at_every_head_and_of_every_reviewer() -> Outcome {
    let mut case = Case::picks()?;
    let last = "name = \"own-last\"\n";
    let each = PICKS.replace(last, &format!("{last}each_review = true\n"));
    case.set("questions.toml", &each.replace("review = 3", "review = 4"))?;
    assert_eq!(
        case.names("peer", URL)?,
        ["names", "hack", "caller", "same"]
    );
    assert_eq!(
        case.names("second", URL)?,
        ["names", "hack", "shape", "simpler"]
    );
    case.approved("peer", &case.head)?;
    case.push(&head(1), STATEMENT);
    assert_eq!(case.names("peer", URL)?[..2], ["names", "hack"]);
    Ok(())
}

/// Breaks: take the answer of an earlier head for one at this head; ask it again at the head it was answered at; ask the
/// others again too; or drop an answer that says the same as the one before.
#[test]
fn an_answer_to_a_question_for_each_review_stands_at_its_own_head_alone() -> Outcome {
    let mut case = Case::picks()?;
    let last = "name = \"own-last\"\n";
    let each = PICKS.replace(last, &format!("{last}each_review = true\n"));
    case.set("questions.toml", &each.replace("review = 3", "review = 30"))?;
    let answer = |question| OwnEntry {
        question,
        shown: None,
        cannot: Some("nothing to show"),
        finding: None,
    };
    let of_each = ["names", "hack"].map(answer);
    let of_others = ["caller", "same", "shape", "simpler"].map(answer);
    let all = [&of_each[..], &of_others[..]].concat();
    assert_eq!(case.own("peer", &[], &all)?, "");
    assert_eq!(case.own("peer", &[], &[])?, "", "at the same head");

    case.push(&head(1), SHAPE);
    let refused = case.own_refused("peer", &[], &[])?;
    assert_eq!(names(&refused), ["names", "hack"], "{refused}");
    assert_eq!(case.names("peer", URL)?, ["names", "hack"]);
    assert_eq!(case.own("peer", &[], &of_each)?, "");
    assert_eq!(case.own("peer", &[], &[])?, "", "the same words are kept");
    Ok(())
}

/// Breaks: fill the half up with it where it does not fit; let it take the place of another where it does.
#[test]
fn a_question_for_each_review_of_a_scope_stands_beside_the_half() -> Outcome {
    let mut case = Case::picks()?;
    let each = "scopes = [\"sql\"]\neach_review = true";
    let half = PICKS
        .replace("scopes = [\"sql\"]", each)
        .replace("any = true", "scopes = [\"stored-shape\"]")
        .replace("review = 3", "review = \"half\"");
    case.set("questions.toml", &half)?;
    case.push(&head(1), &["struct Row;"]);
    assert_eq!(case.names("peer", URL)?, ["caller", "same", "simpler"]);
    assert_eq!(case.names("second", URL)?, ["shape", "names", "hack"]);
    case.push(&head(2), STATEMENT);
    let asked = case.names("peer", URL)?;
    assert_eq!((asked[0].as_str(), asked.len()), ("plan", 4));
    Ok(())
}

/// Break: put it to a change that its set does not fit.
#[test]
fn a_question_for_each_review_waits_for_a_change_that_it_fits() -> Outcome {
    let case = Case::picks()?;
    let sql = "scopes = [\"sql\"]";
    case.set(
        "questions.toml",
        &PICKS.replace(sql, &format!("{sql}\neach_review = true")),
    )?;
    assert_eq!(case.names("peer", URL)?, ["caller", "same", "shape"]);
    Ok(())
}

/// Breaks: put it to one role alone; ask it after the role's own; ask the author too; do any of it to one that an approve
/// alone waits for.
#[test]
fn a_question_for_each_review_of_no_role_is_asked_of_every_role() -> Outcome {
    for key in ["each_review", "approve"] {
        let every = format!(
            "[[set]]\nname = \"every\"\nany = true\n{key} = true\n\
                 question = [{{ name = \"ways\", text = \"Which other ways?\", card = \"cards/developer.md:8\" }}]\n"
        );
        let case = Case::picks()?;
        case.set("questions.toml", &format!("{PICKS}{every}"))?;
        assert_eq!(case.names("peer", URL)?, ["ways", "caller", "same"]);
        assert_eq!(case.names("second", URL)?, ["ways", "shape", "simpler"]);

        let case = Case::picks()?;
        let of_others = PICKS.replace("role = \"developer\"", "role = \"architect\"");
        case.set("questions.toml", &format!("{of_others}{every}"))?;
        assert_eq!(case.names("peer", URL)?, ["ways"]);
        let author = case.linked("developer", None, true)?;
        assert!(!author.contains("Which other ways?"), "{author}");
    }
    Ok(())
}

/// Breaks: let a verdict with `changes` wait for it; let an approve through without it; take the answer from an earlier
/// head for a later one; or say of none at the diff that it waits for the approve.
#[test]
fn a_question_at_an_approve_waits_for_the_approve_and_is_answered_at_its_head() -> Outcome
{
    let cannot = |question: &'static str| OwnEntry {
        question,
        shown: None,
        cannot: Some("no line shows it"),
        finding: None,
    };
    let claims = "[[set]]\nname = \"claims\"\nrole = \"developer\"\nany = true\napprove = true\n\
                  question = [{ name = \"claim\", text = \"Is each claim true?\", card = \"cards/developer.md:9\" }]\n";
    let found = Found {
        place: "src/net.rs:1",
        mend: "now",
        ..SMALL
    };
    let mut case = Case::picks()?;
    case.set("questions.toml", &format!("{PICKS}{claims}"))?;

    let said = case.said("peer", URL)?;
    assert_eq!(names(&said), ["claim", "caller", "same"]);
    let marked = "- claim (only an approve waits for its answer): Is each claim true?\n";
    assert!(said.contains(marked), "{said}");

    let open = case.changes_refused("peer", &[found], &[cannot("caller")])?;
    assert_eq!(names(&open), ["same"]);
    case.changes("peer", &[found], &[cannot("same")])?;
    assert_eq!(names(&case.own_refused("peer", &[], &[])?), ["claim"]);
    case.own("peer", &[], &[cannot("claim")])?;
    case.own("peer", &[], &[])?;

    case.push(&head(1), SHAPE);
    let others = ["shape", "simpler"].map(cannot);
    let open = case.own_refused("peer", &[], &others)?;
    assert_eq!(names(&open), ["claim"], "the answer of the first head");
    assert_eq!(names(&case.said("peer", URL)?), ["claim"]);
    case.changes("peer", &[found], &[])?;
    case.own("peer", &[], &[cannot("claim")])?;
    Ok(())
}

/// Break: know what a member answered by its session alone, and what one who wrote a part said from that work answers for the
/// review that they give apart from it.
#[test]
fn an_answer_from_the_work_answers_nothing_in_the_review_apart() -> Outcome {
    let case = Case::picks()?;
    let pr = pull(URL);
    case.desk.writes_a_part("peer", &pr)?;
    let asked = case.names("peer", URL)?;
    let known = ["names", "hack", "caller", "same", "shape", "simpler"];
    let put = known
        .into_iter()
        .filter(|name| asked.iter().any(|one| one == name));
    let answers: Vec<OwnEntry<'_>> = put
        .map(|question| OwnEntry {
            question,
            shown: None,
            cannot: Some("nothing to show"),
            finding: None,
        })
        .collect();
    assert_eq!(case.own("peer", &[], &answers)?, "");
    assert_eq!(case.own("peer", &[], &[])?, "", "the work is answered");

    case.desk.begins_review("peer", "developer", &pr)?;
    assert_eq!(case.names("peer", URL)?, asked, "the review is asked");
    let refused = case.own_refused("peer", &[], &[])?;
    assert_eq!(names(&refused), asked, "{refused}");
    assert_eq!(case.own("peer", &[], &answers)?, "");
    assert_eq!(case.own("peer", &[], &[])?, "", "the review is answered");
    Ok(())
}

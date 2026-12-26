//! What an author is asked about the other side of each bond of its rows, before its request is ready.

use co_core::{
    Body,
    PrRow,
    PrSettled,
    PrState,
    ReposAdded,
    TaskId,
};
use co_fixtures::tasks::{
    HEAD,
    REPO,
    URL,
    commit_id,
    linked,
    pull,
};
use co_github::{
    Settlement,
    Title,
};
use co_review::{
    answers::{
        AskedAt,
        GivenAnswers,
        NoCallers,
    },
    merge::{
        MergeRequest,
        Stop,
        StopKind,
    },
};

use crate::{
    answers::Case,
    fixture::{
        LATER,
        Outcome,
        SECOND_REPO,
    },
    merge,
};

/// One question for each other side.
const BONDS: &str = r#"
author = "Answer each."
asked_at_once = { small = 1, large = 1, lines = 10 }
[bonds.question]
name = "fits"
text = "What did you compare, and does this change fit it?"
card = "cards/developer.md:4"
"#;
/// The request of the other row.
const OTHER: &str = "https://github.com/acme/infra/pull/5";
/// An answer about the first other side.
const COMPARED: &str = r#"{"answers": [{"set": "bonds", "place": 1, "question": "fits", "compared": "the fields of both"}]}"#;
/// Questions of which none is about a bond.
const SET_ALONE: &str = r#"
author = "Answer each."
asked_at_once = { small = 1, large = 1, lines = 10 }
[[set]]
name = "public"
any = true
[[set.question]]
name = "caller"
text = "Who calls it?"
card = "cards/developer.md:4"
"#;
/// A set whose one question takes the one place that the limit leaves.
const SET: &str = r#"
[[set]]
name = "public"
any = true
[[set.question]]
name = "caller"
text = "Who calls it?"
card = "cards/developer.md:4"
"#;

impl Case {
    /// PR 9 is for the row `Stream`, and `Marks` of the second repository shares the marks with it.
    fn of_bond() -> Outcome<Case> {
        let case = Case::open("off")?;
        case.set("questions.toml", BONDS)?;
        let repos = vec![SECOND_REPO.to_owned()];
        case.desk.write_as("manager", ReposAdded { repos })?;
        case.rows("open")?;
        case.is_for(URL, "Stream")?;
        Ok(case)
    }

    /// The plan, with `Marks` in `state`.
    fn rows(&self, state: &str) -> Outcome {
        let plan = format!(
            "| task | owner | files | shares | state |\n|---|---|---|---|---|\n\
             | Stream: it runs [no build] | dry-developer | {REPO} | | open |\n\
             | Marks: they show [no build] | dry-developer | {SECOND_REPO} | Stream: the marks | {state} |\n"
        );
        Ok(std::fs::write(self.desk.path("plan.md"), plan)?)
    }

    fn is_for(&self, url: &str, row: &str) -> Outcome {
        let row = PrRow {
            url: pull(url),
            row: row.to_owned(),
            beside: Vec::new(),
        };
        self.desk.write_as("local_developer", row)
    }

    /// The other row's request stands in `state` at `head`, and its merge made `commit`.
    fn other(&mut self, state: PrState, head: &str, commit: Option<&str>) {
        let settlement = Settlement {
            state,
            title: Title {
                text: "The marks".to_owned(),
                outside: false,
            },
            at: None,
            by: String::new(),
            branch: "marks".to_owned(),
            fork: false,
            head: commit_id(head),
            commit: commit.map(commit_id),
        };
        self.github.settled.insert(OTHER.to_owned(), settlement);
    }

    /// What `co pr link` prints for the author, once `answers` are recorded.
    fn compare(&self, answers: Option<&str>) -> Outcome<String> {
        let given: Option<GivenAnswers> = answers.map(str::parse).transpose()?;
        let at = AskedAt {
            task_id: &self.desk.task,
            pr: &pull(URL),
            sha: &self.head,
            callers: &NoCallers,
            linted: None,
        };
        let co = self.desk.co("developer");
        Ok(co.ask_author(&self.github, at, given.as_ref(), false)?)
    }

    /// What keeps the request from merging, once its reviews are read.
    fn stops(&self) -> Outcome<Vec<Stop>> {
        let request = MergeRequest {
            pr: pull(URL),
            sha: self.head.clone(),
            joint: false,
            unnamed: None,
            read: Some(LATER.parse()?),
            decision: None,
            reverts: None,
        };
        let mut co = self.desk.co("manager");
        let state = co.state(&self.github, &request.pr)?;
        Ok(co.stops(&self.github, &request, &state)?)
    }

    /// The one reason that a bond gives; empty where none does.
    fn unfitting(&self) -> Outcome<String> {
        Ok(match &self.stops()?[..] {
            [] => String::new(),
            [stop] if stop.kind == StopKind::Bond => stop.why.clone(),
            more => return Err(format!("{more:?}").into()),
        })
    }

    /// Why the request stays a draft; empty where nothing keeps it.
    fn kept_back(&self) -> Outcome<String> {
        let pr = self.github.prs.get(URL).ok_or("the request")?;
        let co = self.desk.co("developer");
        Ok(co.stays_draft(&self.github, pr, None)?.unwrap_or_default())
    }
}

/// The other sides that `said` lists.
fn sides(said: &str) -> Vec<&str> {
    let side = |line: &&str| line.contains("/Marks shares") && line.ends_with(": fits");
    said.lines().filter(side).collect()
}

/// What stands where nothing is left to answer.
fn done() -> String {
    format!("each question on {URL} is answered.\n")
}

/// Forty times `letter`, a commit.
fn commit(letter: &str) -> String {
    letter.repeat(40)
}

/// Breaks: ask of a row without a bond; ask nothing while the other row has no request; let the request go ready with the
/// question open; or hold it back once it is answered.
#[test]
fn a_request_waits_until_its_author_said_what_it_compared() -> Outcome {
    let mut case = Case::of_bond()?;
    let id = case.desk.task.clone();
    let alone = format!(
        "1. {id}/Marks shares the marks: it has no request yet, so its row tells: fits"
    );
    assert_eq!(sides(&case.kept_back()?), [&alone]);
    assert_eq!(case.compare(Some(COMPARED))?, done());
    assert_eq!(case.kept_back()?, "");

    case.desk.write_as("local_developer", linked(OTHER))?;
    case.is_for(OTHER, "Marks")?;
    case.other(PrState::Open, &commit("c"), None);
    let open = format!("1. {id}/Marks shares the marks: {OTHER} at ccccccc: fits");
    let why = case.kept_back()?;
    assert_eq!(
        sides(&why),
        [&open],
        "a request is another side than its row"
    );
    assert!(why.contains("What did you compare"), "{why}");
    assert!(
        why.contains(r#"{"set":"bonds","place":[1],"question":"fits","compared":""}"#),
        "{why}"
    );
    assert!(
        why.contains(&format!("co pr link {id} {URL} --answers -")),
        "{why}"
    );
    assert_eq!(sides(&case.compare(None)?), [&open]);
    assert_eq!(case.compare(Some(COMPARED))?, done());
    assert_eq!(case.kept_back()?, "");

    let case = Case::of_bond()?;
    let row = "| Alone: it runs [no build] | dry-developer | acme/app | open |";
    let plan = format!("| task | owner | files | state |\n|---|---|---|---|\n{row}\n");
    std::fs::write(case.desk.path("plan.md"), plan)?;
    assert_eq!(case.compare(None)?, "");
    assert_eq!(case.kept_back()?, "");
    Ok(())
}

/// Breaks: name the request of a row whose task stays with its members; or ask of a row that no plan has any more.
#[test]
fn a_row_that_its_author_may_not_read_or_nobody_has_is_not_asked_about() -> Outcome {
    let mut case = Case::of_bond()?;
    let kept: TaskId = case.desk.open_task("The marks")?.parse()?;
    let other = "| task | owner | files | state |\n|---|---|---|---|\n";
    let row = format!("| Marks: they show | dry-developer | {SECOND_REPO} | open |\n");
    let folder = case.desk.path("plan.md");
    let folder = folder.ancestors().nth(2).ok_or("the store")?;
    let plan = folder.join(kept.as_str()).join("plan.md");
    std::fs::write(&plan, format!("{other}{row}"))?;
    let own = format!(
        "| task | owner | files | shares | state |\n|---|---|---|---|---|\n\
         | Stream: it runs [no build] | dry-developer | {REPO} | {kept}/Marks: the marks | open |\n"
    );
    std::fs::write(case.desk.path("plan.md"), own)?;
    case.other(PrState::Open, &commit("c"), None);
    assert_eq!(
        sides(&case.compare(None)?).len(),
        1,
        "anybody reads its task"
    );
    std::fs::write(&plan, other)?;
    assert_eq!(case.compare(None)?, "", "no plan has it");
    std::fs::write(&plan, format!("{other}{row}"))?;
    case.set(
        "notes.toml",
        &format!("task = \"\"\nclosed = [\"{kept}\"]\n"),
    )?;
    assert_eq!(case.compare(None)?, "", "its texts stay with its members");
    Ok(())
}

/// Break: count it among the questions that a small change is asked at one time.
#[test]
fn no_limit_puts_the_question_off() -> Outcome {
    let case = Case::of_bond()?;
    case.set("questions.toml", &format!("{BONDS}{SET}"))?;
    let why = case.kept_back()?;
    assert_eq!(sides(&why).len(), 1, "{why}");
    assert!(why.contains("Who calls it?"), "{why}");
    Ok(())
}

/// Break: know the other side by its row and its request alone.
#[test]
fn two_things_that_two_rows_share_are_two_questions() -> Outcome {
    let case = Case::of_bond()?;
    let plan = std::fs::read_to_string(case.desk.path("plan.md"))?;
    let two = plan.replace("Stream: the marks", "Stream: the marks; Stream: the keys");
    std::fs::write(case.desk.path("plan.md"), two)?;
    assert_eq!(sides(&case.compare(None)?).len(), 2);
    let said = case.compare(Some(COMPARED))?;
    let [left] = sides(&said)[..] else {
        panic!("one is left: {said}")
    };
    assert!(
        left.starts_with("2. ") && left.contains("the keys"),
        "{said}"
    );
    Ok(())
}

/// Breaks: name the head of a merged request; take a closed one for the other side; or ask of a row that was dropped.
#[test]
fn the_other_side_is_its_merge_or_its_row_once_its_request_closed() -> Outcome {
    let mut case = Case::of_bond()?;
    case.desk.write_as("local_developer", linked(OTHER))?;
    case.is_for(OTHER, "Marks")?;
    let id = case.desk.task.clone();
    case.other(PrState::Merged, &commit("c"), Some(&commit("d")));
    assert_eq!(
        sides(&case.compare(None)?),
        [format!(
            "1. {id}/Marks shares the marks: {OTHER}, merged as ddddddd: fits"
        )]
    );
    let closed = PrSettled {
        url: pull(OTHER),
        state: PrState::Closed,
    };
    case.desk.write_as("co-watch", Body::from(closed))?;
    case.other(PrState::Closed, &commit("c"), None);
    let said = case.compare(None)?;
    assert!(sides(&said)[0].contains("no request yet"), "{said}");
    case.rows("dropped")?;
    assert_eq!(case.compare(None)?, "");
    assert_eq!(case.kept_back()?, "");
    Ok(())
}

/// Breaks: ask again at each push of the other side, or at one of this change; say nothing of an answer that the other side
/// left behind; keep an open question at an old commit; or count an answer for a commit that its author was not shown.
#[test]
fn an_answer_is_told_as_older_once_the_other_side_moved() -> Outcome {
    let mut case = Case::of_bond()?;
    case.desk.write_as("local_developer", linked(OTHER))?;
    case.is_for(OTHER, "Marks")?;
    case.other(PrState::Open, &commit("c"), None);
    case.compare(None)?;
    case.other(PrState::Open, &commit("d"), None);
    let said = case.compare(None)?;
    assert!(sides(&said)[0].contains("at ddddddd"), "{said}");

    case.other(PrState::Open, &commit("e"), None);
    assert_eq!(
        case.compare(Some(COMPARED))?,
        done(),
        "the author was shown ddddddd"
    );
    let said = case.compare(None)?;
    assert!(said.contains("at eeeeeee"), "{said}");
    assert!(said.contains("You compared it at ddddddd"), "{said}");
    assert!(
        said.contains(r#"{"set":"bonds","place":[1],"question":"fits","compared":""}"#),
        "{said}"
    );
    assert!(said.ends_with(&done()), "{said}");
    assert_eq!(case.kept_back()?, "", "it is told, and holds nothing back");

    case.push(&"b".repeat(40), &["fn go() {}"]);
    let said = case.compare(None)?;
    assert!(said.contains("You compared it at ddddddd"), "{said}");
    assert!(said.ends_with(&done()), "{said}");
    assert_eq!(case.compare(Some(COMPARED))?, done());
    assert_eq!(case.compare(None)?, done());
    Ok(())
}

/// Breaks: take an answer that says nothing of what was compared; or take one that does for another set's question.
#[test]
fn an_answer_about_a_bond_says_what_was_compared() -> Outcome {
    for (set, field) in [
        ("bonds", "cannot"),
        ("bonds", "shown"),
        ("ways", "compared"),
    ] {
        let text = format!(
            r#"{{"answers": [{{"set": "{set}", "place": 1, "question": "fits", "{field}": "src/net.rs:1"}}]}}"#
        );
        let why = text.parse::<GivenAnswers>().err().ok_or("it is refused")?;
        let why = why.to_string();
        assert!(why.contains("holds `compared`"), "{set}, {field}: {why}");
    }
    Ok(())
}

/// A merge waits until the author compared the other side at its newest commit, and at what its merge made.
///
/// Breaks: let an answer for an older commit pass; take the head of a merged request for its newest; keep a request whose
/// answer is at the newest; or name no commit from which to read on.
#[test]
fn a_merge_waits_until_the_author_compared_the_newest() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.desk.write_as("local_developer", linked(OTHER))?;
    case.is_for(OTHER, "Marks")?;
    case.desk = case.desk.approved(URL)?.later();
    case.other(PrState::Open, &commit("c"), None);
    let why = case.unfitting()?;
    assert!(why.contains("at ccccccc: co pr link"), "{why}");

    case.compare(None)?;
    case.compare(Some(COMPARED))?;
    assert_eq!(case.unfitting()?, "");

    case.other(PrState::Open, &commit("d"), None);
    let why = case.unfitting()?;
    let new = |from: &str, to: &str| {
        let (from, to) = (commit(from), commit(to));
        format!("https://github.com/{SECOND_REPO}/compare/{from}..{to}")
    };
    assert!(why.contains("compared at ccccccc"), "{why}");
    assert!(why.contains(&new("c", "d")), "{why}");
    let said = case.compare(None)?;
    assert!(said.contains(&new("c", "d")), "{said}");
    case.compare(Some(COMPARED))?;
    assert_eq!(case.unfitting()?, "");

    case.other(PrState::Merged, &commit("d"), Some(&commit("e")));
    let why = case.unfitting()?;
    assert!(why.contains(&new("d", "e")), "{why}");
    case.compare(None)?;
    case.compare(Some(COMPARED))?;
    assert_eq!(case.unfitting()?, "");
    Ok(())
}

/// Breaks: ask about a dropped row; or ask at the merge where no question is on.
#[test]
fn a_merge_waits_for_no_side_that_nobody_asks_about() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.desk = case.desk.approved(URL)?.later();
    let why = case.unfitting()?;
    assert!(why.contains("it has no request yet"), "{why}");
    case.rows("dropped")?;
    assert_eq!(case.unfitting()?, "");
    case.rows("open")?;
    case.set("questions.toml", SET_ALONE)?;
    assert_eq!(case.unfitting()?, "");
    Ok(())
}

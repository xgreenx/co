//! What an author is asked about the other side of each bond of its rows, before its request is ready.

use co_core::{
    Body,
    PrJoined,
    PrRow,
    PrSettled,
    PrState,
    ReposAdded,
    TakeSaid,
    Taken,
    TaskId,
    Verdict,
    VerdictAct,
};
use co_fixtures::tasks::{
    HEAD,
    REPO,
    URL,
    assigned,
    commit_id,
    linked,
    pull,
    session,
};
use co_github::{
    Settlement,
    Size,
    Title,
};
use co_review::{
    answers::{
        AskedAt,
        AuthorsSides,
        CodeChecks,
        Compares,
        GivenAnswers,
        NoCallers,
    },
    merge::{
        Stop,
        StopKind,
    },
};

use crate::{
    answers::Case,
    approval::Shop,
    approvers,
    fixture::{
        Outcome,
        SECOND_REPO,
        approve,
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
pub(crate) const SET: &str = r#"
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
            url: pull(url).into(),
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
            base: "main".to_owned(),
            branch: "marks".to_owned(),
            fork: false,
            head: commit_id(head),
            size: Some(Size {
                files: 1,
                added: 1,
                removed: 0,
            }),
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
            kept: None,
        };
        let co = self.desk.co("developer");
        Ok(co
            .ask_author(&self.github, at, self.desk.answering(given.as_ref()), false)?
            .text)
    }

    /// Who has yet to compare the other side before the merge, and the reasons.
    fn unfitting(&self) -> Outcome<Vec<(Compares, String)>> {
        let who = |stop: Stop| match stop.kind {
            StopKind::Bond(by) => Ok((by, stop.why)),
            _ => Err(format!("{stop:?}").into()),
        };
        self.stops()?.into_iter().map(who).collect()
    }

    /// `peer` reads the change and says in its approve what it compared.
    fn peer_compares(&self) -> Outcome {
        self.before("peer")?;
        assert_eq!(self.verdict("peer", BESIDE)?, Ok(String::new()));
        Ok(())
    }

    /// The author asks what the other side is now and says what it compared.
    fn author_compares(&self) -> Outcome {
        self.compare(None)?;
        assert_eq!(self.compare(Some(COMPARED))?, done());
        Ok(())
    }

    /// The other row has an open request at `head`.
    fn opened(&mut self, head: &str) -> Outcome {
        self.desk.write_as("local_developer", linked(OTHER))?;
        self.is_for(OTHER, "Marks")?;
        self.other(PrState::Open, &commit(head), None);
        Ok(())
    }

    /// The verdict of `key` whose file holds `rest` beside its decision, weighed: why it is refused, else what it says.
    fn verdict(&self, key: &str, rest: &str) -> Outcome<Result<String, String>> {
        let path = self.desk.path("review.json");
        let review = format!(
            r#"{{"decision": "approve", "read": "whole", "findings": [], "components": [{{"name": "the marks", "held": true, "why": "read", "shown": ["a.txt:1"]}}]{rest}}}"#
        );
        std::fs::write(&path, review)?;
        let weighed = self.weighed(key, &path, &[])?;
        Ok(match weighed.refused {
            Some(why) => Err(why.to_string()),
            None => Ok(weighed.said),
        })
    }

    /// Why the request stays a draft; empty where nothing keeps it.
    fn kept_back(&self) -> Outcome<String> {
        let pr = self.github.prs.get(URL).ok_or("the request")?;
        let co = self.desk.co("developer");
        Ok(co
            .stays_draft(&self.github, pr, &NoCallers, CodeChecks::default())?
            .unwrap_or_default())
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
        url: pull(OTHER).into(),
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

/// Break: leave the bonds out of what a round lacks, and a reviewer gives the approval at GitHub before anybody compared.
#[test]
fn a_side_that_nobody_compared_keeps_the_approval() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = approvers::unapproved()?;
    case.push(HEAD, &["fn main() {}"]);
    case.opened("c")?;
    case.desk = case.desk.approved(URL)?.later();
    let why = case.desk.refuses_approval(&case.github, "team-lead")?;
    assert!(why.contains("its author has yet to compare"), "{why}");
    Ok(())
}

/// A merge waits until the author and a reviewer compared the other side at its newest commit, and at what its merge made.
///
/// Breaks: let an answer for an older commit pass; let the merge of a later head pass; keep a request whose
/// answers are at the newest; name no commit from which to read on; or name no reviewer where one approved before anybody was asked.
#[test]
fn a_merge_waits_until_both_compared_the_newest() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.opened("c")?;
    case.desk = case.desk.approved(URL)?.later();
    let left = case.unfitting()?;
    let [
        (Compares::Author, author),
        (Compares::Reviewer(Some(_)), reviewer),
    ] = &left[..]
    else {
        return Err(format!("{left:?}").into());
    };
    assert!(author.contains("at ccccccc: co pr link"), "{author}");
    assert!(reviewer.contains("at ccccccc: co pr diff"), "{reviewer}");
    case.author_compares()?;
    assert!(matches!(
        &case.unfitting()?[..],
        [(Compares::Reviewer(Some(_)), _)]
    ));
    case.peer_compares()?;
    assert_eq!(case.unfitting()?, []);

    let new = |from: &str, to: &str| {
        let (from, to) = (commit(from), commit(to));
        format!("https://github.com/{SECOND_REPO}/compare/{from}..{to}")
    };
    let last = || Compares::Reviewer(Some("local_peer".to_owned()));
    let moves = [
        (PrState::Open, "d", None, new("c", "d")),
        (PrState::Merged, "e", Some("f"), new("d", "f")),
    ];
    for (state, head, made, since) in moves {
        case.other(state, &commit(head), made.map(commit).as_deref());
        let left = case.unfitting()?;
        let by: Vec<&Compares> = left.iter().map(|(by, _)| by).collect();
        assert_eq!(by, [&Compares::Author, &last()]);
        assert!(left.iter().all(|(_, why)| why.contains(&since)), "{left:?}");
        assert!(case.compare(None)?.contains(&since));
        case.author_compares()?;
        let left = case.unfitting()?;
        assert!(matches!(&left[..], [(by, _)] if *by == last()), "{left:?}");
        case.peer_compares()?;
        assert_eq!(case.unfitting()?, []);
    }
    Ok(())
}

/// Breaks: ask anybody again about the change that both compared, for the commit alone that its merge made; or tell the
/// author that its answer is older.
#[test]
fn a_merge_of_what_both_compared_asks_nobody_again() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.opened("c")?;
    case.desk = case.desk.approved(URL)?.later();
    case.author_compares()?;
    case.peer_compares()?;
    case.other(PrState::Merged, &commit("c"), Some(&commit("e")));
    assert_eq!(case.unfitting()?, []);
    assert_eq!(case.compare(None)?, done());
    assert_eq!(case.verdict("peer", "")?, Ok(String::new()));
    Ok(())
}

/// The reviewer that compared it takes the request over. Break: count what its author now compared as a reviewer's look.
#[test]
fn an_author_is_no_reviewer_of_its_own_request() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.opened("c")?;
    case.desk = case.desk.approved(URL)?.later();
    case.author_compares()?;
    case.peer_compares()?;
    assert_eq!(case.unfitting()?, []);
    case.desk.write_as("peer", linked(URL))?;
    case.is_for(URL, "Stream")?;
    let approve = approve(URL, "developer", &["developer", "team-lead"]);
    case.desk.write_as("developer", approve)?;
    let left = case.unfitting()?;
    let last = Compares::Reviewer(Some("local_developer".to_owned()));
    assert!(matches!(&left[..], [(by, _)] if *by == last), "{left:?}");
    Ok(())
}

/// Breaks: count no look that an author gave in its review apart from the work, or name a reviewer that approved so for none; or
/// take what it compared at its work for the look of its review.
#[test]
fn an_author_that_reviews_apart_compares_as_a_reviewer() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.opened("c")?;
    case.desk = case.desk.approved(URL)?.later();
    case.author_compares()?;
    let left = case.unfitting()?;
    assert!(
        matches!(&left[..], [(Compares::Reviewer(_), _)]),
        "{left:?}"
    );
    case.desk
        .begins_review("developer", "developer", &pull(URL))?;
    let review = Verdict {
        act: Some(VerdictAct::Review),
        ..approve(URL, "developer", &["developer", "team-lead"])
    };
    case.desk.write_as("developer", review)?;
    let left = case.unfitting()?;
    let own = Compares::Reviewer(Some("local_developer".to_owned()));
    assert!(matches!(&left[..], [(by, _)] if *by == own), "{left:?}");
    case.before("developer")?;
    assert_eq!(case.verdict("developer", BESIDE)?, Ok(String::new()));
    assert_eq!(case.unfitting()?, []);
    Ok(())
}

/// Breaks: ask the request's own task alone for who wrote a part, and one whose row of another task went in counts as the
/// reviewer that compared, or is named for the look by its approve.
#[test]
fn who_wrote_a_part_by_another_task_is_no_reviewer_of_the_other_side() -> Outcome {
    for has_compared in [true, false] {
        let mut case = Case::of_bond()?;
        case.github = merge::github();
        case.push(HEAD, &["fn main() {}"]);
        case.opened("c")?;
        let second = assigned("developer", "local_second", "dry-second");
        case.desk.write_as("manager", second)?;
        for (key, role) in [
            ("second", "developer"),
            ("team-lead", "team-lead"),
            ("peer", "developer"),
        ] {
            let approve = approve(URL, role, &["developer", "team-lead"]);
            case.desk.write_as(key, approve)?;
        }
        case.author_compares()?;
        if has_compared {
            case.peer_compares()?;
            assert_eq!(case.unfitting()?, []);
        }
        let other = case.desk.open_task("Roofs")?;
        let taken = Taken {
            role: "developer".to_owned(),
            member: session("local_peer").id,
            name: "dry-peer".to_owned(),
            row: "Roof".to_owned(),
            repos: vec![REPO.to_owned()],
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        };
        let joined = PrJoined {
            url: pull(URL).into(),
            rows: vec!["Roof".to_owned()],
        };
        for body in [Body::from(taken), joined.into()] {
            case.desk.write_to(&other, "peer", body)?;
        }
        let left = case.unfitting()?;
        let last = Compares::Reviewer(Some("local_team-lead".to_owned()));
        assert!(
            matches!(&left[..], [(by, _)] if *by == last),
            "{has_compared}: {left:?}"
        );
    }
    Ok(())
}

/// Breaks: name the author, whose own approve is the newest, for the look that a reviewer owes; or name whoever approved
/// beside its seat.
#[test]
fn the_reviewer_that_approved_last_is_named_for_the_missing_look() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.opened("c")?;
    let needs = ["developer", "team-lead"];
    case.desk
        .write_as("team-lead", approve(URL, "team-lead", &needs))?;
    case.desk
        .write_as("peer", approve(URL, "developer", &needs))?;
    let beside = Verdict {
        beside: Some("takes no reviews (a word)".to_owned()),
        ..approve(URL, "team-lead", &needs)
    };
    case.desk.write_as("team-lead", beside)?;
    case.desk
        .write_as("developer", approve(URL, "developer", &needs))?;
    case.author_compares()?;
    let left = case.unfitting()?;
    let last = Compares::Reviewer(Some("local_peer".to_owned()));
    assert!(matches!(&left[..], [(by, _)] if *by == last), "{left:?}");
    Ok(())
}

/// Break, both at once: know the other side by its row alone, and let a look at no commit stand for any.
#[test]
fn a_look_at_a_row_alone_is_none_at_its_request() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.desk = case.desk.approved(URL)?.later();
    case.author_compares()?;
    case.peer_compares()?;
    assert_eq!(case.unfitting()?, []);
    case.opened("c")?;
    let left = case.unfitting()?;
    let by: Vec<&Compares> = left.iter().map(|(by, _)| by).collect();
    let last = Compares::Reviewer(Some("local_peer".to_owned()));
    assert_eq!(by, [&Compares::Author, &last]);
    case.author_compares()?;
    case.peer_compares()?;
    assert_eq!(case.unfitting()?, []);
    Ok(())
}

/// Break: approve a request from the owner's account while its author or a reviewer has yet to compare the other side.
#[test]
fn nothing_is_approved_before_both_compared_the_newest() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.opened("c")?;
    case.desk = case.desk.approved(URL)?.later();
    case.author_compares()?;
    case.peer_compares()?;
    case.other(PrState::Open, &commit("d"), None);
    let mut shop = Shop::of(URL)?;
    shop.github.settled.clone_from(&case.github.settled);
    let why = shop.refused(&case.desk)?;
    assert!(why.contains("its author has yet to compare"), "{why}");
    case.author_compares()?;
    let why = shop.refused(&case.desk)?;
    assert!(why.contains("a reviewer has yet to compare"), "{why}");
    case.peer_compares()?;
    let merged = shop.merged(&case.desk, "manager", &shop.request()?)?;
    assert_eq!(merged, Ok(true));
    Ok(())
}

/// Break: have a request wait whose author is asked nothing.
#[test]
fn a_merge_from_outside_the_staff_waits_for_no_comparison() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.opened("c")?;
    case.desk = case.desk.approved(URL)?.later();
    assert_eq!(case.unfitting()?.len(), 2);
    case.by_outsider()?;
    assert_eq!(case.unfitting()?, []);
    Ok(())
}

/// Breaks: ask each reviewer again once one compared it.
#[test]
fn one_reviewer_compares_it_for_the_merge() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.opened("c")?;
    case.desk = case.desk.approved(URL)?.later();
    case.author_compares()?;
    case.before("team-lead")?;
    assert_eq!(case.verdict("team-lead", BESIDE)?, Ok(String::new()));
    case.peer_compares()?;
    case.other(PrState::Open, &commit("d"), None);
    case.author_compares()?;
    case.before("team-lead")?;
    assert_eq!(case.verdict("team-lead", BESIDE)?, Ok(String::new()));
    assert_eq!(case.unfitting()?, []);
    Ok(())
}

/// Break: know by the session alone what was put to a reviewer, and the review apart of one who wrote a part goes through on
/// the shorter list that their work left.
#[test]
fn a_side_compared_from_the_work_is_open_in_the_review_apart() -> Outcome {
    let case = Case::of_bond()?;
    let plan = format!(
        "| task | owner | files | shares | state |\n|---|---|---|---|---|\n\
         | Stream: it runs [no build] | dry-developer | {REPO} | | open |\n\
         | Marks: they show [no build] | dry-developer | {SECOND_REPO} | Stream: the marks | open |\n\
         | Lines: they show [no build] | dry-developer | {SECOND_REPO} | Stream: the lines | open |\n"
    );
    std::fs::write(case.desk.path("plan.md"), plan)?;
    let pr = pull(URL);
    case.desk.writes_a_part("peer", &pr)?;
    let rows = PrRow {
        url: pr.clone().into(),
        row: "Stream".to_owned(),
        beside: vec!["Part".to_owned()],
    };
    case.desk.write_as("local_developer", rows)?;
    case.before("peer")?;
    let work = case.verdict("peer", BESIDE)?;
    assert!(work.is_err(), "the second side is open: {work:?}");
    case.before("peer")?;

    case.desk.begins_review("peer", "developer", &pr)?;
    let open = case.verdict("peer", BESIDE)?.err().ok_or("went through")?;
    for shares in ["/Marks shares", "/Lines shares"] {
        assert!(open.contains(shares), "{shares}: {open}");
    }
    let both = r#", "bonds": [{"bond": [1, 2], "compared": "the fields of both"}]"#;
    assert_eq!(case.verdict("peer", both)?, Ok(String::new()));
    Ok(())
}

/// Breaks: ask about a dropped row; or ask at the merge where no question is on.
#[test]
fn a_merge_waits_for_no_side_that_nobody_asks_about() -> Outcome {
    let mut case = Case::of_bond()?;
    case.github = merge::github();
    case.push(HEAD, &["fn main() {}"]);
    case.desk = case.desk.approved(URL)?.later();
    let left = case.unfitting()?;
    assert!(
        left.len() == 2
            && left
                .iter()
                .all(|(_, why)| why.contains("it has no request yet")),
        "{left:?}"
    );
    case.rows("dropped")?;
    assert_eq!(case.unfitting()?, []);
    case.rows("open")?;
    case.set("questions.toml", SET_ALONE)?;
    assert_eq!(case.unfitting()?, []);
    Ok(())
}

/// The lines that put an other side to a reviewer.
fn put_to(said: &str) -> Vec<&str> {
    said.lines()
        .filter(|line| line.contains("/Marks shares"))
        .collect()
}

/// What a reviewer compared of the first other side.
const BESIDE: &str = r#", "bonds": [{"bond": 1, "compared": "the fields of both"}]"#;

/// Breaks: ask the author alone; let the verdict through without an answer; ask one that answered again; ask one reviewer
/// for all; or ask about a change without a bond.
#[test]
fn each_reviewer_says_what_it_compared_of_the_other_side() -> Outcome {
    let mut case = Case::of_bond()?;
    case.opened("c")?;
    let id = case.desk.task.clone();
    let side = format!("1. {id}/Marks shares the marks: {OTHER} at ccccccc");
    let put = case.before("peer")?.ok_or("a question")?;
    assert_eq!(put_to(&put), [side.as_str()], "{put}");
    assert!(put.contains("What did you compare, and does this change fit it?"));

    let why = case.verdict("peer", "")?.err().ok_or("it is refused")?;
    assert_eq!(put_to(&why), [side.as_str()], "{why}");
    assert_eq!(case.verdict("peer", BESIDE)?, Ok(String::new()));
    let kept = case.recorded("sides-answered")?;
    assert!(
        kept.len() == 1 && kept[0].contains(&commit("c")),
        "{kept:?}"
    );
    assert_eq!(case.verdict("peer", "")?, Ok(String::new()), "it stands");
    let why = case
        .verdict("team-lead", "")?
        .err()
        .ok_or("the lead is asked")?;
    assert_eq!(put_to(&why), [side.as_str()], "{why}");

    let mut alone = Case::of_bond()?;
    alone.rows("dropped")?;
    alone.push(&"b".repeat(40), &["fn go() {}"]);
    assert_eq!(alone.verdict("peer", "")?, Ok(String::new()));
    Ok(())
}

/// Breaks: keep an answer for a side that moved since; ask again though only this change moved; or write down a commit that
/// the reviewer was not shown.
#[test]
fn a_reviewer_compares_again_once_the_other_side_moved() -> Outcome {
    let mut case = Case::of_bond()?;
    case.opened("c")?;
    case.before("peer")?;
    case.other(PrState::Open, &commit("d"), None);
    assert_eq!(case.verdict("peer", BESIDE)?, Ok(String::new()));
    let kept = case.recorded("sides-answered")?;
    assert!(
        kept[0].contains(&commit("c")),
        "it was shown ccccccc: {kept:?}"
    );

    let put = case.before("peer")?.ok_or("a question")?;
    assert!(put_to(&put)[0].contains("at ddddddd"), "{put}");
    let why = case.verdict("peer", "")?.err().ok_or("it is refused")?;
    assert!(put_to(&why)[0].contains("at ddddddd"), "{why}");
    assert_eq!(case.verdict("peer", BESIDE)?, Ok(String::new()));

    case.push(&"b".repeat(40), &["fn go() {}"]);
    assert_eq!(case.verdict("peer", "")?, Ok(String::new()));
    Ok(())
}

/// Breaks: take an answer from one who was shown nothing; or one about a number or a finding that is not there.
#[test]
fn an_answer_about_a_side_that_was_not_put_is_none() -> Outcome {
    let mut case = Case::of_bond()?;
    case.opened("c")?;
    let why = case.verdict("peer", BESIDE)?.err().ok_or("it is refused")?;
    assert!(why.contains("no other side was put to you"), "{why}");
    assert_eq!(put_to(&why).len(), 1, "{why}");
    for (rest, said) in [
        (
            r#", "bonds": [{"bond": 2, "compared": "both"}]"#,
            "none of that number",
        ),
        (
            r#", "bonds": [{"bond": 1, "compared": "both", "finding": 1}]"#,
            "this review has no finding 1",
        ),
    ] {
        let why = case.verdict("peer", rest)?.err().ok_or("it is refused")?;
        assert!(why.contains(said), "{why}");
    }
    Ok(())
}

/// The call names each other side as its author was asked about it. Break: take the first asking for the last one.
#[test]
fn the_sides_an_author_was_asked_about_are_told() -> Outcome {
    let mut case = Case::of_bond()?;
    case.opened("c")?;
    let told = |case: &Case| -> Outcome<Vec<String>> {
        let sides = AuthorsSides::of(case.desk.store(), &case.desk.task, &pull(URL))?;
        Ok(sides.0.iter().map(ToString::to_string).collect())
    };
    assert_eq!(told(&case)?, Vec::<String>::new());
    case.compare(None)?;
    case.other(PrState::Open, &commit("d"), None);
    case.compare(None)?;
    let id = &case.desk.task;
    assert_eq!(
        told(&case)?,
        [format!("{id}/Marks shares the marks: {OTHER} at ddddddd")]
    );
    Ok(())
}

/// Breaks: ask a reviewer again what it compared after each push of the request that it reads; or keep it once the other side
/// moved, or where a file that it names changed.
#[test]
fn what_was_compared_stays_in_a_form_while_the_other_side_stands() -> Outcome {
    let mut case = Case::of_bond()?;
    case.opened("b")?;
    let blank = case.form_asking("peer", &NoCallers)?.0;
    let said = r#""compared":"the fields of src/net.rs""#;
    let old = case.filled(&blank, &[(r#""compared":"""#, said)])?;
    case.push(&commit("c"), &["fn go() {}"]);
    let kept = |case: &Case, file: &str| -> Outcome<bool> {
        let text = case.brought("peer", &old, &NoCallers, file)?;
        assert_eq!(text.matches(r#"{"bond":1,"#).count(), 1, "{text}");
        Ok(text.contains(said))
    };
    assert!(kept(&case, "src/other.rs")?);
    assert!(!kept(&case, "src/net.rs")?);
    case.other(PrState::Open, &commit("d"), None);
    assert!(!kept(&case, "src/other.rs")?);
    Ok(())
}

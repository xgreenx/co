//! What the lints find in a change, as its author and its reviewer meet it, and what came of it.

use co_core::PrState;
use co_fixtures::tasks::{
    HEAD,
    URL,
    commit_id,
    pull,
};
use co_github::github::pull_request::PullRequest;
use co_lints::{
    Find,
    Found,
    Gap,
    LintName,
    Linted,
};
use co_review::{
    answers::{
        AskedAt,
        CodeChecks,
        CountsLints as _,
        LintCount,
        NoCallers,
    },
    merge::{
        MergeRequest,
        Stop,
    },
};
use jiff::Timestamp;
use std::{
    collections::BTreeMap,
    fs,
};

use crate::{
    answers::{
        Case,
        Entry,
        Place,
        SILENT,
        places,
    },
    fixture::{
        LATER,
        Outcome,
    },
    merge,
    ways::{
        WAYS,
        index,
        way,
    },
};

/// The one lint there is, in a mode.
const SETTINGS: &str = r#"
[lint.free-function]
mode = "MODE"
question = "Whose method is it?"
"#;
const LINES: &[&str] = &["fn next(row: &Row) {}", "fn last(row: &Row) {}"];
const NAME: &str = "free-function";

/// Why the second place stays as it is.
const WHY_NOT: Entry = Entry {
    set: "lints",
    place: Place::One(2),
    question: NAME,
    cannot: Some("a macro takes it by its name"),
    ..SILENT
};

/// What the lint says of a change that adds `functions`, each on a line of its own from `from` on.
fn linted(functions: &[&str], from: usize) -> Outcome<Linted> {
    let lint: LintName = NAME.parse()?;
    let finds = (from..).zip(functions).map(|(line, function)| Found {
        lint: lint.clone(),
        file: "src/net.rs".to_owned(),
        find: Find {
            line,
            key: format!("fn {function}"),
            says: format!("fn {function} belongs on Row"),
        },
    });
    Ok(Linted {
        looks: [(lint.clone(), BTreeMap::new())].into(),
        finds: finds.collect(),
        ..Linted::default()
    })
}

/// A change without calls whose lint is in `mode` and finds two functions.
fn found(mode: &str) -> Outcome<Case> {
    let mut case = Case::open("off")?;
    case.set("lints.toml", &SETTINGS.replace("MODE", mode))?;
    case.push(HEAD, LINES);
    case.linted = Some(linted(&["next", "last"], 1)?);
    Ok(case)
}

impl Case {
    fn count(&self) -> Outcome<Option<LintCount>> {
        let counts = self.desk.store().reading().lint_counts(Timestamp::now())?;
        Ok(counts.0.get(NAME).copied())
    }
}

/// Breaks: leave the place or the lint's own question out; take a line that says where the code does it for a reason;
/// ask again at a later head for what has its reason; or count a place that is gone as open.
#[test]
fn one_find_is_mended_and_the_other_is_answered() -> Outcome {
    let mut case = found("told")?;
    let asked = case.link("developer", None)?;
    assert_eq!(
        places(&asked),
        [
            "1. src/net.rs:1 fn next belongs on Row: free-function",
            "2. src/net.rs:2 fn last belongs on Row: free-function",
        ],
        "{asked}"
    );
    assert!(
        asked.contains("free-function: Whose method is it?"),
        "{asked}"
    );
    assert!(asked.contains(r#""cannot":"""#), "{asked}");
    let open = LintCount {
        open: 2,
        ..LintCount::default()
    };
    assert_eq!(case.count()?, Some(open));

    let shown = Entry {
        shown: Some("src/net.rs:1"),
        cannot: None,
        ..WHY_NOT
    };
    let refused = case.link("developer", Some(&[shown])).err();
    assert!(
        refused.is_some_and(|why| why.to_string().contains("is mended, or")),
        "a line is no reason"
    );
    case.link("developer", Some(&[WHY_NOT]))?;

    case.push(&"b".repeat(40), &["", "", "fn last(row: &Row) {}"]);
    case.linted = Some(linted(&["last"], 3)?);
    let later = case.link("developer", None)?;
    assert_eq!(later, format!("each question on {URL} is answered.\n"));
    let came = LintCount {
        mended: 1,
        why_not: 1,
        open: 0,
    };
    assert_eq!(case.count()?, Some(came));
    Ok(())
}

/// Break: read `answers.jsonl` for the counts where each request has a file of its own.
#[test]
fn the_counts_read_the_own_file_of_each_request_alone() -> Outcome {
    let case = found("told")?;
    case.link("developer", None)?;
    // Whoever reads it fails.
    fs::write(case.desk.path("answers.jsonl"), "no line\n")?;
    let open = LintCount {
        open: 2,
        ..LintCount::default()
    };
    assert_eq!(case.count()?, Some(open));
    Ok(())
}

/// Breaks: let the approve through; hide the reason, or a file that did not read, from the reviewer; hold a `told` lint's answers against an approve; or
/// against the request's opening.
#[test]
fn an_approve_waits_for_the_answers_of_a_lint_that_asks() -> Outcome {
    let gone = Entry {
        place: Place::One(1),
        cannot: Some("the same macro"),
        ..WHY_NOT
    };
    let held = Entry {
        place: Place::Several(&[1, 2]),
        cannot: None,
        held: Some(true),
        ..WHY_NOT
    };
    let case = found("ask")?;
    let refused = case.refused(&[])?;
    assert_eq!(places(&refused).len(), 2, "{refused}");
    assert!(
        case.stays()?.is_some(),
        "it is no draft with open questions"
    );
    case.link("developer", Some(&[gone, WHY_NOT]))?;
    let refused = case.refused(&[])?;
    assert!(
        refused.contains("a macro takes it by its name"),
        "{refused}"
    );
    assert_eq!(case.refused(&[held])?, "");

    let mut case = found("told")?;
    assert_eq!(case.stays()?, None);
    case.link("developer", Some(&[WHY_NOT]))?;
    let linted = case.linted.as_mut().ok_or("the lints looked")?;
    let why = Gap::Tool("it does not read".to_owned());
    linted.miss(NAME.parse()?, "b.rs", why);
    let weighed = case.weigh("peer", &[], &[])?;
    assert!(weighed.refused.is_none(), "{:?}", weighed.refused);
    assert!(
        weighed.said.contains("`b.rs`: it does not read"),
        "{}",
        weighed.said
    );
    assert_eq!(places(&weighed.said).len(), 1, "{}", weighed.said);
    Ok(())
}

/// Breaks: let an approve or a merge through where a lint that asks did not look; or hold one for files that no lint reads.
#[test]
fn an_approve_waits_until_a_lint_that_asks_has_looked() -> Outcome {
    let mut case = found("ask")?;
    let read = case.linted.take();
    let refused = case.refused(&[])?;
    assert!(refused.contains("they did not look at"), "{refused}");
    assert!(refused.contains(NAME), "{refused}");
    case.linted = read;
    assert_eq!(places(&case.refused(&[])?).len(), 2);

    let mut case = found("ask")?;
    case.linted = None;
    case.github = merge::github();
    case.push(HEAD, LINES);
    case.desk = case.desk.approved(URL)?.later();
    let stops = case.stops()?;
    assert!(
        matches!(&stops[..], [stop] if stop.why.contains("did not look at its newest version")),
        "{stops:?}"
    );

    let mut case = found("told")?;
    case.linted = None;
    assert_eq!(case.refused(&[])?, "");
    Ok(())
}

/// Break: have the lints look for each approve, which each role gives and one of them judges by.
#[test]
fn the_lints_look_for_the_reviewer_that_judges_alone() -> Outcome {
    let case = found("ask")?;
    assert!(case.weigh("team-lead", &[], &[])?.refused.is_none());
    assert_eq!(case.looks.get(), 0);
    assert!(case.weigh("peer", &[], &[])?.refused.is_some());
    assert_eq!(case.looks.get(), 1);
    Ok(())
}

/// Break: put the ways up from the change before what the head was asked, which gives each find another number.
#[test]
fn a_find_keeps_its_number_once_the_change_is_followed() -> Outcome {
    let case = found("told")?;
    case.set("questions.toml", WAYS)?;
    let before = case.link("developer", None)?;
    let answer = r#"{"answers":[{"set":"lints","place":2,"question":"free-function","cannot":"a macro takes it"}]}"#;
    let index = index(vec![way("co one", 10, &[])]);
    let at = AskedAt {
        task_id: &case.desk.task,
        pr: &pull(URL),
        sha: &case.head,
        callers: &index,
        linted: case.linted.as_ref(),
        kept: None,
    };
    let co = case.desk.co("developer");
    let after = co
        .ask_author(
            &case.github,
            at,
            case.desk.answering(Some(&answer.parse()?)),
            false,
        )?
        .text;
    let finds = places(&before);
    assert_eq!(finds.len(), 2, "{before}");
    let left = places(&after);
    assert_eq!(left.first(), finds.first(), "{after}");
    assert!(
        matches!(&left[1..], [way] if way.starts_with("3. ") && way.contains("co one")),
        "{after}"
    );
    Ok(())
}

/// Breaks: judge a lint by its first answer; or call one idle whose finds are mended as often.
#[test]
fn a_lint_is_judged_once_enough_of_its_finds_came_to_an_end() {
    let idle = |mended, why_not| {
        let count = LintCount {
            mended,
            why_not,
            open: 0,
        };
        count.is_idle()
    };
    let enough = LintCount::JUDGED_FROM;
    assert!(!idle(0, enough - 1));
    assert!(idle(0, enough));
    assert!(!idle(enough, enough));
    assert!(idle(enough, enough + 1));
}

/// Breaks: ask nothing of a head that somebody asked while the lints were out of reach; end the answers given since; or
/// count a find as mended where its lint did not look again.
#[test]
fn a_lint_that_did_not_look_changes_nothing() -> Outcome {
    let mut case = found("told")?;
    let read = case.linted.take();
    assert_eq!(places(&case.link("developer", None)?), [""; 0]);
    case.linted = read;
    assert_eq!(places(&case.link("developer", None)?).len(), 2);
    case.link("developer", Some(&[WHY_NOT]))?;
    case.push(&"b".repeat(40), &["fn go() {}"]);
    case.linted = None;
    case.link("developer", None)?;
    let came = LintCount {
        open: 1,
        why_not: 1,
        mended: 0,
    };
    assert_eq!(case.count()?, Some(came));
    Ok(())
}

/// Breaks: leave out what a lint finds at the same head once it can read a file; or ask about a place twice.
#[test]
fn a_find_of_a_later_look_is_asked_once() -> Outcome {
    let mut case = found("told")?;
    let read = case.linted.take().ok_or("the lints looked")?;
    let mut first = linted(&["next"], 1)?;
    let why = Gap::Tool("it does not read".to_owned());
    first.miss(NAME.parse()?, "src/net.rs", why);
    case.linted = Some(first);
    assert_eq!(places(&case.link("developer", None)?).len(), 1);
    case.linted = Some(read);
    for _ in 0..2 {
        assert_eq!(places(&case.link("developer", None)?).len(), 2);
    }
    case.link("developer", Some(&[WHY_NOT]))?;
    assert_eq!(places(&case.link("developer", None)?).len(), 1);
    Ok(())
}

impl Case {
    /// What keeps it from merging, once its reviews are read.
    pub(crate) fn stops(&self) -> Outcome<Vec<Stop>> {
        let request = MergeRequest {
            pr: pull(URL),
            sha: self.head.clone(),
            unnamed: None,
            read: Some(LATER.parse()?),
            decision: None,
            reverts: None,
        };
        let mut co = self.desk.co("manager");
        let state = co.state(&self.github, &request.pr)?;
        Ok(co.stops(&self.github, &request, &state)?)
    }

    /// Why the request stays a draft; none where nothing keeps it.
    pub(crate) fn stays(&self) -> Outcome<Option<String>> {
        let request = PullRequest {
            reference: pull(URL),
            head_sha: self.head.clone(),
            base: "main".to_owned(),
            author: "ada".into(),
            bot: false,
            changed_count: 1,
            lines: None,
            state: PrState::Open,
            head_branch: "topic".to_owned(),
            base_sha: Some(commit_id("b")),
            draft: true,
        };
        let co = self.desk.co("developer");
        Ok(co.stays_draft(
            &self.github,
            &request,
            &NoCallers,
            CodeChecks {
                linted: self.linted.as_ref(),
                kept: self.kept.as_ref(),
            },
        )?)
    }
}

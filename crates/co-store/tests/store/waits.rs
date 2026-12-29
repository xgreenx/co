//! What a plan's rows wait for, as their `after` column and their state say it.

use co_core::{
    At,
    QuestionId,
    TaskId,
};
use co_store::{
    Need,
    Outside,
    Plan,
    What,
    raised::{
        self,
        Answer,
        Raised,
        RaisedId,
        TaskQuestions,
    },
    task::Task,
};

/// A plan whose lines give the label, the owner, the `after` cell and the state.
fn plan(lines: &[&str]) -> Plan {
    let table = "| task | owner | after | state |\n|---|---|---|---|\n".to_owned();
    Plan::from((table + &lines.join("\n")).as_str())
}

/// Asks a plan why its rows wait.
trait Waits {
    /// Why nobody can start the row `id`, where T-0002's plan is `other`; empty for a row to start.
    fn wait_beside(&self, other: &Plan, id: &str) -> String;

    /// Why nobody can start the row `id`, as `outside` tells; empty for a row to start.
    fn wait_by(&self, outside: &Outside, id: &str) -> String;
}

impl Waits for Plan {
    fn wait_beside(&self, other: &Plan, id: &str) -> String {
        let row = self.of_id(id).next().expect("the row");
        let needed = row.needed(
            Some(self),
            |task| (task.as_str() == "T-0002").then_some(other),
            &Outside::default(),
        );
        row.held(needed)
            .map(|wait| wait.to_string())
            .unwrap_or_default()
    }

    fn wait_by(&self, outside: &Outside, id: &str) -> String {
        let row = self.of_id(id).next().expect("the row");
        row.held(row.needed(Some(self), |_| None, outside))
            .map(|wait| wait.to_string())
            .unwrap_or_default()
    }
}

/// The questions of T-0001: each id, open where no end is given, else ended with that answer.
fn told(questions: &[(&str, Option<Answer>)]) -> TaskQuestions {
    let at: At = "2026-12-16T10:00:00+00:00".parse().expect("a moment");
    let task: TaskId = "T-0001".parse().expect("a task");
    let raised = questions.iter().map(|(id, end)| {
        let stands = match end {
            None => raised::Stands::Open {
                asker: "local_s".to_owned(),
                what: "Which file?".to_owned(),
                beside: Vec::new(),
            },
            Some(_) => raised::Stands::Ended(at),
        };
        let raised = Raised {
            id: RaisedId::Question(id.parse().expect("a question")),
            to: "team-lead".to_owned(),
            since: at,
            blocks: false,
            stands,
        };
        (task.clone(), raised)
    });
    let answers = questions.iter().filter_map(|(id, end)| {
        let answer = end.clone()?;
        Some((id.parse::<QuestionId>().expect("a question"), answer))
    });
    raised.collect::<TaskQuestions>().answered(answers)
}

/// Breaks: open the row on any answer where it names one, on a question taken back, or on an answer without words.
#[test]
fn a_question_holds_the_row_until_the_answer_it_names() {
    let own = plan(&[
        "| Any | dev-1 | Q-0012 | waiting |",
        "| Yes | dev-1 | after Q-0013 yes | waiting |",
    ]);
    let untold = Outside::default();
    assert_eq!(own.wait_by(&untold, "Any"), "waits for `Q-0012`");
    let open = untold.told(&told(&[("Q-0012", None), ("Q-0013", None)]));
    assert_eq!(own.wait_by(&open, "Any"), "waits for `Q-0012`");
    assert_eq!(own.wait_by(&open, "Yes"), "waits for `Q-0013 yes`");
    let words = |words: &str| Some(Answer::Words(words.to_owned()));
    let answered = Outside::default().told(&told(&[
        ("Q-0012", words("no")),
        ("Q-0013", words("Yes: now")),
    ]));
    assert_eq!(own.wait_by(&answered, "Any"), "");
    assert_eq!(own.wait_by(&answered, "Yes"), "");
    let otherwise = Outside::default().told(&told(&[
        ("Q-0012", Some(Answer::TakenBack)),
        ("Q-0013", words("yesterday")),
    ]));
    assert_eq!(
        own.wait_by(&otherwise, "Any"),
        "waits for `Q-0012` (taken back)"
    );
    assert_eq!(
        own.wait_by(&otherwise, "Yes"),
        "waits for `Q-0013 yes` (answered otherwise)"
    );
    // What follows the choice may be worded in any way.
    let chosen = |say: &str| {
        Some(Answer::Chosen {
            say: say.parse().expect("a choice"),
            words: "The menu goes live.".to_owned(),
        })
    };
    for (say, waits) in [
        ("yes", ""),
        (
            "yes, for a week",
            "waits for `Q-0013 yes` (answered otherwise)",
        ),
    ] {
        let told = told(&[("Q-0012", chosen("no")), ("Q-0013", chosen(say))]);
        let outside = Outside::default().told(&told);
        assert_eq!(own.wait_by(&outside, "Any"), "");
        assert_eq!(own.wait_by(&outside, "Yes"), waits, "{say}");
    }
    let wordless = Outside::default().told(&told(&[
        ("Q-0012", Some(Answer::Wordless)),
        ("Q-0013", Some(Answer::Wordless)),
    ]));
    assert_eq!(own.wait_by(&wordless, "Any"), "");
    assert_eq!(
        own.wait_by(&wordless, "Yes"),
        "waits for `Q-0013 yes` (answered with no words to judge it by)"
    );
    let unasked = Outside::default().told(&told(&[]));
    assert_eq!(
        own.wait_by(&unasked, "Any"),
        "waits for `Q-0012` (asked in no open task)"
    );
}

/// Break: let the end of one name open the row, or read the rows of its own plan alone.
#[test]
fn a_row_waits_until_every_name_of_its_after_cell_is_done() {
    let last = "| Last | dev-1 | after `Mark`, T-0002 Runs | waiting |";
    let (open, done) = (
        plan(&["| Mark: it | dev-1 | | open |", last]),
        plan(&["| Mark: it | dev-1 | none | done |", last]),
    );
    let (runs, ran) = (
        plan(&["| Runs | dev-2 | | open |"]),
        plan(&["| Runs | dev-2 | | done (merged) |"]),
    );
    assert_eq!(
        open.wait_beside(&runs, "Last"),
        "waits for `Mark`, `T-0002 Runs`"
    );
    assert_eq!(done.wait_beside(&runs, "Last"), "waits for `T-0002 Runs`");
    assert_eq!(open.wait_beside(&ran, "Last"), "waits for `Mark`");
    assert_eq!(done.wait_beside(&ran, "Last"), "");
}

/// Break: take a row that was given up for one that is done, or pass over a name that no plan has.
#[test]
fn a_name_that_never_comes_holds_the_row() {
    let own = plan(&[
        "| Mark | dev-1 | | dropped |",
        "| Last | dev-1 | Mark | open |",
        "| Typo | dev-1 | Mrak and T-0009 Runs | open |",
    ]);
    assert_eq!(
        own.wait_beside(&Plan::default(), "Last"),
        "waits for `Mark` (dropped)"
    );
    assert_eq!(
        own.wait_beside(&Plan::default(), "Typo"),
        "waits for `Mrak` (no such row), `T-0009 Runs` (no such row)"
    );
}

/// Break: take a day or a release's page for a row's name, or open the row while the day is still ahead.
#[test]
fn a_day_a_release_and_an_unknown_request_hold_the_row() {
    let (request, release) = (
        "https://github.com/o/r/pull/7",
        "https://github.com/o/r/releases/tag/v1.2",
    );
    let own = plan(&[&format!(
        "| Last | dev-1 | run 128, {release} and <{request}> | waiting |"
    )]);
    let said =
        format!("waits for `run 128`, `{release}`, `{request}` (linked in no task)");
    assert_eq!(own.wait_beside(&Plan::default(), "Last"), said);
}

/// Breaks: take a run for a row's name; let the row wait on though a log tells that the run is over; or take another run's
/// end for it; or read a hold word by word, and it names no run.
#[test]
fn a_run_holds_the_row_until_a_log_tells_that_it_is_over() {
    let own = plan(&["| Last | dev-1 | run 128 | waiting |"]);
    assert_eq!(
        own.wait_beside(&Plan::default(), "Last"),
        "waits for `run 128`"
    );
    let over = |run| Task {
        runs_over: [run].into(),
        ..Task::default()
    };
    let waits = |task: Task| own.wait_by(&Outside::of(own.every(), &[&task]), "Last");
    assert_eq!(waits(over(127)), "waits for `run 128`");
    assert_eq!(waits(over(128)), "");

    let held = plan(&["| Last | dev-1 | | held (until Run 128 of 3 is over) |"]);
    let names: Vec<Need> = held.every()[0].held_for();
    assert!(
        matches!(
            names[..],
            [Need {
                what: What::Run(128),
                ..
            }]
        ),
        "{names:?}"
    );
}

/// Break: take a draft's page for a release's, and the row waits for good for an address that goes.
#[test]
fn a_drafts_page_never_comes() {
    let draft = "https://github.com/o/r/releases/tag/untagged-0a1b2c";
    let own = plan(&[&format!("| Last | dev-1 | {draft} | waiting |")]);
    assert_eq!(
        own.wait_beside(&Plan::default(), "Last"),
        format!("waits for `{draft}` (a draft's page)")
    );
}

/// Breaks, each in turn: keep the signs as a browser writes them, and GitHub is asked for a tag that no release has; or
/// take a space into the tag, and the name does not read back from a log.
#[test]
fn a_releases_page_names_its_tag_as_git_has_it() {
    let page =
        Need::of("https://github.com/acme/site/releases/tag/%40acme%2Fsite%401.2.0");
    assert_eq!(
        page.what,
        Need::of("release:acme/site@@acme/site@1.2.0").what
    );
    assert!(matches!(page.what, What::Release(_)), "{page:?}");
    let spaced = Need::of("https://github.com/acme/site/releases/tag/v1%20beta");
    assert!(matches!(spaced.what, What::Row { .. }), "{spaced:?}");
}

/// Break: open a parked row with what it names, or a waiting one whose table has no `after` column to read.
#[test]
fn a_state_a_person_wrote_holds_the_row_whatever_it_names() {
    let own = plan(&[
        "| Mark | dev-1 | | done |",
        "| Later | dev-1 | Mark | parked (a yes) |",
    ]);
    assert_eq!(
        own.wait_beside(&Plan::default(), "Later"),
        "is parked (a yes)"
    );
    let old = "| task | owner | state |\n|---|---|---|\n| Mark | dev-1 | done |\n\
               | Later | dev-1 | waiting |\n";
    assert_eq!(
        Plan::from(old).wait_beside(&Plan::default(), "Later"),
        "is waiting"
    );
}

/// Break: write the state into the first table alone, or into every row of the id.
#[test]
fn a_new_state_changes_its_row_alone() {
    let text = "| task | owner |\n|---|---|\n| A | dev-1 |\n\n| task | state | owner |\n|---|---|---|\n| A: one | open | \
                dev-1 |\r\n| A: two | open | dev-2 |\n";
    let plan = Plan::from(text);
    let row = plan.named(&["A", "one"]).remove(0);
    assert_eq!(
        plan.with_state(&row, "done"),
        text.replace("| A: one | open |", "| A: one | done |")
    );
}

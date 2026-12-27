//! What a take asks about the points of the owner that its rows build, and what of the answers is kept.

use std::fs;

use co_core::{
    PointAnswer,
    TakeSaid,
};
use co_review::wanted::Wanted;
use co_store::task::Tasks as _;

use crate::{
    answers::Case,
    fixture::Outcome,
};

/// The question to whoever takes a row, beside the one to its author.
const ASKED: &str = r#"
author = "Answer each."
asked_at_once = { small = 5, large = 5, lines = 10 }
[points]
before = "Do you build it as the owner asked?"
[points.question]
name = "as-asked"
text = "Is it built as the owner asked?"
card = "cards/developer.md:4"
"#;

impl Case {
    /// The points of [`Case::of_points`], with a free row `Oven` that builds P-0001.1 and P-0002.1, `Later` that builds
    /// them too, and `Alone` that names no feature.
    fn of_free_rows() -> Outcome<Case> {
        let case = Case::of_points()?;
        case.set("questions.toml", ASKED)?;
        case.desk.hire("dev-a", "developer", "claude")?;
        let plan = "| task | owner | files | feature | points | state |\n|---|---|---|---|---|---|\n\
                    | Oven: it bakes [no build] | free (developer) | a.rs | Marks | 3 | open |\n\
                    | Later: it shows later [no build] | dry-peer | b.rs | Marks | 3 | open |\n\
                    | Alone: it stands alone [no build] | free (developer) | c.rs | | 3 | open |\n";
        fs::write(case.desk.path("plan.md"), plan)?;
        Ok(case)
    }

    /// Takes `row` with `points`: why it is refused, or nothing.
    fn takes(&self, row: &str, points: &[&str]) -> Outcome<String> {
        let wanted = Wanted {
            rows: vec![row.to_owned()],
            said: TakeSaid {
                alone: Some("the test's".to_owned()),
                ..TakeSaid::default()
            },
            points: points
                .iter()
                .map(|point| point.parse())
                .collect::<Result<_, _>>()?,
        };
        let took = self.desk.co("dev-a").take(self.desk.id(), wanted);
        Ok(took.err().map(|why| why.to_string()).unwrap_or_default())
    }

    /// The answers kept for `row`, each as `<point>=<answer>`.
    fn kept(&self, row: &str) -> Outcome<Vec<String>> {
        let task = self.desk.store().load(&self.desk.task)?;
        let said = task.points.get(row).into_iter().flatten();
        Ok(said.map(|(id, answer)| format!("{id}={answer}")).collect())
    }
}

/// Breaks: give the row before each point is answered; leave out the owner's words; ask of a row that builds none; or ask
/// where the settings hold no such question, or drop an answer unsaid there.
#[test]
fn a_take_asks_about_each_point_of_the_owner_before_the_code() -> Outcome {
    let case = Case::of_free_rows()?;
    let task = &case.desk.task;
    let why = case.takes("Oven", &["P-0001.1=as asked"])?;
    assert!(why.starts_with("nothing is taken yet."), "{why}");
    assert!(why.contains("Do you build it as the owner asked?"), "{why}");
    let open = format!(
        "- P-0002.1 {task}/Marks, one of 2 features, under all the owner's words of the decision, since nobody named \
         its part: \"Show the marks. Talk too.\" (row Oven)"
    );
    assert!(why.contains(&open), "{why}");
    assert!(!why.contains("- P-0001.1"), "it is answered: {why}");
    let command = "--point 'P-0001.1=as asked' --point \"P-0002.1=<answer>\"`";
    assert!(why.ends_with(command), "{why}");
    assert!(case.kept("Oven")?.is_empty());

    let why = case.takes("Oven", &[])?;
    assert!(
        why.contains(&format!(
            "- P-0001.1 {task}/Marks: \"Show the marks\" (row Oven)"
        )),
        "{why}"
    );
    assert_eq!(case.takes("Alone", &[])?, "");

    let case = Case::of_free_rows()?;
    let silent = ASKED.replace("before = \"Do you build it as the owner asked?\"\n", "");
    case.set("questions.toml", &silent)?;
    let unasked = case.takes("Oven", &["P-0001.1=as asked"])?;
    assert!(unasked.contains("leave out its `--point`"), "{unasked}");
    assert_eq!(case.takes("Oven", &[])?, "");
    Ok(())
}

/// Breaks: keep no answer, or one under another row; or ask a later taker again what stands answered.
#[test]
fn the_answers_of_a_take_stand_under_its_row() -> Outcome {
    let case = Case::of_free_rows()?;
    let changed = "P-0001.1=changed: a count; why: a list is long";
    let left = "P-0002.1=in Later: the marks show there";
    assert_eq!(case.takes("Oven", &[changed, left])?, "");
    assert_eq!(case.kept("Oven")?, [changed, left]);
    assert!(case.kept("Later")?.is_empty());

    let plan = fs::read_to_string(case.desk.path("plan.md"))?;
    let free = plan.replace("dev-a (took; was free (developer))", "free (developer)");
    assert_ne!(free, plan);
    fs::write(case.desk.path("plan.md"), free)?;
    assert_eq!(case.takes("Oven", &[])?, "", "each point stands answered");
    let task = case.desk.store().load(&case.desk.task)?;
    let first = task
        .points
        .get("Oven")
        .and_then(|said| said.values().next());
    assert!(matches!(first, Some(PointAnswer::Changed(_))));
    Ok(())
}

/// Breaks: take an answer about a point the row does not build; or leave a point to the row itself, to one that is not
/// there, or to one that does not build it.
#[test]
fn an_answer_is_about_a_point_of_the_row_and_leaves_it_to_one_that_builds_it() -> Outcome
{
    let case = Case::of_free_rows()?;
    let other = "P-0002.1=as asked";
    let stray = case.takes("Alone", &[other])?;
    assert!(
        stray.contains("no row that you take builds P-0002.1"),
        "{stray}"
    );
    for (row, says) in [
        ("Oven", "by Oven itself"),
        ("Gone", "Gone is no open row of"),
        ("Alone", "Alone does not name"),
    ] {
        let left = format!("P-0001.1=in {row}: it is there");
        let why = case.takes("Oven", &[&left, other])?;
        assert!(why.contains(says), "{why}");
    }
    assert!(case.kept("Oven")?.is_empty());
    Ok(())
}

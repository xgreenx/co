//! `co shape`: what a fresh architect is told of a row, who asks and how often, and what is counted.

use std::fs;

use co_core::{
    PrLinked,
    PrRow,
    ShapeAsked,
    ShapeSettled,
    TakeSaid,
    Taken,
};
use co_fixtures::{
    pr,
    tasks::pull,
};
use co_ledger::decisions::{
    Ends,
    Level,
    Reach,
};
use co_review::shape::{
    Looked,
    ShapeCount,
    ShapeToml,
    Tallied,
    Told,
};
use co_store::order::Subtask;

use crate::{
    decided::Decided as _,
    fixture::{
        Desk,
        Outcome,
        Refused as _,
        member,
    },
};

const ONE: &str = pr!(21);
/// The next request of the same row.
const NEXT: &str = pr!(22);
const PLAN: &str = "| row | owner | files | what | why | gives | state | points |\n|---|---|---|---|---|---|---|---|\n\
    | Oven: rebuild the grate by hand | dev-9 (took; was free (developer)) | src/oven | Bread is baked at any hour. | \
    The oven is cold at night. | Fresh bread. | open | 5 |\n\
    | Door: oil it | dev-9 (took; was free (developer)) | src/door | The door is quiet. | | | open | 3 |\n\
    | Roof: tiles | dev-9 (took; was free (developer)) | src/roof | | | | open | 8 |\n";
const ANOTHER: &str = "I looked at the grate.\n\n`Another main object: the fire; falls away: the night rule; costs: a day`";

/// dev-9 has all three rows.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?;
    desk.hire("dev-9", "developer", "claude")?;
    desk.hire("dev-3", "developer", "claude")?;
    fs::write(desk.path("plan.md"), PLAN)?;
    for row in ["Oven", "Door", "Roof"] {
        let taken = Taken {
            role: "developer".into(),
            member: member("dev-9").id,
            name: "dev-9".into(),
            row: row.into(),
            repos: Vec::new(),
            said: TakeSaid::default(),
        };
        desk.write_as("dev-9", taken)?;
    }
    Ok(desk)
}

impl Desk {
    fn shapes(&self) -> Outcome<ShapeToml> {
        Ok(ShapeToml::of(self.co("dev-9").build)?.ok_or("no shape.toml")?)
    }

    /// The question about `row` as `key` asks it.
    fn posed(
        &self,
        key: &str,
        row: &str,
        looked: Looked<'_>,
    ) -> Outcome<Result<String, String>> {
        let settings = self.shapes()?;
        let posed = self.co(key).pose(&settings, self.id(), row, looked);
        Ok(posed
            .map(|posed| posed.text)
            .map_err(|error| error.to_string()))
    }

    /// `answer` came about the row Oven, in the code of `url` or in words.
    fn answered(&self, url: Option<&str>, answer: Option<&str>) -> Outcome {
        let asked = ShapeAsked {
            row: "Oven".into(),
            pr: url.map(pull),
            answer: answer.map(str::to_owned),
            seconds: 90,
            cents: 70,
        };
        Ok(self.co("dev-9").note_shape(self.id(), asked)?)
    }

    /// `url` is for the row Oven.
    fn links_oven(&self, url: &str) -> Outcome {
        let (url, author) = (pull(url), String::new());
        let named = PrRow {
            url: url.clone(),
            row: "Oven".into(),
            beside: Vec::new(),
        };
        self.write_as("dev-9", PrLinked { url, author })?;
        self.write_as("dev-9", named)
    }

    fn hint(&self, url: Option<&str>) -> Outcome<String> {
        let rows = ["Oven", "Door"].map(str::to_owned);
        let pr = url.map(pull);
        Ok(self.co("dev-9").asks_shape(self.id(), &rows, pr.as_ref())?)
    }
}

/// Breaks: tell the row's own text, which holds the solution; the decisions for the whole task, which drown the question; or
/// leave out what is decided for the row.
#[test]
fn an_architect_reads_what_the_row_gives_and_what_is_decided_of_it() -> Outcome {
    let desk = desk()?;
    let task = desk.task.clone();
    let level = |rows: &[&str]| -> Outcome<Option<Reach>> {
        let rows = rows
            .iter()
            .map(|row| row.parse())
            .collect::<Result<_, _>>()?;
        let task = task.parse()?;
        Ok(Some(Reach::of(Level::Task { task, rows }, Ends::Task)?))
    };
    let repository = |repo: &str| -> Outcome<Option<Reach>> {
        Ok(Some(Reach::of(
            Level::Repository(repo.parse()?),
            Ends::Replaced,
        )?))
    };
    let own = pull(ONE).repo.to_string();
    desk.store().root().decide(
        &task,
        &[
            ("P-0001", "the grate stays iron", level(&["Oven"])?),
            ("P-0002", "the door is blue", level(&["Door"])?),
            ("P-0003", "all work ends in May", level(&[])?),
            ("P-0004", "no wood is painted", repository(&own)?),
            ("P-0005", "elsewhere it is", repository("acme/elsewhere")?),
        ],
    )?;
    desk.links_oven(ONE)?;
    let (pr, files) = (pull(ONE), ["src/grate.rs".to_owned()]);
    let code = Looked::Code {
        pr: &pr,
        files: &files,
    };
    let text = desk.posed("dev-9", "Oven", code)??;
    for said in [
        "- what: Bread is baked at any hour.",
        "- gives: Fresh bread.",
        "- the grate stays iron\n",
        "- no wood is painted\n",
        "src/grate.rs",
        "Read the code.",
    ] {
        assert!(text.contains(said), "{said} is missing in:\n{text}");
    }
    for left in ["by hand", "blue", "May", "elsewhere", "Read the shape."] {
        assert!(!text.contains(left), "{left} stands in:\n{text}");
    }
    let words = desk.posed("dev-9", "Oven", Looked::Words("A grate that turns."))??;
    for said in [
        "A grate that turns.",
        "as it is today, without this shape.",
        "The shape is for: src/oven\n",
        "Read the shape.",
    ] {
        assert!(words.contains(said), "{said} is missing in:\n{words}");
    }
    Ok(())
}

/// Breaks: let anybody ask; ask twice at one moment, or never again where no answer came in time.
#[test]
fn the_owner_of_a_row_asks_once_at_each_moment() -> Outcome {
    let desk = desk()?;
    let words = Looked::Words("A grate that turns.");
    let refused = |key, row, looked| -> Outcome<String> {
        Ok(desk.posed(key, row, looked)?.err().unwrap_or_default())
    };
    assert!(refused("dev-3", "Oven", words)?.contains("only who has row Oven"));
    assert!(refused("dev-9", "Roof", words)?.contains("does not say in plain words"));
    desk.answered(None, None)?;
    assert!(
        desk.posed("dev-9", "Oven", words)?.is_ok(),
        "no answer came"
    );
    desk.answered(None, Some(ANOTHER))?;
    assert!(refused("dev-9", "Oven", words)?.contains("it is asked once"));
    let pr = pull(ONE);
    let code = Looked::Code {
        pr: &pr,
        files: &[],
    };
    assert!(refused("dev-9", "Oven", code)?.contains("is not for row Oven"));
    desk.links_oven(ONE)?;
    assert!(
        desk.posed("dev-9", "Oven", code)?.is_ok(),
        "the other moment"
    );
    Ok(())
}

/// Breaks: settle an answer twice; or ask the next time as if the proposal had not been refused.
#[test]
fn a_proposal_that_is_not_taken_is_told_to_the_next_architect() -> Outcome {
    let desk = desk()?;
    let none = desk
        .co("dev-9")
        .settle_shape(desk.id(), "Oven", None)
        .refused();
    assert!(none.contains("no answer about row Oven"), "{none}");
    desk.answered(None, Some(ANOTHER))?;
    let settled =
        desk.co("dev-9")
            .settle_shape(desk.id(), "Oven", Some("the fire is rented"))?;
    let refused = ShapeSettled {
        row: "Oven".into(),
        pr: None,
        refused: Some("the fire is rented".into()),
    };
    assert_eq!(settled, refused);
    desk.co("dev-9")
        .settle_shape(desk.id(), "Oven", None)
        .refused();
    desk.links_oven(ONE)?;
    let pr = pull(ONE);
    let text = desk.posed(
        "dev-9",
        "Oven",
        Looked::Code {
            pr: &pr,
            files: &[],
        },
    )??;
    let told = "- Not taken: the fire; falls away: the night rule; costs: a day. Why: the fire is rented\n";
    assert!(text.contains(told), "{text}");
    Ok(())
}

/// Breaks: name the command for a small row; at each later request; or once the answer is there.
#[test]
fn only_a_new_feature_is_sent_to_an_architect() -> Outcome {
    let desk = desk()?;
    let id = desk.id();
    let taken = desk.hint(None)?;
    assert!(
        taken.contains(&format!("`co shape ask {id} Oven --body-file")),
        "{taken}"
    );
    assert!(!taken.contains("Door"), "{taken}");
    desk.links_oven(ONE)?;
    desk.links_oven(NEXT)?;
    let linked = desk.hint(Some(ONE))?;
    assert!(
        linked.contains(&format!("`co shape ask {id} Oven --code {ONE}`")),
        "{linked}"
    );
    assert_eq!(desk.hint(Some(NEXT))?, "");
    desk.answered(Some(ONE), Some(ANOTHER))?;
    assert_eq!(desk.hint(Some(ONE))?, "");
    Ok(())
}

/// Breaks: count an answer that never came as "none"; mix the two moments; or keep silent of who was not asked.
#[test]
fn the_count_tells_what_came_of_the_questions_and_who_was_not_asked() -> Outcome {
    let desk = desk()?;
    let settings = desk.shapes()?;
    let of = |days| ShapeCount::of(desk.store().reading(), &settings, days);
    assert_eq!(
        of(30)?.words,
        Tallied::default(),
        "nobody asked anything yet"
    );
    desk.links_oven(ONE)?;
    desk.links_oven(NEXT)?;
    desk.answered(None, None)?;
    desk.answered(Some(ONE), Some(ANOTHER))?;
    desk.co("dev-9").settle_shape(desk.id(), "Oven", None)?;
    let row = |row: &str| Subtask {
        task: desk.id().clone(),
        row: row.to_owned(),
    };
    let count = of(30)?;
    let words = Tallied {
        unanswered: 1,
        spent: (90, 70),
        missed: vec![row("Oven"), row("Roof")],
        ..Tallied::default()
    };
    let code = Tallied {
        answers: 1,
        proposals: 1,
        taken: 1,
        spent: (90, 70),
        ..Tallied::default()
    };
    assert_eq!((count.words, count.code), (words, code));
    assert_eq!(count.again, [row("Oven")]);
    Ok(())
}

/// Break: read an answer that was cut, or one without the last line, as a shape that is good.
#[test]
fn an_answer_says_what_its_none_is_worth() -> Outcome {
    let task = "T-0001".parse()?;
    let told = |answer: Option<&str>| {
        let asked = ShapeAsked {
            row: "Oven".into(),
            pr: None,
            answer: answer.map(str::to_owned),
            seconds: 240,
            cents: 0,
        };
        Told {
            task: &task,
            asked: &asked,
        }
        .to_string()
    };
    assert!(told(None).starts_with("No answer about T-0001/Oven came in 240 s."));
    let none = told(Some("Fine.\nAnother main object: none\n"));
    assert!(none.contains("is no proof that a shape is good"), "{none}");
    assert!(
        told(Some(ANOTHER))
            .starts_with("**Another main object for T-0001/Oven:** the fire;")
    );
    Ok(())
}

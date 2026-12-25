//! What a member that comes to rest is told of: the rows it took that nothing moves on, and the words that say so.

use std::collections::BTreeSet;

use co_core::TaskId;
use co_fixtures::pr;
use co_fixtures::tasks::pull;
use co_review::at_rest::{AtRest, Unheld};
use co_review::free::FreeRow;
use co_store::roster::Roster;

use crate::fixture::{Desk, Outcome};

impl Desk {
    /// The rows of the member `name` that nothing moves on, `moved` told as the tasks that something does.
    fn standing(&self, name: &str, moved: &BTreeSet<TaskId>) -> Outcome<Vec<FreeRow>> {
        let roster = Roster::of(self.store())?;
        let member = roster.by_session(&format!("local_{name}")).ok_or("no member")?;
        Ok(self.co(name).standing_still(member, &roster, moved)?)
    }
}

/// Breaks: count a row that nobody took yet, one of another member, one whose request is open, one that waits, or one
/// of a task that something moves on.
#[test]
fn a_row_its_member_took_stands_still_until_a_request_a_wait_or_a_run_moves_it() -> Outcome {
    let desk = Desk::open()?;
    for key in ["dev-row", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    desk.plan(&[
        ("A", "dev-row", "any", "open"),
        ("B", "dev-row", "any", "open"),
        ("C", "dev-two", "any", "open"),
    ])?;
    let still = |moved: &BTreeSet<TaskId>| -> Outcome<Vec<String>> {
        let rows = desk.standing("dev-row", moved)?;
        Ok(rows.iter().map(|one| one.row.id().to_owned()).collect())
    };
    let none = BTreeSet::new();
    let task: TaskId = desk.task.parse()?;
    assert_eq!(still(&none)?, Vec::<String>::new(), "none is taken");
    desk.co("dev-row").take(&task, "A")?;
    desk.co("dev-two").take(&task, "C")?;
    assert_eq!(still(&none)?, ["A"]);
    let rest = AtRest {
        unheld: Some(Unheld {
            id: "M-0012".parse()?,
            to: "lead-1".to_owned(),
        }),
        rows: desk.standing("dev-row", &none)?,
    };
    assert_eq!(
        rest.to_string(),
        format!(
            "M-0012 asks lead-1 something, and nothing holds them to it. If you wait for it, send it again as an ask: \
             `co msg send lead-1 --body-file -`.\n\
             {task} A, which you took, has no open request, no run and nothing it waits for: Work. Go on with it, or say \
             what holds it: send that as an ask, or let the row go with `co leave {task}/A \"<question>\"`.\n\
             If neither fits, or a command of yours still works on it, end your turn: it ends then."
        )
    );
    assert_eq!(still(&BTreeSet::from([task.clone()]))?, Vec::<String>::new(), "a run");

    desk.linked_to(&desk.task, pr!(21))?;
    let mut co = desk.co("dev-row");
    let begun = co.open_row(&task, "A")?;
    co.row_of(&task, &pull(pr!(21)), Some(begun))?;
    assert_eq!(still(&none)?, Vec::<String>::new(), "its request is open");
    Ok(())
}

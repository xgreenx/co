//! What a task is for, from the words its opener said.

use co_store::goal::Goal;

/// Words said as a list keep every item of it. Break: read the words as an intake's item, which ends at a bullet.
#[test]
fn a_goal_said_as_a_list_keeps_its_items() {
    let said = "Mend the page:\n- its title\n- its links\n\n- its footer";
    let goal = Goal::said(said).expect("a goal");
    assert_eq!(
        goal.whole,
        "Mend the page: - its title - its links - its footer"
    );
}

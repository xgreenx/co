//! The steps of a hand-in: their order, and what a call that was cut off leaves to the next one.

use co_cli::cmd::company::{
    Step,
    Writes,
};
use co_core::Refusal;

/// What a hand-in wrote, and the step at which it is cut off.
#[derive(Default)]
struct Wrote {
    steps: Vec<Step>,
    cut: Option<Step>,
}

impl Writes for Wrote {
    fn stands(&mut self, step: Step) -> Result<bool, Refusal> {
        Ok(self.steps.contains(&step))
    }

    fn write(&mut self, step: Step) -> Result<(), Refusal> {
        if self.cut == Some(step) {
            return Err(Refusal::new("cut off"));
        }
        self.steps.push(step);
        Ok(())
    }
}

/// Breaks: open a request to its reviewers before its review or its merge line stands; go on after a refusal; or write a step
/// twice.
#[test]
fn a_hand_in_that_was_cut_off_goes_on_and_is_ready_last() -> Result<(), Refusal> {
    let order = [
        Step::Text,
        Step::Link,
        Step::Review,
        Step::Line,
        Step::Ready,
    ];
    for (at, cut) in order.into_iter().enumerate() {
        let mut wrote = Wrote {
            cut: Some(cut),
            ..Wrote::default()
        };
        let refused = Step::go(&mut wrote).expect_err("cut off").to_string();
        assert!(
            refused.contains(&format!("{cut} is not written: cut off")),
            "{refused}"
        );
        assert_eq!(wrote.steps, order[..at]);
        wrote.cut = None;
        Step::go(&mut wrote)?;
        assert_eq!(wrote.steps, order);
        Step::go(&mut wrote)?;
        assert_eq!(wrote.steps, order, "each once");
    }
    Ok(())
}

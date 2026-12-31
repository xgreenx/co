//! The review of a request that a coworker opened, from its first look to the one after their push.

use co_core::{
    ActionSummed,
    PrCoworkers,
    PrOutside,
};

use super::*;

/// Breaks: begin the first look over the memory of other work; begin the next one anew once the cache of the first is gone and a
/// summary stands; or do so for a reader who takes over, or once something else was done in that conversation.
#[test]
fn a_coworkers_request_is_read_again_where_it_was_read_first() -> Outcome {
    let review = Action::review("developer", pull(URL).into());
    for (is_outside, is_coworkers) in [(true, true), (true, false), (false, false)] {
        let mut way = Way::open(false)?;
        way.writes("08:00", takes(ROW))?;
        if is_outside {
            let opened = PrOutside {
                url: pull(URL),
                author: "ada".to_owned(),
            };
            way.writes_as("co-watch", "09:01", opened)?;
        }
        if is_coworkers {
            way.writes_as("co-watch", "09:02", PrCoworkers { url: pull(URL) })?;
        }
        let seat = |way: &Way, since: &[&str]| -> Outcome {
            let since: Vec<At> =
                since.iter().map(|time| at(time)).collect::<Outcome<_>>()?;
            way.case.has_seats("local_manager", &since)
        };
        seat(&way, &["09:10"])?;
        way.goes("09:11", None)?;
        let chat = way.file(DEV);
        assert!(!fs::read_to_string(&chat)?.contains("the work"));
        way.turn(DEV, "09:12", "the first look")?;
        let summed = ActionSummed {
            action: review.to_string(),
            text: "Two findings are open.".to_owned(),
        };
        way.writes("09:13", summed)?;
        way.writes("09:14", verdict_of("developer", Decision::Changes))?;
        seat(&way, &[])?;
        way.writes(
            "09:15",
            WentBack {
                row: ROW.to_owned(),
                leaves: RUNS.to_owned(),
            },
        )?;
        way.goes("09:16", None)?;
        assert!(fs::read_to_string(&chat)?.contains("the work"));

        seat(&way, &["15:00"])?;
        way.goes("15:01", None)?;
        let text = fs::read_to_string(&chat)?;
        assert_eq!(text.contains("the first look"), is_coworkers, "{text}");
        assert!(!text.contains("the work"), "{text}");
    }
    Ok(())
}

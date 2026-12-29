//! The lines of a request's text that say why it keeps apart from the others.

use co_github::crowd::{
    Apart,
    Change,
};

const RUN: &str = "https://github.com/ada/engine/actions/runs/7";

/// Breaks: take a line for one with nothing after its label, or `Mends:` for one that names no run; or drop the link of a
/// job of the run, or of a step of it.
#[test]
fn a_line_says_why_a_request_keeps_apart_only_whole() {
    let run = || Apart::Mends(RUN.parse().expect("a run"));
    let alone = Apart::Alone("it mends a gap".to_owned());
    let waits = Apart::Waits("each merges soon".to_owned());
    for (line, said) in [
        ("Alone: it mends a gap", Some(alone)),
        ("  Waits: each merges soon ", Some(waits)),
        (&format!("Mends: {RUN}"), Some(run())),
        (&format!("Mends: {RUN}/job/3#step:4:1"), Some(run())),
        (&format!("Mends: {RUN}, which is red"), None),
        ("Mends: the red main branch", None),
        ("Alone:", None),
        ("It stands Alone: yes", None),
    ] {
        assert_eq!(line.parse().ok(), said, "{line}");
        if let Some(said) = said {
            assert_eq!(said.to_string().parse(), Ok(said));
        }
    }
    let text = "Why.\n\nMends: the red main branch\n";
    let change = Change {
        own: None,
        branch: None,
        files: &[],
        text,
    };
    assert_eq!((change.closed(), change.may_wait()), (false, false));
}

/// Breaks: write a second line of one kind; touch another; or write below the list of what the request took in, which is
/// read to the end of the text.
#[test]
fn a_line_goes_into_the_text_once_and_above_what_was_joined() {
    let alone = |why: &str| Apart::Alone(why.to_owned());
    let list = "**Joined**\n\n- The bell, from the branch `bell`\n";
    let first = alone("it mends a gap").put_into(&format!("Why.\n\n{list}"));
    assert_eq!(first, format!("Why.\n\nAlone: it mends a gap\n\n{list}"));
    let waits = Apart::Waits("each merges soon".to_owned()).put_into("Why.");
    assert_eq!(waits, "Why.\n\nWaits: each merges soon\n");
    let both = alone("a version").put_into(&waits);
    let again = alone("a page").put_into(&both);
    assert_eq!(again, "Why.\n\nWaits: each merges soon\n\nAlone: a page\n");
    assert_eq!(alone("a page").put_into(""), "Alone: a page\n");
}

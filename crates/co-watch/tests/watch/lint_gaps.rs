//! What the team lead of a request hears of files that the tool keeps from a lint.

use co_callers::{
    NoIndex,
    Why,
};
use co_core::StaffLimits;
use co_fixtures::settings::settings;
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    lint_gaps::{
        LintGaps,
        LintGapsTold,
    },
};
use jiff::Timestamp;

use crate::lints::{
    Case,
    NEXT,
};

/// Breaks: tell of a gap at its first look, or at each; tell its author; or tell of one that the change itself brought.
#[test]
fn the_team_lead_hears_once_of_what_the_tool_can_not_read() {
    let mut case = Case::new();
    let mut duty = LintGaps {
        looks: case.looks.clone(),
        staff: case.staff(),
        settings: settings(StaffLimits::default()),
    };
    let mut told = LintGapsTold::default();
    let mut tells =
        || -> Vec<Tell> { duty.pass(&mut told, Timestamp::UNIX_EPOCH).expect("a pass") };
    let head = case.push(NEXT.file, "pub fn next(row: &Row) {}\n");
    let hindered = NoIndex::Never(Why::Hindered("error: no such crate".to_owned()));
    let shelf = case.shelf();
    // Its base is not read either, so the change is not why.
    for commit in [&case.base, &head] {
        shelf
            .keep_none(commit, Some(&case.base), hindered.clone())
            .expect("kept");
    }
    assert_eq!(tells(), [], "nobody looked");
    case.pass(&head);
    assert_eq!(tells(), [], "it is tried once more");
    let sent = tells();
    let [tell] = sent.as_slice() else {
        panic!("one message: {sent:?}")
    };
    assert_eq!(tell.address, "local_team-lead");
    for part in [NEXT.file, "no such crate", "co pr pass"] {
        assert!(tell.text.contains(part), "{part}: {}", tell.text);
    }
    assert_eq!(tells(), [], "the same files");
}

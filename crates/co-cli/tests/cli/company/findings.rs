//! `co findings known`: what it lists.

use co_core::{
    Decision,
    Mend,
    Severity,
    Tags,
    Verdict,
};
use co_fixtures::tasks::{
    found,
    verdict_of,
};

use super::*;

/// Breaks: ask a command that only reads for the store to write; or print what waits for a row before the known issues, or as
/// one of them.
#[test]
fn what_a_merged_request_left_is_listed() {
    let case = Case::new();
    let _post = case.daemon();
    let small = |mend, place: &str| Tags {
        place: place.to_owned(),
        severity: Some(Severity::Low),
        mend: Some(mend),
        ..found()
    };
    let left = Verdict {
        findings: vec![small(Mend::Later, "a.txt:3"), small(Mend::Leave, "b.txt:7")],
        ..verdict_of("developer", Decision::Approve)
    };
    let merged = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    for (key, body) in [
        ("local_developer", linked(URL)),
        ("local_peer", left.into()),
        ("local_developer", merged.into()),
    ] {
        let written = case.folder.append(&case.task, &session(key), body, None);
        written.expect("an event");
    }

    let listed = case.co("developer", &["findings", "known"], "");
    assert_eq!(listed.code, Some(0), "{}", listed.err);
    let [issue, waits] = ["`b.txt:7`", "`a.txt:3`"].map(|place| listed.out.find(place));
    assert!(issue.is_some() && issue < waits, "{}", listed.out);
}

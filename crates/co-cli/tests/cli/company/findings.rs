//! `co findings known`: what it lists, and who has what waits written into a row.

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

/// Breaks: ask a command that only reads for the store to write; let a developer have a row written; or write what is a known
/// issue into it.
#[test]
fn a_team_lead_alone_has_what_waits_written_into_a_row() {
    let case = Case::new();
    let _post = case.daemon();
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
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
    let known = |key: &str, more: &[&str]| {
        let args = [&["findings", "known"], more].concat();
        case.co(key, &args, "")
    };

    let listed = known("developer", &[]);
    assert_eq!(listed.code, Some(0), "{}", listed.err);
    let [issue, waits] = ["`b.txt:7`", "`a.txt:3`"].map(|place| listed.out.find(place));
    assert!(issue.is_some() && issue < waits, "{}", listed.out);

    let refused = known("developer", &["--row"]);
    assert_eq!(refused.code, Some(1), "{}", refused.out);
    assert!(
        refused
            .err
            .contains("to have findings written into a row at once belongs to the"),
        "{}",
        refused.err
    );
    let plan = || fs::read_to_string(case.path("plan.md")).expect("the plan");
    assert_eq!(plan(), PLAN);

    let written = known("team-lead", &["--row"]);
    assert_eq!(written.code, Some(0), "{}", written.err);
    assert_eq!(written.out, format!("written: {}/Later1\n", case.task));
    assert!(plan().contains("`a.txt:3`"), "{}", plan());
    assert!(!plan().contains("b.txt"), "{}", plan());
    let again = known("team-lead", &["--row"]);
    assert_eq!(again.out, "nothing waits for a row\n", "{}", again.err);
}

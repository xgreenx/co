//! A standing member whose role is on a company brief counts under its role's own kind.

use std::collections::BTreeSet;

use co_usage::{
    Tokens,
    document::Ask,
    ledger::{
        Charge,
        Ledger,
        Member,
        Use,
    },
};
use jiff::{
    Timestamp,
    civil::date,
};

#[test]
fn a_standing_member_on_a_brief_counts_under_its_role_and_a_reviewer_as_review() {
    let mut ledger = Ledger::new(
        BTreeSet::from(["assistant".to_owned(), "process-contractor".to_owned()]),
        None,
    );
    for (key, role, input) in [
        ("local_a", "assistant", 5),
        ("local_p", "process-contractor", 3),
        ("local_s", "reviewer", 7),
    ] {
        let member = Member {
            key: key.to_owned(),
            standing: Some(role.to_owned()),
            ..Member::default()
        };
        ledger.add(&Charge {
            tasks: &["T-0310".to_owned()],
            member: &member,
            kind: Use::Work,
            verdicts: &[],
            tokens: &Tokens::counted(input, 0, 0, 0),
            day: Some(date(2026, 12, 17)),
            agent: false,
        });
    }
    let tasks = ledger
        .document(&Ask::default(), Timestamp::UNIX_EPOCH)
        .tasks;
    let kinds: Vec<(&str, u64)> = tasks["T-0310"]
        .kinds
        .iter()
        .map(|(kind, tokens)| (kind.as_str(), tokens.input))
        .collect();
    assert_eq!(
        kinds,
        vec![("assistant", 5), ("process-contractor", 3), ("review", 7)]
    );
}

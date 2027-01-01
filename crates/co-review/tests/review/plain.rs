//! Why a merge is the owner's, in the owner's words.

use co_core::{
    Critical,
    HeldBy,
};
use co_review::plain::Plain as _;

/// Break: hand on the rule's own words, or leave out the words written for a path.
#[test]
fn the_owner_reads_each_reason_without_a_key_of_the_settings() {
    let path = |why: HeldBy, reason: Option<&str>| Critical::Path {
        path: "src/pay.rs".into(),
        why,
        reason: reason.map(str::to_owned),
    };
    let asked = HeldBy::Asked {
        role: "security-auditor".into(),
        check: "not-critical".into(),
    };
    for (why, says) in [
        (Critical::Unlisted, "GitHub doesn't list them all"),
        (
            Critical::UnknownKey("nevr".into()),
            "Our settings have a mistake",
        ),
        (
            Critical::UnknownImportance("high".into()),
            "Our settings have a mistake",
        ),
        (
            Critical::Task("T-0001".into()),
            "T-0001 asks you about every pull request.",
        ),
        (
            Critical::Handed("it decides how names work".into()),
            "The manager asks you about it: it decides how names work",
        ),
        (
            path(HeldBy::Never, None),
            "It changes src/pay.rs. That always needs your yes.",
        ),
        (
            path(HeldBy::Never, Some("it moves money")),
            "It changes src/pay.rs: it moves money. That always needs your yes.",
        ),
        (
            path(HeldBy::Unnamed, None),
            "Changes there merge only with your yes.",
        ),
        (
            path(HeldBy::Guard, None),
            "It changes src/pay.rs. That decides which checks run",
        ),
        (
            path(HeldBy::Marked, None),
            "src/pay.rs. A line of it needs your yes",
        ),
        (
            path(HeldBy::Lines, None),
            "src/pay.rs. A line of it needs your yes",
        ),
        (
            path(asked, None),
            "No security auditor has said that this is not critical, so",
        ),
    ] {
        let plain = why.plain();
        assert!(plain.contains(says), "{plain}");
        assert!(!plain.contains('[') && !plain.contains("`"), "{plain}");
    }
}

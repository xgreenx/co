//! What is held for each of many ids.

use co_store::by_id::ById;

/// Breaks: in `ById::place`, a late id put at the end, or in `or_default`, a held value written anew.
#[test]
fn a_late_id_is_found_and_a_held_value_stays() {
    let mut held: ById<u64, Vec<&str>> = ById::default();
    for (id, word) in [
        (5, "five"),
        (9, "nine"),
        (7, "late"),
        (5, "again"),
        (1, "first"),
    ] {
        held.or_default(id).push(word);
    }
    held.put(9, vec!["new"]);
    held.put(8, vec!["put"]);
    let all: Vec<_> = held
        .ids()
        .map(|id| (id, held.get(id).cloned().unwrap_or_default()))
        .collect();
    assert_eq!(
        all,
        [
            (1, vec!["first"]),
            (5, vec!["five", "again"]),
            (7, vec!["late"]),
            (8, vec!["put"]),
            (9, vec!["new"]),
        ]
    );
    assert!(held.holds(7) && !held.holds(6));
    assert_eq!(held.get(6), None);
}

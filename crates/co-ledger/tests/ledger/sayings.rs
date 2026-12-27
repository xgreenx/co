//! What a task's `intake.md` quotes of the owner, line by line.

use co_core::company::OWNER;
use co_ledger::decisions::Saying;

/// The moment as written and the words of the only saying in `line`, whose `{O}` is the owner's name.
fn read(line: &str) -> Option<(String, String)> {
    let mut sayings = Saying::all(&line.replace("{O}", &OWNER));
    assert!(sayings.len() < 2, "{line}");
    sayings
        .pop()
        .map(|saying| (saying.said.to_string(), saying.words))
}

/// Break: take the first quote of the line, one in the head or in the brackets after it, for the owner's words, or read
/// a day alone as its midnight.
#[test]
fn a_line_gives_the_owners_words_and_when_they_were_said() {
    for (line, said, words) in [
        (
            r#"- **{O}, 2026-12-17T09:30Z, chat** (dev-1): "Yes, red.""#,
            "2026-12-17T09:30Z",
            "Yes, red.",
        ),
        (
            r#"- **{O}'s answer, 2026-12-17 ~09:30Z** (on "the cart (red)?"): "Yes.""#,
            "2026-12-17T09:30Z",
            "Yes.",
        ),
        (
            r#"- **{O}, 2026-12-17, on "The cart"**: "Paint it.""#,
            "2026-12-17",
            "Paint it.",
        ),
        (
            r#"- **{O}, in chat** on 2026-12-17T09:30:15Z: "Call it \"Cart\".""#,
            "2026-12-17T09:30:15Z",
            r#"Call it "Cart"."#,
        ),
    ] {
        assert_eq!(
            read(line),
            Some((said.to_owned(), words.to_owned())),
            "{line}"
        );
    }
}

/// Break: leave the quotes off, and what a member wrote between two of them reads as the owner's.
#[test]
fn a_line_that_quotes_twice_keeps_its_quotes() {
    let line = r#"- **{O}, 2026-12-17**: "Red." and later "Or blue.""#;
    let words = read(line).map(|(_, words)| words);
    assert_eq!(words.as_deref(), Some(r#""Red." and later "Or blue.""#));
}

/// Break: take any line that begins with the owner's name.
#[test]
fn a_line_without_words_a_day_or_the_owner_gives_nothing() {
    for line in [
        "- **{O}, 2026-12-17**: said yes.",
        r#"- **{O}, 2026-12-17**: " ""#,
        r#"- **{O}, in chat**: "Yes.""#,
        r#"- **{O}land, 2026-12-17**: "Yes.""#,
        r#"- **{O}, 2026-13-41**: "Yes.""#,
        r#"- **Goal**: "Yes." 2026-12-17"#,
        r#"- **{O}, 2026-12-17: "Yes.""#,
    ] {
        assert_eq!(read(line), None, "{line}");
    }
}

//! A quote of someone else's text, as Python's `prwatch.quote` writes it; the alert watch's quoted cases are in
//! `alerts.rs`.

use co_watch::quote::Quote;

/// The first three lines, each marked; the text's own surrounding whitespace dropped.
#[test]
fn a_quote_keeps_the_first_three_lines() {
    assert_eq!(
        Quote::of("\n  one\ntwo\r\nthree\rfour\n").to_string(),
        "> one\n> two\n> three"
    );
}

/// A quote over 300 characters keeps 299 and marks the cut.
#[test]
fn a_long_quote_is_cut_and_marked() {
    let quoted = Quote::of(&"é".repeat(400)).to_string();
    assert_eq!(quoted, format!("> {}…", "é".repeat(299)));
}

/// Break: keep the first lines, or the first characters of a long last one, and the error itself is lost.
#[test]
fn a_quote_of_an_end_keeps_the_last_lines() {
    assert_eq!(
        Quote::end("one\ntwo\nthree\r\nno route\n").to_string(),
        "> two\n> three\n> no route"
    );
    let long = format!("{}: no route", "é".repeat(400));
    let quoted = Quote::end(&long).to_string();
    assert_eq!(quoted, format!("> …{}: no route", "é".repeat(289)));
    assert_eq!(Quote::end("no route").to_string(), "> no route");
}

/// A text of only whitespace, a no-break space and a line separator included, quotes as nothing.
#[test]
fn a_blank_text_quotes_as_nothing() {
    assert!(Quote::of(" \t\u{a0}\u{2028}\n").is_empty());
    assert_eq!(Quote::of("").to_string(), "");
}

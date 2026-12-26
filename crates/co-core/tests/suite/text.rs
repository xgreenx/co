//! `EveryLine`: a text cut at every line break a reader may see. `Headed`: a text without the head of its file.
//! `Beginning`: a text shown by its first characters.

use co_core::{
    Beginning,
    EveryLine,
    Headed,
};

/// Each of Unicode's mandatory breaks ends a line, `\r\n` once, and an empty line between two breaks stays. Break: cut
/// with `str::lines`, or keep what follows the last break when nothing does.
#[test]
fn every_break_ends_a_line() {
    let text = "a\r\nb\rc\x0bd\x0ce\u{85}f\u{2028}g\u{2029}h\n\ni\n";
    assert_eq!(
        text.every_line(),
        ["a", "b", "c", "d", "e", "f", "g", "h", "", "i"]
    );
    assert!("".every_line().is_empty());
}

/// Only a whole block at the very start is a head. Break: take a line `---` further down for one, or cut at a head that
/// nothing ends.
#[test]
fn a_text_goes_without_its_head() {
    assert_eq!(
        "---\nname: x\n---\n\nYou work.\n".past_head(),
        "You work.\n"
    );
    for whole in [
        "You work.\n\n---\nname: x\n---\nMore.",
        "---\nname: x\nYou work.",
    ] {
        assert_eq!(whole.past_head(), whole);
    }
}

/// Break: count bytes, or mark a text of just that length as cut.
#[test]
fn a_beginning_counts_characters_and_marks_what_it_leaves_out() {
    assert_eq!("žluť".beginning(4), "žluť");
    assert_eq!("žluťák".beginning(4), "žluť…");
}

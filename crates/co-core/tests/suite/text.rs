//! `EveryLine`: a text cut at every line break a reader may see.

use co_core::EveryLine;

/// Each of Unicode's mandatory breaks ends a line, `\r\n` once, and an empty line between two breaks stays. Break: cut
/// with `str::lines`, or keep what follows the last break when nothing does.
#[test]
fn every_break_ends_a_line() {
    let text = "a\r\nb\rc\x0bd\x0ce\u{85}f\u{2028}g\u{2029}h\n\ni\n";
    assert_eq!(text.every_line(), ["a", "b", "c", "d", "e", "f", "g", "h", "", "i"]);
    assert!("".every_line().is_empty());
}

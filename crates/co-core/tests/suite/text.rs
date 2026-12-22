//! Text read as Python reads it, checked against Python 3.14's answers for every code point
//! (`fixtures/text`, regenerated as its README says).

use co_core::{PyLines, PythonChar, PythonText};

/// Every code point a fixture line names: a `first last` hex range or one hex code point.
fn code_points(fixture: &str) -> Vec<u32> {
    fixture
        .lines()
        .flat_map(|line| {
            let mut ends = line
                .split(' ')
                .map(|end| u32::from_str_radix(end, 16).expect("a hex code point"));
            let first = ends.next().expect("a first code point");
            first..=ends.next().unwrap_or(first)
        })
        .collect()
}

/// The chars where `held` disagrees with `fixture`: a named code point it fails, or another it holds for.
fn agrees(fixture: &str, held: fn(char) -> bool) -> Vec<String> {
    let named = code_points(fixture);
    (0..=0x10ffff)
        .filter_map(char::from_u32)
        .filter(|&c| held(c) != named.binary_search(&(c as u32)).is_ok())
        .map(|c| format!("{:#x}", c as u32))
        .collect()
}

/// Break: `char::is_whitespace` alone misses the separators U+1C–U+1F that `str.isspace()` holds.
#[test]
fn whitespace_is_python_s_for_every_char() {
    assert_eq!(
        agrees(include_str!("../fixtures/text/space.txt"), PythonChar::python_space),
        Vec::<String>::new()
    );
}

/// Break: a class without `\p{Z}` prints U+00A0 and U+2028, which `str.isprintable()` refuses.
#[test]
fn printable_is_python_s_for_every_char() {
    let unprintable = |c: char| !c.printable();
    assert_eq!(
        agrees(include_str!("../fixtures/text/unprintable.txt"), unprintable),
        Vec::<String>::new()
    );
}

#[test]
fn strip_split_and_spaced_cut_where_python_does() {
    let text = "\u{1f} a\u{3000}b\u{85}\t c \u{1c}";
    assert_eq!(text.trim_python(), "a\u{3000}b\u{85}\t c");
    assert_eq!(text.words().collect::<Vec<_>>(), ["a", "b", "c"]);
    assert_eq!(text.spaced(), "a b c");
    assert_eq!(" \u{a0} ".spaced(), "");
}

#[test]
fn lines_end_where_splitlines_ends_them() {
    assert_eq!("a\r\nb\x0bc\u{2028}d\n".py_lines(), ["a", "b", "c", "d"]);
}

/// A whole text prints only when each of its chars does; one regex pass gives the answer `str.isprintable()` gives.
/// Break: a pattern anchored to one char (`^…$`) reads every text longer than a char as printable.
#[test]
fn a_text_prints_only_when_every_char_does() {
    assert!(PythonText::printable("plain text, ünïcode ok"));
    assert!(PythonText::printable(""));
    assert!(!PythonText::printable("tab\there"));
    assert!(!PythonText::printable("a\u{a0}b"));
    assert!(!PythonText::printable("end\u{2028}"));
}

#[test]
fn repr_spells_a_text_as_python_s_repr() {
    // Python 3.14's `repr()` of each.
    let cases = [
        ("P2", "'P2'"),
        ("it's", "\"it's\""),
        ("a\"b'c", r#"'a"b\'c'"#),
        (
            "a\tb\n\r\u{0}\u{7f}\u{a0}\u{200b}\u{1F600}\u{E0001}\\",
            "'a\\tb\\n\\r\\x00\\x7f\\xa0\\u200b\u{1F600}\\U000e0001\\\\'",
        ),
        ("Ünïcode café", "'Ünïcode café'"),
    ];
    for (text, spelt) in cases {
        assert_eq!(text.repr(), spelt, "{text:?}");
    }
}

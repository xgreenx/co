//! Shell words read as Python 3.14's `shlex` reads them.
//!
//! Each table row is an input and Python's answer: `shlex.split(text)` for `SPLIT`; for `PUNCTUATED`, a
//! `shlex.shlex(text, posix=True, punctuation_chars="();<>|&\n")` with `commenters = ""`, `whitespace = " \t\r"`
//! and `whitespace_split = True`, as `command.py`'s `_words` builds it. An error
//! row is the `ValueError` Python raises. Regenerate by running those calls on each input.

use co_core::shlex::{LexError, Lexer};

const SPLIT: &[(&str, Result<&[&str], LexError>)] = &[
    ("a b c", Ok(&["a", "b", "c"])),
    ("  a  ", Ok(&["a"])),
    ("", Ok(&[])),
    ("''", Ok(&[""])),
    ("\"\"", Ok(&[""])),
    ("a''b", Ok(&["ab"])),
    ("'a b'", Ok(&["a b"])),
    ("\"a b\"", Ok(&["a b"])),
    ("\"a\\\"b\"", Ok(&["a\"b"])),
    ("\"a\\$b\"", Ok(&["a\\$b"])),
    ("\"a\\\\b\"", Ok(&["a\\b"])),
    ("a\\ b", Ok(&["a b"])),
    ("\\", Err(LexError::NoEscapedCharacter)),
    ("'abc", Err(LexError::NoClosingQuotation)),
    ("\"abc", Err(LexError::NoClosingQuotation)),
    ("a'b'c", Ok(&["abc"])),
    ("a#b", Ok(&["a#b"])),
    ("a;b", Ok(&["a;b"])),
    ("a&&b", Ok(&["a&&b"])),
    ("a||b", Ok(&["a||b"])),
    ("a|b", Ok(&["a|b"])),
    ("a>b", Ok(&["a>b"])),
    ("2>&1", Ok(&["2>&1"])),
    ("a\nb", Ok(&["a", "b"])),
    ("(a)", Ok(&["(a)"])),
    ("a;;b", Ok(&["a;;b"])),
    ("x=$(cat f)", Ok(&["x=$(cat", "f)"])),
    ("echo `date`", Ok(&["echo", "`date`"])),
    ("a\\;b", Ok(&["a;b"])),
    ("a ;b", Ok(&["a", ";b"])),
    ("a; b", Ok(&["a;", "b"])),
    ("'a;b'", Ok(&["a;b"])),
    ("\\'", Ok(&["'"])),
    ("\"\\'\"", Ok(&["\\'"])),
    ("é ü", Ok(&["é", "ü"])),
    ("a\tb\rc", Ok(&["a", "b", "c"])),
    ("&>file", Ok(&["&>file"])),
    (">>f", Ok(&[">>f"])),
    ("<<EOF", Ok(&["<<EOF"])),
    (";'a'", Ok(&[";a"])),
    ("a'b;c'd", Ok(&["ab;cd"])),
    ("\"\"a", Ok(&["a"])),
    ("a\"\"", Ok(&["a"])),
    ("'' ''", Ok(&["", ""])),
    ("a ''", Ok(&["a", ""])),
    ("''a", Ok(&["a"])),
    ("\\\\", Ok(&["\\"])),
    ("\"\\n\"", Ok(&["\\n"])),
    ("\\n", Ok(&["n"])),
    ("a\\", Err(LexError::NoEscapedCharacter)),
    ("; ;", Ok(&[";", ";"])),
    ("a;'' b", Ok(&["a;", "b"])),
    ("|&;", Ok(&["|&;"])),
    (
        "gh pr merge 9 # --admin",
        Ok(&["gh", "pr", "merge", "9", "#", "--admin"]),
    ),
    ("x\\\ny", Ok(&["x\ny"])),
    ("'a'\"b\"c", Ok(&["abc"])),
    ("\"$x\"", Ok(&["$x"])),
    ("a\n\nb", Ok(&["a", "b"])),
    ("&&'x'", Ok(&["&&x"])),
];

const PUNCTUATED: &[(&str, Result<&[&str], LexError>)] = &[
    ("a b c", Ok(&["a", "b", "c"])),
    ("  a  ", Ok(&["a"])),
    ("", Ok(&[])),
    ("''", Ok(&[""])),
    ("\"\"", Ok(&[""])),
    ("a''b", Ok(&["ab"])),
    ("'a b'", Ok(&["a b"])),
    ("\"a b\"", Ok(&["a b"])),
    ("\"a\\\"b\"", Ok(&["a\"b"])),
    ("\"a\\$b\"", Ok(&["a\\$b"])),
    ("\"a\\\\b\"", Ok(&["a\\b"])),
    ("a\\ b", Ok(&["a b"])),
    ("\\", Err(LexError::NoEscapedCharacter)),
    ("'abc", Err(LexError::NoClosingQuotation)),
    ("\"abc", Err(LexError::NoClosingQuotation)),
    ("a'b'c", Ok(&["abc"])),
    ("a#b", Ok(&["a#b"])),
    ("a;b", Ok(&["a", ";", "b"])),
    ("a&&b", Ok(&["a", "&&", "b"])),
    ("a||b", Ok(&["a", "||", "b"])),
    ("a|b", Ok(&["a", "|", "b"])),
    ("a>b", Ok(&["a", ">", "b"])),
    ("2>&1", Ok(&["2", ">&", "1"])),
    ("a\nb", Ok(&["a", "\n", "b"])),
    ("(a)", Ok(&["(", "a", ")"])),
    ("a;;b", Ok(&["a", ";;", "b"])),
    ("x=$(cat f)", Ok(&["x=$", "(", "cat", "f", ")"])),
    ("echo `date`", Ok(&["echo", "`date`"])),
    ("a\\;b", Ok(&["a;b"])),
    ("a ;b", Ok(&["a", ";", "b"])),
    ("a; b", Ok(&["a", ";", "b"])),
    ("'a;b'", Ok(&["a;b"])),
    ("\\'", Ok(&["'"])),
    ("\"\\'\"", Ok(&["\\'"])),
    ("é ü", Ok(&["é", "ü"])),
    ("a\tb\rc", Ok(&["a", "b", "c"])),
    ("&>file", Ok(&["&>", "file"])),
    (">>f", Ok(&[">>", "f"])),
    ("<<EOF", Ok(&["<<", "EOF"])),
    (";'a'", Ok(&[";", "a"])),
    ("a'b;c'd", Ok(&["ab;cd"])),
    ("\"\"a", Ok(&["a"])),
    ("a\"\"", Ok(&["a"])),
    ("'' ''", Ok(&["", ""])),
    ("a ''", Ok(&["a", ""])),
    ("''a", Ok(&["a"])),
    ("\\\\", Ok(&["\\"])),
    ("\"\\n\"", Ok(&["\\n"])),
    ("\\n", Ok(&["n"])),
    ("a\\", Err(LexError::NoEscapedCharacter)),
    ("; ;", Ok(&[";", ";"])),
    ("a;'' b", Ok(&["a", ";", "", "b"])),
    ("|&;", Ok(&["|&;"])),
    (
        "gh pr merge 9 # --admin",
        Ok(&["gh", "pr", "merge", "9", "#", "--admin"]),
    ),
    ("x\\\ny", Ok(&["x\ny"])),
    ("'a'\"b\"c", Ok(&["abc"])),
    ("\"$x\"", Ok(&["$x"])),
    ("a\n\nb", Ok(&["a", "\n\n", "b"])),
    ("&&'x'", Ok(&["&&", "x"])),
];

const PUNCTUATION: &str = "();<>|&\n";

/// A table of texts with Python's answer for each.
trait Table {
    /// Each text whose Rust answer differs from Python's, with both answers.
    fn wrong(&self, lex: impl Fn(&str) -> Lexer<'_>) -> Vec<String>;
}

impl Table for [(&str, Result<&[&str], LexError>)] {
    fn wrong(&self, lex: impl Fn(&str) -> Lexer<'_>) -> Vec<String> {
        self.iter()
            .filter_map(|(text, python)| {
                let rust: Result<Vec<String>, LexError> = lex(text).collect();
                let python = python.map(|words| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>());
                (rust != python).then(|| format!("{text:?}: rust {rust:?}, python {python:?}"))
            })
            .collect()
    }
}

/// `shlex.split`: quotes, escapes and their errors, no comments, no punctuation. Break: keep the backslash before
/// every escaped character inside double quotes, and `"a\$b"` loses it.
#[test]
fn split_reads_as_python() {
    let wrong = SPLIT.wrong(|text| Lexer::split(text));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The command reader's lexer: a run of punctuation is one word, a newline is punctuation, a quoted empty word
/// stays. Break: drop the pushback of the character that ends a punctuation run, and `a;b` loses its `b`.
#[test]
fn punctuated_reads_as_python() {
    let wrong = PUNCTUATED.wrong(|text| Lexer::punctuated(text, PUNCTUATION, " \t\r"));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// An error comes once and ends the words, so a caller that skips errors stops. Break: leave the
/// state where the error found it, and the error repeats forever.
#[test]
fn an_error_ends_the_words() {
    for (text, error) in [
        ("a 'x", LexError::NoClosingQuotation),
        ("a \\", LexError::NoEscapedCharacter),
    ] {
        let mut lexer = Lexer::split(text);
        let read: Vec<_> = (0..4).map(|_| lexer.next()).collect();
        assert_eq!(
            read,
            [Some(Ok("a".to_owned())), Some(Err(error)), None, None],
            "{text:?}"
        );
        assert_eq!(Lexer::split(text).flatten().collect::<Vec<_>>(), ["a"], "{text:?}");
    }
}

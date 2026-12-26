//! Shell words, checked against the answers of Python 3.14's `shlex`.
//!
//! Each table row is an input and that answer: `shlex.split(text)` for `SPLIT`; for `PUNCTUATED`, a
//! `shlex.shlex(text, posix=True, punctuation_chars="();<>|&\n")` with `commenters = ""`, `whitespace = " \t\r"`
//! and `whitespace_split = True`; an error
//! row is the `ValueError` Python raises. Regenerate by running those calls on each input.

use co_shlex::{
    LexError,
    Lexer,
};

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

/// A table of texts with the answer for each.
trait Table {
    /// Each text whose words differ from its answer, with both.
    fn wrong(&self, lex: impl Fn(&str) -> Lexer<'_>) -> Vec<String>;
}

impl Table for [(&str, Result<&[&str], LexError>)] {
    fn wrong(&self, lex: impl Fn(&str) -> Lexer<'_>) -> Vec<String> {
        self.iter()
            .filter_map(|(text, answer)| {
                let read: Result<Vec<String>, LexError> = lex(text).collect();
                let answer = answer.map(|words| {
                    words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>()
                });
                (read != answer)
                    .then(|| format!("{text:?}: read {read:?}, not {answer:?}"))
            })
            .collect()
    }
}

/// `shlex.split`: quotes, escapes and their errors, no comments, no punctuation. Break: keep the backslash before
/// every escaped character inside double quotes, and `"a\$b"` loses it.
#[test]
fn split_reads_quotes_and_escapes() {
    let wrong = SPLIT.wrong(|text| Lexer::split(text));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Go's `google/shlex`: a comment from a `#` where a word may begin, and no backslash left in double quotes. Break: read
/// it as `split` does.
#[test]
fn commented_reads_as_go_does() {
    for (text, words) in [
        ("a b # c d", &["a", "b"][..]),
        ("a # b\nc", &["a", "c"]),
        ("a#b '#c' \\#d", &["a#b", "#c", "#d"]),
        (r#""a\$b" '\c'"#, &["a$b", r"\c"]),
        ("#", &[]),
    ] {
        let read: Result<Vec<String>, LexError> = Lexer::commented(text).collect();
        assert_eq!(read.expect("words"), words, "{text:?}");
    }
}

/// The command reader's lexer: a run of punctuation is one word, a newline is punctuation, a quoted empty word
/// stays. Break: drop the pushback of the character that ends a punctuation run, and `a;b` loses its `b`.
#[test]
fn punctuation_is_a_word_of_its_own() {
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
        assert_eq!(
            Lexer::split(text).flatten().collect::<Vec<_>>(),
            ["a"],
            "{text:?}"
        );
    }
}

//! A pattern whose searches share one scratch store answers as the regex library does.

use std::thread;

use co_core::Pattern;
use regex::Regex;

const PATTERNS: [&str; 5] = [
    r"[\w.+%-]+(?:[@＠]|%40)(?:[\w-]+\.)+\p{L}{2,}",
    r"(?i)(?:^|\W)key-[a-z]+",
    r"\bkey-(?P<mixed>\w+)",
    r"a*",
    r"^$",
];
const TEXTS: [&str; 6] = [
    "",
    "nothing here",
    "write to ann@mail.example, or to bob@mail.example",
    "KEY-abc and key-a1",
    "… key-ab key-a1é aaa",
    "ключ key-я1",
];

/// Breaks: `first` ending at the first match, or `is_match` looking at the text's start alone.
#[test]
fn a_shared_pattern_finds_what_the_regex_library_finds() {
    let counts = |held: &str| held.contains('1');
    for written in PATTERNS {
        let (shared, regex) = (
            Pattern::new(written).expect("a pattern"),
            Regex::new(written).expect("a pattern"),
        );
        for text in TEXTS {
            let mut all = regex.captures_iter(text);
            let first = all.find(|found| found.name("mixed").is_none_or(|held| counts(held.as_str())));
            let first = first.and_then(|found| found.get(0)).map(|found| found.as_str());
            assert_eq!(shared.is_match(text), regex.is_match(text), "{written} in {text:?}");
            assert_eq!(shared.first(text, "mixed", counts), first, "{written} in {text:?}");
        }
    }
}

/// Break: `try_lock` in place of `lock`, which refuses a search beside another.
#[test]
fn threads_that_ask_at_once_each_get_their_own_answer() {
    let shared = Pattern::new(r"(?i)\bkey-(?P<mixed>\w+)").expect("a pattern");
    thread::scope(|scope| {
        for of in 0..16 {
            let shared = &shared;
            scope.spawn(move || {
                let key = format!("Key-{of}");
                let text = format!("a word, then {key}");
                for _ in 0..200 {
                    assert_eq!(shared.first(&text, "mixed", |_| true), Some(key.as_str()));
                    assert!(!shared.is_match("a word alone"));
                }
            });
        }
    });
}

/// Break: the library's own words left out of the error.
#[test]
fn a_pattern_that_is_none_is_refused_in_the_regex_library_s_words() {
    for written in [r"(open", r"\w{9999}{9999}"] {
        #[expect(clippy::invalid_regex, reason = "the refusal is what the test asks for")]
        let of_regex = Regex::new(written).expect_err("no pattern").to_string();
        assert_eq!(Pattern::new(written).expect_err("no pattern").to_string(), of_regex);
    }
}

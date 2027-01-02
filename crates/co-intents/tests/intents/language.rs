//! A check's text, and what is wrong with one.

use super::run;
use co_intents::Check;

/// What is said of a text that holds no checks.
fn misread(text: &str) -> String {
    match Check::read(text) {
        Ok(checks) => panic!("{} checks", checks.len()),
        Err(why) => why.to_string(),
    }
}

#[test]
fn a_text_holds_several_checks_and_remarks() {
    let text = "# of the store\n\
                check one # first\nfind call of Store::write\nmust after call of checked\n\n\
                check two\nfind make of Record\nwhere not in act\nmust not in act\n";
    assert_eq!(Check::read(text).map(|checks| checks.len()), Ok(2));
}

#[test]
fn a_wrong_word_is_named_with_its_place() {
    assert_eq!(
        misread("check it\nfind call of a\nmust arg path by call of b"),
        "line 3, column 15: `from` is expected, not `by`"
    );
    assert_eq!(
        misread("check it\nfind calls of a"),
        "line 2, column 6: `call of`, `make of`, `way out of` or `match on` is expected, not \
         `calls`"
    );
    assert_eq!(
        misread("check it\nfind call of a\nmust in b in c"),
        "line 3, column 11: the end of the line or `or` is expected, not `in`"
    );
}

#[test]
fn a_line_that_ends_too_early_is_named() {
    assert_eq!(
        misread("check it\nfind call of"),
        "line 2, column 13: a name such as `Store::write` is expected, not the end of the line"
    );
}

#[test]
fn a_check_without_its_lines_is_refused() {
    assert_eq!(
        misread("find call of a"),
        "line 1, column 1: a check begins with a line `check` and its name"
    );
    assert_eq!(
        misread("check it\nmust in a"),
        "line 1, column 1: the check has no line `find`: which places is it about?"
    );
    assert_eq!(
        misread("check it\nfind call of a"),
        "line 1, column 1: the check has no line `must`: what has to hold there?"
    );
}

#[test]
fn not_after_is_refused() {
    assert_eq!(
        misread("check it\nfind call of a\nmust in b or not after call of c"),
        "line 3, column 14: `not after` is not asked: `not maybe after call of` holds where \
         it ran on no way"
    );
}

/// Asked of a call it could only be answered with a no that means nothing.
#[test]
fn what_a_place_does_not_have_is_not_asked() {
    assert_eq!(
        misread("check it\nfind call of a\nmust not by ?"),
        "line 3, column 6: `by ?` is asked of `way out of` alone"
    );
    assert_eq!(
        misread("check it\nfind match on a\nmust in b or arg c from call of d"),
        "line 3, column 6: `arg` is asked of `call of` and `make of` alone"
    );
}

/// What is said of a check that names what the code has not.
fn refused(text: &str) -> String {
    match run(text) {
        Ok(answer) => panic!("it answers: {answer}"),
        Err(why) => why.to_string(),
    }
}

#[test]
fn a_name_that_the_code_has_not_is_refused() {
    assert_eq!(
        refused("check it\nfind call of Store::wrote\nmust after call of checked"),
        "line 2, column 14: no function is called `Store::wrote`"
    );
    assert_eq!(
        refused("check it\nfind call of Store::write\nmust after call of chekced"),
        "line 3, column 20: no function is called `chekced`"
    );
    assert_eq!(
        refused(
            "check it\nfind call of Store::write\nmust arg file from call of checked"
        ),
        "line 3, column 10: no argument is called `file`: there are path, self"
    );
}

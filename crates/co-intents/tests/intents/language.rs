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
        "line 3, column 15: `from`, `is`, `compared`, `less than`, `at most`, `more than` or `at least` is expected, not `by`"
    );
    assert_eq!(
        misread("check it\nfind calls of a"),
        "line 2, column 6: `call of`, `make of`, `set of`, `read of`, a group, `way out of`, `match on`, `crash` or `fn` is \
         expected, not `calls`; did you mean `call`?"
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
        misread("check it\nmust in b"),
        "line 1, column 1: the check has no line `find`: which places is it about?"
    );
}

/// Asked of a call it could only be answered with a no that means nothing.
#[test]
fn what_a_place_does_not_have_is_not_asked() {
    assert_eq!(
        misread("check it\nfind call of a\nmust not an error"),
        "line 3, column 6: `an error` is asked of `way out of` alone"
    );
    assert_eq!(
        misread("check it\nfind match on a\nmust in b or arg c from call of d"),
        "line 3, column 14: `arg` is asked of `call of`, `make of`, `set of` and `crash` alone"
    );
}

/// Breaks: ask what a change touched of a place that is meant already, or where no change is asked about.
#[test]
fn what_changed_chooses_places_of_a_change() {
    assert_eq!(
        misread("check it\nfind call of a\nmust in b or changed"),
        "line 3, column 14: `changed` stands behind `where` alone"
    );
    let said = refused("check it\nfind call of Store::write\nwhere changed");
    assert!(said.contains("`co check --since <commit>`"), "{said}");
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
        "line 2, column 14: no function is called `Store::wrote`; near are cases::Store::write"
    );
    assert_eq!(
        refused("check it\nfind call of Store::write\nmust after call of chekced"),
        "line 3, column 20: no function is called `chekced`; near are cases::checked"
    );
    assert_eq!(
        refused(
            "check it\nfind call of Store::write\nmust arg file from call of checked"
        ),
        "line 3, column 10: no argument is called `file`: there are path, self"
    );
}

/// A case without a name would be met nowhere.
#[test]
fn a_case_without_a_name_is_refused() {
    let gave = |case: &str| {
        format!("check it\nfind call of a\nmust after call of b gave {case}")
    };
    for case in ["()", "Ok((", "Ok(true", "Ok)", "(Ok)", "Ok(true)x"] {
        assert_eq!(
            misread(&gave(case)),
            format!(
                "line 3, column 27: a case such as `Ok` or `Ok(true)` is expected, not `{case}`"
            )
        );
    }
    for case in ["Ok", "Ok(true)", "Ok(())", "Ok(Some(()))"] {
        assert!(Check::read(&gave(case)).is_ok(), "{case}");
    }
}

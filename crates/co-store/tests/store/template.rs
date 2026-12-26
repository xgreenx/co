//! A template's names filled in, strictly or as far as the values go.

use co_store::{
    Template,
    TemplateError,
};

#[test]
fn safe_substitute_keeps_what_it_cannot_fill() {
    let text = Template("$a ${b} $$ $c $1 $( ${d");
    assert_eq!(
        text.safe_substitute(&[("a", "1"), ("b", "2")]),
        "1 2 $ $c $1 $( ${d"
    );
}

#[test]
fn substitute_fills_every_name() {
    let filled = Template("$a-${b}$$").substitute(&[("a", "1"), ("b", "2")]);
    assert_eq!(filled, Ok("1-2$".to_owned()));
}

#[test]
fn substitute_refuses_a_name_without_a_value() {
    let refused = Template("$a $c").substitute(&[("a", "1")]);
    assert_eq!(refused, Err(TemplateError::Missing("c".to_owned())));
}

#[test]
fn substitute_refuses_a_dollar_that_opens_no_name_where_it_stands() {
    let refused = Template("$a\nx $(date)").substitute(&[("a", "1")]);
    assert_eq!(refused, Err(TemplateError::Invalid { line: 2, col: 3 }));
}

/// A template holds a name at `$name` or `${name}`, never inside a longer name, after `$$` or in a broken brace.
#[test]
fn a_template_holds_a_name_only_at_its_place() {
    assert!(Template("- **Goal**: $goal").holds("goal"));
    assert!(Template("${goal}s").holds("goal"));
    for text in ["$goals", "$$goal", "goal", "${ goal}"] {
        assert!(!Template(text).holds("goal"), "{text}");
    }
}

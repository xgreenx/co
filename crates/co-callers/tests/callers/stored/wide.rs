//! Stored types with many fields, compared with the ones before them.

use super::TYPES;
use co_callers::{
    Find,
    Index,
};
use std::collections::BTreeSet;

/// A field `name` that reads `next` too and may be left out.
fn field(name: &str, of: &str) -> String {
    format!(
        r#"{{"name":{{"writes":"{name}","reads":["{name}","next"]}},"kind":null,"line":1,"required":false,"flat":null,"of":{of},"may_go":false}}"#
    )
}

fn stored(path: &str, fields: &[String]) -> String {
    told_by(path, "", (fields, &[]))
}

/// A type with `fields` and `kinds`, which are told apart by what `told` says.
fn told_by(path: &str, told: &str, (fields, kinds): (&[String], &[String])) -> String {
    let (fields, kinds) = (fields.join(","), kinds.join(","));
    format!(
        r#"{{"file":"{TYPES}","line":1,"path":"a::{path}","strict":false,"takes_any_kind":false,"told_by":[{told}],"fields":[{fields}],"kinds":[{kinds}],"reads_as":null,"writes_as":null,"is_half":false}}"#
    )
}

/// A value of `path` made with `given`, or none.
fn maybe(path: &str, given: &str) -> String {
    format!(r#"{{"Maybe":{{"Own":{{"path":"a::{path}","of":[{given}]}}}}}}"#)
}

fn index(commit: &str, stored: &[String]) -> Index {
    let commit = commit.repeat(40);
    let stored = stored.join(",");
    let text = format!(
        r#"{{"commit":"{commit}","items":[],"files":["{TYPES}"],"lints":{{"finds":[],"stored":[{stored}],"copies":[],"uncalled":[]}}}}"#
    );
    Index::read(text.as_bytes()).expect("an index")
}

/// What is asked where a field of `Top` that held a `Tree` holds a `Wide` with `fields`, each type made with `given`.
fn asked(given: &str, fields: &[String]) -> Vec<Find> {
    let tree = stored("Tree", &[field("next", &maybe("Tree", given))]);
    let top = |of: &str| stored("Top", &[field("held", &maybe(of, given))]);
    let before = index("1", &[tree.clone(), top("Tree")]);
    let after = index("2", &[tree, top("Wide"), stored("Wide", fields)]);
    after
        .brings(&before, &BTreeSet::from([TYPES]))
        .expect("the index has both")
}

#[test]
fn a_type_with_many_fields_that_hold_it_reads_the_one_before() {
    let fields = (0..100).map(|n| field(&format!("f{n}"), &maybe("Wide", "")));
    let asked = asked("", &fields.collect::<Vec<_>>());
    assert_eq!(asked, [], "{asked:?}");
}

#[test]
fn a_type_that_grows_in_each_of_its_fields_is_asked_about() {
    let fields = (1..=6).map(|n| {
        let given = vec![r#"{"Given":0}"#; n].join(",");
        let grown = maybe("Wide", &format!(r#"{{"Row":[{given}]}}"#));
        field(&format!("f{n}"), &grown)
    });
    let asked = asked(r#""Text""#, &fields.collect::<Vec<_>>());
    assert_eq!(asked.len(), 1, "{asked:?}");
}

/// Break: compare a type with each of the kinds without a limit; or pass a change whose comparison went over it.
#[test]
fn a_type_with_many_fields_that_is_one_of_many_kinds_now_is_asked_about() {
    let had = |name: &str| {
        format!(
            r#"{{"name":{{"writes":"{name}","reads":["{name}"]}},"kind":null,"line":1,"required":true,"flat":null,"of":"Text","may_go":false}}"#
        )
    };
    let fields: Vec<_> = (0..1000).map(|n| had(&format!("f{n}"))).collect();
    let before = index("1", &[stored("Top", &fields)]);
    // The last kind alone reads it.
    let asked = |many: usize| {
        let of_kind = |n: usize| {
            let name = if n + 1 == many { "f0" } else { "new" };
            had(name).replace(r#""kind":null"#, &format!(r#""kind":"k{n}""#))
        };
        let kind = |n| format!(r#"{{"writes":"k{n}","reads":["k{n}"]}}"#);
        let fields: Vec<_> = (0..many).map(of_kind).collect();
        let kinds: Vec<_> = (0..many).map(kind).collect();
        let after = index("2", &[told_by("Top", r#""untagged""#, (&fields, &kinds))]);
        let asked = after.brings(&before, &BTreeSet::from([TYPES]));
        asked.expect("the index has both").len()
    };
    assert_eq!([10, 100].map(asked), [0, 1]);
}

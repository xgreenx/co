//! `StoreJson`: the layout of the company's stores, in ASCII alone and with every character as itself.

use std::collections::BTreeMap;

use co_core::{Lenient, Object, StoreJson};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct Sample {
    text: &'static str,
    ints: [i64; 2],
    nested: Vec<Nested>,
    counts: BTreeMap<&'static str, u32>,
}

#[derive(Serialize)]
struct Nested {
    name: Option<&'static str>,
}

/// A space follows each comma and colon, and `ascii` alone escapes what stands past `~`, a surrogate pair past the
/// basic plane. Break: escape by the character, not by its UTF-16 units.
#[test]
fn a_store_s_line_has_a_space_after_each_comma_and_colon() {
    let sample = Sample {
        text: "tab\t \"q\" é \u{2028} 🙂 \u{7f}",
        ints: [0, -7],
        nested: vec![Nested { name: Some("a") }, Nested { name: None }],
        counts: BTreeMap::from([("a", 1), ("b", 2)]),
    };
    let rest = r#""ints": [0, -7], "nested": [{"name": "a"}, {"name": null}], "counts": {"a": 1, "b": 2}}"#;
    assert_eq!(
        StoreJson { ascii: true }.write(&sample).expect("it writes"),
        format!(r#"{{"text": "tab\t \"q\" \u00e9 \u2028 \ud83d\ude42 \u007f", {rest}"#)
    );
    assert_eq!(
        StoreJson { ascii: false }.write(&sample).expect("it writes"),
        format!("{{\"text\": \"tab\\t \\\"q\\\" é \u{2028} 🙂 \u{7f}\", {rest}")
    );
}

#[derive(Debug, PartialEq, Deserialize)]
struct Said {
    text: String,
}

/// A lone surrogate escape, which JavaScript writes for a text cut inside a pair, reads as U+FFFD, since a
/// Rust string cannot hold it.
#[test]
fn a_lone_surrogate_a_cut_text_leaves_is_read() {
    assert_eq!(
        StoreJson::read::<Said>(br#"{"text": "lone \ud83d surrogate"}"#).expect("it reads"),
        Said {
            text: "lone \u{fffd} surrogate".to_owned()
        }
    );
}

/// A surrogate pair reads as its one character, and a low surrogate with no high one before it is lone too.
#[test]
fn a_surrogate_pair_reads_whole_and_a_stray_low_one_is_lone() {
    assert_eq!(
        StoreJson::read::<Said>(br#"{"text": "\ud83d\ude00 \ude00"}"#).expect("it reads"),
        Said {
            text: "\u{1f600} \u{fffd}".to_owned()
        }
    );
}

/// A high surrogate followed by another high one is lone; the second, with its low one, is a pair.
#[test]
fn a_high_surrogate_before_another_is_lone() {
    assert_eq!(
        StoreJson::read::<Said>(br#"{"text": "\ud83d\ud83d\ude00"}"#).expect("it reads"),
        Said {
            text: "\u{fffd}\u{1f600}".to_owned()
        }
    );
}

/// A line that is no JSON is refused as a syntax error, whatever surrogates it holds.
#[test]
fn a_line_that_is_no_json_is_refused() {
    let refused = StoreJson::read::<Said>(br#"{"text": "\ud83d"#).expect_err("it is cut");
    assert!(refused.is_eof() || refused.is_syntax(), "{refused}");
}

#[derive(Debug, Deserialize)]
struct Fields {
    #[serde(default)]
    count: Lenient<u32>,
}

/// A field of the expected shape is read; one missing, null or of another shape reads as absent, and the line still
/// reads.
#[test]
fn a_field_of_another_shape_reads_as_absent() {
    let read = |line: &[u8]| {
        StoreJson::read::<Fields>(line)
            .expect("the line reads")
            .count
            .into_option()
    };
    assert_eq!(
        (
            read(br#"{"count": 3}"#),
            read(br#"{}"#),
            read(br#"{"count": null}"#),
            read(br#"{"count": "three"}"#),
            read(br#"{"count": [3]}"#)
        ),
        (Some(3), None, None, None, None)
    );
}

#[derive(Debug, PartialEq, Deserialize)]
struct Pair {
    a: u32,
    b: u32,
}

/// An object is read only from a JSON object: a list a plain struct would take is refused.
#[test]
fn a_list_is_no_object() {
    assert_eq!(
        StoreJson::read::<Object<Pair>>(br#"{"a": 1, "b": 2}"#)
            .expect("an object reads")
            .0,
        Pair { a: 1, b: 2 }
    );
    assert!(
        StoreJson::read::<Pair>(b"[1, 2]").is_ok(),
        "serde reads a list into a struct"
    );
    assert!(StoreJson::read::<Object<Pair>>(b"[1, 2]").is_err());
}

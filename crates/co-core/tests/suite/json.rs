//! `StoreJson`: the layout of the company's stores, in ASCII alone and with every character as itself.

use std::collections::BTreeMap;

use co_core::{
    Lenient,
    Object,
    StoreJson,
};
use serde::{
    Deserialize,
    Serialize,
};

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
        StoreJson { ascii: false }
            .write(&sample)
            .expect("it writes"),
        format!("{{\"text\": \"tab\\t \\\"q\\\" é \u{2028} 🙂 \u{7f}\", {rest}")
    );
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
        serde_json::from_slice::<Fields>(line)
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
        serde_json::from_slice::<Object<Pair>>(br#"{"a": 1, "b": 2}"#)
            .expect("an object reads")
            .0,
        Pair { a: 1, b: 2 }
    );
    assert!(
        serde_json::from_slice::<Pair>(b"[1, 2]").is_ok(),
        "serde reads a list into a struct"
    );
    assert!(serde_json::from_slice::<Object<Pair>>(b"[1, 2]").is_err());
}

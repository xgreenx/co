//! `PythonJson`: the layout of Python's `json.dumps`, with and without `ensure_ascii`.
//!
//! `fixtures/json/python-written.jsonl` holds each sample as `json.dumps(sample)`, then as
//! `json.dumps(sample, ensure_ascii=False)`, written by Python 3.14.

use std::collections::BTreeMap;

use co_core::{Lenient, Object, PythonJson, json_lines};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
struct Sample {
    text: String,
    floats: Vec<f64>,
    ints: Vec<i64>,
    flag: bool,
    none: Option<String>,
    nested: Vec<Nested>,
    counts: BTreeMap<String, u32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Nested {
    name: String,
    count: u32,
}

/// Each sample comes back as Python wrote it: separators, float `repr`, escapes, and with `ensure_ascii` every
/// character past `~` as `\uXXXX`, a surrogate pair past the basic plane.
#[test]
fn each_sample_comes_back_as_python_wrote_it() {
    let lines = json_lines(include_str!("../fixtures/json/python-written.jsonl"));
    assert_eq!(lines.len(), 4);
    for pair in lines.chunks(2) {
        let [ascii, raw] = pair else {
            panic!("a sample is two lines")
        };
        let sample: Sample = serde_json::from_str(ascii).expect("a sample");
        assert_eq!(PythonJson { ascii: true }.write(&sample).expect("it writes"), *ascii);
        assert_eq!(PythonJson { ascii: false }.write(&sample).expect("it writes"), *raw);
    }
}

#[derive(Debug, PartialEq, Deserialize)]
struct Said {
    text: String,
}

/// A lone surrogate escape, which JavaScript writes for a text cut inside a pair, reads as U+FFFD: Python's
/// `json.loads` keeps it, and a Rust string cannot.
#[test]
fn a_lone_surrogate_a_cut_text_leaves_is_read() {
    assert_eq!(
        PythonJson::loads::<Said>(br#"{"text": "lone \ud83d surrogate"}"#).expect("it reads"),
        Said {
            text: "lone \u{fffd} surrogate".to_owned()
        }
    );
}

/// A surrogate pair reads as its one character, and a low surrogate with no high one before it is lone too.
#[test]
fn a_surrogate_pair_reads_whole_and_a_stray_low_one_is_lone() {
    assert_eq!(
        PythonJson::loads::<Said>(br#"{"text": "\ud83d\ude00 \ude00"}"#).expect("it reads"),
        Said {
            text: "\u{1f600} \u{fffd}".to_owned()
        }
    );
}

/// A high surrogate followed by another high one is lone; the second, with its low one, is a pair.
#[test]
fn a_high_surrogate_before_another_is_lone() {
    assert_eq!(
        PythonJson::loads::<Said>(br#"{"text": "\ud83d\ud83d\ude00"}"#).expect("it reads"),
        Said {
            text: "\u{fffd}\u{1f600}".to_owned()
        }
    );
}

/// A line that is no JSON is refused as a syntax error, whatever surrogates it holds.
#[test]
fn a_line_that_is_no_json_is_refused() {
    let refused = PythonJson::loads::<Said>(br#"{"text": "\ud83d"#).expect_err("it is cut");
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
        PythonJson::loads::<Fields>(line)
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
        PythonJson::loads::<Object<Pair>>(br#"{"a": 1, "b": 2}"#)
            .expect("an object reads")
            .0,
        Pair { a: 1, b: 2 }
    );
    assert!(
        PythonJson::loads::<Pair>(b"[1, 2]").is_ok(),
        "serde reads a list into a struct"
    );
    assert!(PythonJson::loads::<Object<Pair>>(b"[1, 2]").is_err());
}

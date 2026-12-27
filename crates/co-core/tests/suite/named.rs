//! Enums whose variants serde names: each is shown and read by those names.

use std::fmt::{
    Debug,
    Display,
};

use co_core::{
    Decision,
    Effort,
    Fix,
    GateName,
    Orbit,
    Presence,
    RouteName,
    Trigger,
    named,
};
use serde::{
    Deserialize,
    Serialize,
};

/// Each of `words` is what its variant is written, shown and read by.
fn go_by<T>(words: &[(T, &str)])
where
    T: Debug + Display + PartialEq + Serialize + for<'text> Deserialize<'text>,
{
    for (variant, word) in words {
        assert_eq!(
            serde_json::to_string(variant).expect("it writes"),
            format!("{word:?}")
        );
        assert_eq!(variant.to_string(), *word);
        assert_eq!(named::<T>(word).as_ref(), Some(variant));
        assert_eq!(named::<T>(&word.to_uppercase()), None);
    }
}

/// Stored files, settings and command lines hold these words. Break: rename a variant without `#[serde(rename)]`, or
/// give serde another case.
#[test]
fn a_variant_is_written_shown_and_read_by_one_word() {
    go_by(&[
        (Orbit::Now, "now"),
        (Orbit::Next, "next"),
        (Orbit::Later, "later"),
    ]);
    go_by(&[
        (Decision::Approve, "approve"),
        (Decision::Changes, "changes"),
    ]);
    go_by(&[
        (Trigger::Realistic, "realistic"),
        (Trigger::Crafted, "crafted"),
    ]);
    go_by(&[(Fix::Small, "small"), (Fix::Costly, "costly")]);
    go_by(&[
        (RouteName::Direct, "direct"),
        (RouteName::Discovery, "discovery"),
    ]);
    go_by(&[
        (GateName::Ready, "ready"),
        (GateName::Merge, "merge"),
        (GateName::Release, "release"),
        (GateName::Push, "push"),
    ]);
    go_by(&[
        (Effort::Low, "low"),
        (Effort::Medium, "medium"),
        (Effort::High, "high"),
        (Effort::Xhigh, "xhigh"),
        (Effort::Max, "max"),
    ]);
    go_by(&[
        (Presence::Working, "working"),
        (Presence::Idle, "idle"),
        (Presence::Stuck, "stuck"),
        (Presence::Headless, "headless"),
        (Presence::Down, "down"),
        (Presence::Off, "off"),
    ]);
}

/// Break: write the word past the width that a table asks for.
#[test]
fn a_word_fills_the_width_of_its_column() {
    assert_eq!(
        format!("{:<5}|{:>5}", Orbit::Now, Orbit::Next),
        "now  | next"
    );
}

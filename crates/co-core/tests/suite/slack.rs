//! `slack.toml`: who may do what where, and the settings that are refused.

use std::path::Path;
use std::time::Duration;

use co_core::{SlackLevel, SlackPerson, SlackPlace, SlackRevision, SlackRight, SlackSettings, SlackStanding};

const SETTINGS: &str = r#"
[default]
company = "read"
outside = "none"

[[workspace]]
id = "T0EXAMPLE"

[[group]]
name = "leads"
may = "write"
people = ["T0EXAMPLE/U0ADA", "T0EXAMPLE/U0BEN"]

[[person]]
id = "T0EXAMPLE/U0BEN"
may = "read"

[[person]]
id = "T0EXAMPLE/U0CLEO"
may = "none"

[[source]]
repository = "example/site"
paths = ["docs", "src/shop"]
at = "live"
level = "company"

[limits]
person_an_hour = 10
day = 60
kept_for_writers = 20
at_once = 3
dollars_an_answer = 0.05
answer_within = "3m"

[answers]
model = "a-model"
"#;

fn person(id: &str) -> SlackPerson {
    id.parse().expect("a person's id")
}

fn channel(id: &str) -> SlackPlace {
    SlackPlace::Channel(id.parse().expect("a channel's id"))
}

/// The settings with `lines` after them.
fn with(lines: &str) -> SlackSettings {
    format!("{SETTINGS}{lines}").parse().expect("the settings read")
}

/// Why the settings with `written` in the place of `sample` are refused.
fn refused(sample: &str, written: &str) -> String {
    assert_eq!(SETTINGS.matches(sample).count(), 1, "{sample}");
    let read = SETTINGS.replace(sample, written).parse::<SlackSettings>();
    read.expect_err("refused").message().to_owned()
}

#[test]
fn a_person_s_own_line_goes_before_their_group_s_and_that_before_the_default() {
    let settings = with("");
    let room = channel("T0EXAMPLE/C0SHOP");
    for (id, right) in [
        ("T0EXAMPLE/U0ADA", SlackRight::Write),
        ("T0EXAMPLE/U0BEN", SlackRight::Read),
        ("T0EXAMPLE/U0CLEO", SlackRight::None),
        ("T0EXAMPLE/U0DAN", SlackRight::Read),
    ] {
        assert_eq!(settings.right(&person(id), SlackStanding::Member, &room), right, "{id}");
        assert_eq!(
            settings.right(&person(id), SlackStanding::Member, &SlackPlace::Direct),
            right,
            "{id}"
        );
    }
}

#[test]
fn an_outsider_may_nothing_whatever_their_line_says() {
    let settings = with("");
    assert_eq!(
        settings.right(&person("T0EXAMPLE/U0ADA"), SlackStanding::Outside, &SlackPlace::Direct),
        SlackRight::None,
    );
    // The same user id in a workspace no line names is somebody else.
    assert_eq!(
        settings.right(&person("T0OTHER/U0ADA"), SlackStanding::Member, &SlackPlace::Direct),
        SlackRight::None,
    );
}

#[test]
fn a_channel_only_lowers_a_right_and_a_list_of_channels_closes_the_others() {
    let settings = with(
        r#"
[[channel]]
id = "T0EXAMPLE/C0SHOP"
may = "read"

[[channel]]
id = "T0EXAMPLE/C0LEADS"
may = "write"
"#,
    );
    let right = |id, place: &SlackPlace| settings.right(&person(id), SlackStanding::Member, place);
    let (ada, dan) = ("T0EXAMPLE/U0ADA", "T0EXAMPLE/U0DAN");
    assert_eq!(right(ada, &channel("T0EXAMPLE/C0SHOP")), SlackRight::Read);
    assert_eq!(right(ada, &channel("T0EXAMPLE/C0LEADS")), SlackRight::Write);
    assert_eq!(right(dan, &channel("T0EXAMPLE/C0LEADS")), SlackRight::Read);
    assert_eq!(right(ada, &channel("T0EXAMPLE/C0YARD")), SlackRight::None);
    assert_eq!(right(ada, &SlackPlace::Direct), SlackRight::Write);
}

#[test]
fn everybody_can_never_be_given_the_right_to_give_tasks() {
    assert!(refused("company = \"read\"", "company = \"write\"").contains("unknown variant `write`"));
    assert!(refused("outside = \"none\"", "outside = \"write\"").contains("unknown variant `write`"));
}

#[test]
fn a_source_opens_the_paths_it_names_and_no_way_out_of_them() {
    let source = &with("").sources[0];
    assert_eq!(
        (source.at, source.level, source.requests),
        (SlackRevision::Live, SlackLevel::Company, false)
    );
    for (path, open) in [
        ("docs/linking.md", true),
        ("src/shop/till.rs", true),
        ("src/shopkeeper.rs", false),
        ("src", false),
        ("docs/../secret.md", false),
        ("/docs/linking.md", false),
        ("", false),
    ] {
        assert_eq!(source.holds(Path::new(path)), open, "{path}");
    }
    let whole: SlackSettings = SETTINGS
        .replace(r#"["docs", "src/shop"]"#, r#"["."]"#)
        .parse()
        .expect("they read");
    assert!(whole.sources[0].holds(Path::new("src/shopkeeper.rs")));
}

#[test]
fn an_answer_s_time_is_written_as_people_write_it() {
    assert_eq!(with("").limits.answer_within, Duration::from_secs(180));
}

#[test]
fn settings_nobody_can_go_by_are_refused_with_the_line_to_mend() {
    let group = "\"T0EXAMPLE/U0ADA\", \"T0EXAMPLE/U0BEN\"";
    for (sample, written, why) in [
        (
            group,
            "\"T0OTHER/U0ADA\"",
            "T0OTHER/U0ADA is of no [[workspace]] listed",
        ),
        (group, "\"U0ADA\"", "\"U0ADA\" is no person in Slack"),
        (
            group,
            "\"T0EXAMPLE/C0ADA\"",
            "\"T0EXAMPLE/C0ADA\" is no person in Slack",
        ),
        (
            group,
            "\"T0EXAMPLE/U0ADA\", \"T0EXAMPLE/U0ADA\"",
            "stands in the group \"leads\" and in one before it",
        ),
        (
            "id = \"T0EXAMPLE/U0CLEO\"",
            "id = \"T0EXAMPLE/U0BEN\"",
            "T0EXAMPLE/U0BEN has two lines",
        ),
        (
            "paths = [\"docs\", \"src/shop\"]",
            "paths = []",
            "the source example/site opens no path",
        ),
        (
            "\"src/shop\"",
            "\"../shop\"",
            "\"../shop\" of the source example/site is no path in it",
        ),
        (
            "\"src/shop\"",
            "\"/shop\"",
            "\"/shop\" of the source example/site is no path in it",
        ),
        (
            "kept_for_writers = 20",
            "kept_for_writers = 61",
            "kept_for_writers is more than day",
        ),
        (
            "dollars_an_answer = 0.05",
            "dollars_an_answer = 0.0",
            "dollars_an_answer is no price",
        ),
        (
            "dollars_an_answer = 0.05",
            "dollars_an_answer = nan",
            "dollars_an_answer is no price",
        ),
        (
            "answer_within = \"3m\"",
            "answer_within = \"0s\"",
            "answer_within is no time",
        ),
        ("model = \"a-model\"", "model = \" \"", "model is empty"),
        ("day = 60", "day = 60\nweek = 9", "unknown field `week`"),
    ] {
        let said = refused(sample, written);
        assert!(said.contains(why), "{written}: {said}");
    }
    let twice = "\n[[channel]]\nid = \"T0EXAMPLE/C0SHOP\"\nmay = \"read\"\n".repeat(2);
    let read = format!("{SETTINGS}{twice}").parse::<SlackSettings>();
    assert!(
        read.expect_err("refused")
            .message()
            .contains("T0EXAMPLE/C0SHOP has two lines")
    );
}

//! `slack.toml`: who may do what where, and the settings that are refused.

use std::{
    path::Path,
    time::Duration,
};

use co_core::{
    ChatMessage,
    SlackConversation,
    SlackPerson,
};
use co_reader::{
    SlackLevel,
    SlackOpen,
    SlackRevision,
};
use co_slack::{
    SlackChannel,
    SlackGrant,
    SlackLink,
    SlackPlace,
    SlackRight,
    SlackSettings,
    SlackStanding,
    Threaded,
};

const SETTINGS: &str = r#"
[default]
company = "read"
outside = "none"
channels = "write"

[[workspace]]
id = "T0EXAMPLE"

[[group]]
name = "leads"
may = "write"
people = [{ id = "T0EXAMPLE/U0ADA", name = "Ada" }, { id = "T0EXAMPLE/U0BEN", name = "Ben" }]

[[person]]
id = "T0EXAMPLE/U0BEN"
may = "read"

[[person]]
id = "T0EXAMPLE/U0CLEO"
may = "none"

[[source]]
repository = "example/site"
at = { live = { site = "https://example.com" } }
open = [{ paths = ["docs", "src/shop"], level = "company" }]

[limits]
person_an_hour = 10
day = 60
kept_for_writers = 20
tasks_a_day = 20
task_characters = 4000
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
    format!("{SETTINGS}{lines}")
        .parse()
        .expect("the settings read")
}

/// Why the settings with `written` in the place of `sample` are refused.
fn refused(sample: &str, written: &str) -> String {
    assert_eq!(SETTINGS.matches(sample).count(), 1, "{sample}");
    let read = SETTINGS.replace(sample, written).parse::<SlackSettings>();
    read.expect_err("refused").message().to_owned()
}

/// Somebody who asks in a channel, and somebody who gives tasks there.
const ASKS: SlackRight = SlackRight::May(SlackGrant {
    level: SlackLevel::Company,
    tasks: false,
});
const GIVES: SlackRight = SlackRight::May(SlackGrant {
    level: SlackLevel::Company,
    tasks: true,
});
/// Somebody who gives tasks, in a message to the application alone.
const ALONE: SlackRight = SlackRight::May(SlackGrant {
    level: SlackLevel::Work,
    tasks: true,
});

#[test]
fn a_person_s_own_line_goes_before_their_group_s_and_that_before_the_default() {
    let settings = with("");
    let room = channel("T0EXAMPLE/C0SHOP");
    for (id, grant) in [
        ("T0EXAMPLE/U0ADA", GIVES),
        ("T0EXAMPLE/U0BEN", ASKS),
        ("T0EXAMPLE/U0CLEO", SlackRight::Nothing),
        ("T0EXAMPLE/U0DAN", ASKS),
    ] {
        assert_eq!(
            settings.grant(&person(id), SlackStanding::Member, &room),
            grant,
            "{id}"
        );
    }
}

#[test]
fn only_who_gives_tasks_is_answered_in_a_direct_message_and_who_may_ask_is_sent_to_a_channel()
 {
    let settings = with("");
    let alone =
        |id| settings.grant(&person(id), SlackStanding::Member, &SlackPlace::Direct);
    assert_eq!(alone("T0EXAMPLE/U0ADA"), ALONE);
    for id in ["T0EXAMPLE/U0BEN", "T0EXAMPLE/U0DAN"] {
        assert_eq!(alone(id), SlackRight::InChannel, "{id}");
    }
    // Who may nothing hears nothing, and neither does an outsider.
    assert_eq!(alone("T0EXAMPLE/U0CLEO"), SlackRight::Nothing);
    let outsider = settings.grant(
        &person("T0EXAMPLE/U0DAN"),
        SlackStanding::Outside,
        &SlackPlace::Direct,
    );
    assert_eq!(outsider, SlackRight::Nothing);
}

#[test]
fn an_outsider_may_nothing_whatever_their_line_says() {
    let settings = with("");
    let room = channel("T0EXAMPLE/C0SHOP");
    for place in [&room, &SlackPlace::Direct] {
        assert_eq!(
            settings.grant(&person("T0EXAMPLE/U0ADA"), SlackStanding::Outside, place),
            SlackRight::Nothing
        );
        // The same user id in a workspace no line names is somebody else.
        assert_eq!(
            settings.grant(&person("T0OTHER/U0ADA"), SlackStanding::Member, place),
            SlackRight::Nothing
        );
    }
}

#[test]
fn a_channel_only_lowers_a_right_and_one_without_a_line_to_what_the_default_says() {
    let lines = r#"
[[channel]]
id = "T0EXAMPLE/C0SHOP"
may = "read"

[[channel]]
id = "T0EXAMPLE/C0LEADS"
may = "write"
"#;
    let settings = |channels: &str, lines: &str| -> SlackSettings {
        let default = SETTINGS.replace(
            r#"channels = "write""#,
            &format!("channels = \"{channels}\""),
        );
        format!("{default}{lines}")
            .parse()
            .expect("the settings read")
    };
    let (ada, dan) = (person("T0EXAMPLE/U0ADA"), person("T0EXAMPLE/U0DAN"));
    let yard = channel("T0EXAMPLE/C0YARD");
    let member = SlackStanding::Member;
    for (default, unlisted) in [
        ("none", SlackRight::Nothing),
        ("read", ASKS),
        ("write", GIVES),
    ] {
        let listed = settings(default, lines);
        assert_eq!(
            listed.grant(&ada, member, &channel("T0EXAMPLE/C0SHOP")),
            ASKS
        );
        assert_eq!(
            listed.grant(&ada, member, &channel("T0EXAMPLE/C0LEADS")),
            GIVES
        );
        assert_eq!(
            listed.grant(&dan, member, &channel("T0EXAMPLE/C0LEADS")),
            ASKS
        );
        assert_eq!(listed.grant(&ada, member, &SlackPlace::Direct), ALONE);
        // Without any line, a channel gives no more than with some.
        for settings in [listed, settings(default, "")] {
            assert_eq!(settings.grant(&ada, member, &yard), unlisted, "{default}");
        }
    }
}

#[test]
fn a_channel_of_a_workspace_that_is_not_listed_gives_nothing() {
    let listed = "[[channel]]\nid = \"T0EXAMPLE/C0ROOM\"\nmay = \"write\"\n";
    for settings in [with(""), with(listed)] {
        let grant = |place| {
            settings.grant(
                &person("T0EXAMPLE/U0ADA"),
                SlackStanding::Member,
                &channel(place),
            )
        };
        assert_eq!(grant("T0EXAMPLE/C0ROOM"), GIVES);
        assert_eq!(grant("T0OTHER/C0ROOM"), SlackRight::Nothing);
    }
}

#[test]
fn a_person_goes_by_the_name_the_settings_give_them() {
    let settings = with("");
    // The own line lowers a right and leaves the group's name.
    for (id, name) in [
        ("T0EXAMPLE/U0ADA", Some("Ada")),
        ("T0EXAMPLE/U0BEN", Some("Ben")),
        ("T0EXAMPLE/U0DAN", None),
    ] {
        assert_eq!(settings.name(&person(id)), name, "{id}");
    }
}

#[test]
fn a_file_without_the_team_s_bounds_reads_with_the_usual_ones() {
    let limits = with("").limits;
    let team = (
        limits.team_an_hour,
        limits.team_person_an_hour,
        limits.team_reserve(),
    );
    assert_eq!(team, (10, 3, 3));
}

/// Break: refuse a small hour for a reserve that the file doesn't name.
#[test]
fn an_hour_smaller_than_the_usual_reserve_reads_and_keeps_all_of_it() {
    for most in 0..=2 {
        let written = SETTINGS.replace(
            "tasks_a_day = 20",
            &format!("tasks_a_day = 20\nteam_an_hour = {most}"),
        );
        let limits = written
            .parse::<SlackSettings>()
            .expect("the settings read")
            .limits;
        assert_eq!((limits.team_an_hour, limits.team_reserve()), (most, most));
    }
}

#[test]
fn everybody_can_never_be_given_the_right_to_give_tasks() {
    assert!(
        refused("company = \"read\"", "company = \"write\"")
            .contains("unknown variant `write`")
    );
    assert!(
        refused("outside = \"none\"", "outside = \"write\"")
            .contains("unknown variant `write`")
    );
}

#[test]
fn a_source_opens_the_paths_it_names_and_no_way_out_of_them() {
    let settings = with("");
    let source = &settings.sources[0];
    let open = &source.open[0];
    assert_eq!(
        (&source.at, open.level, open.requests, source.private),
        (
            &SlackRevision::Live {
                site: Some("https://example.com".parse().expect("an address"))
            },
            SlackLevel::Company,
            false,
            false
        )
    );
    for (path, held) in [
        ("docs/linking.md", true),
        ("src/shop/till.rs", true),
        ("src/shopkeeper.rs", false),
        ("src", false),
        ("docs/../secret.md", false),
        ("/docs/linking.md", false),
        ("", false),
    ] {
        assert_eq!(open.holds(Path::new(path)), held, "{path}");
    }
    let written = serde_json::to_string(open).expect("it writes");
    assert_eq!(
        &serde_json::from_str::<SlackOpen>(&written).expect("it reads"),
        open
    );
    let whole: SlackSettings = SETTINGS
        .replace(r#"["docs", "src/shop"]"#, r#"["."]"#)
        .parse()
        .expect("they read");
    assert!(whole.sources[0].open[0].holds(Path::new("src/shopkeeper.rs")));
}

/// Breaks, each in turn: refuse a source that says on its own row what it opens; keep one line of a repository alone; or
/// refuse `live` without a site.
#[test]
fn a_source_can_say_on_its_own_row_what_it_opens() {
    let row = |rest: &str| format!("[[source]]\nrepository = \"example/shop\"\n{rest}\n");
    let shop = |rows: &[&str]| {
        let rows: String = rows.iter().map(|rest| row(rest)).collect();
        let settings: SlackSettings =
            format!("{SETTINGS}{rows}").parse().expect("they read");
        settings.sources[1].clone()
    };
    let short = shop(&[
        "at = \"main\"\npaths = [\"docs\"]\nlevel = \"company\"\nrequests = true",
        "at = \"main\"\npaths = [\".\"]\nlevel = \"work\"",
    ]);
    let whole = shop(&[r#"at = "main"
open = [{ paths = ["docs"], level = "company", requests = true }, { paths = ["."], level = "work" }]"#]);
    assert_eq!(short, whole);
    assert_eq!(short.open.len(), 2);
    let live =
        shop(&["at = \"live\"\npaths = [\".\"]\nlevel = \"company\"\nrequests = true"]);
    assert_eq!(live.at, SlackRevision::Live { site: None });
}

#[test]
fn an_answer_s_time_is_written_as_people_write_it() {
    assert_eq!(with("").limits.answer_within, Duration::from_secs(180));
}

#[test]
fn settings_nobody_can_go_by_are_refused_with_the_line_to_mend() {
    let ben = r#"id = "T0EXAMPLE/U0BEN", name"#;
    for (sample, written, why) in [
        (
            ben,
            r#"id = "T0OTHER/U0BEN", name"#,
            "T0OTHER/U0BEN is of no [[workspace]] listed",
        ),
        (
            ben,
            r#"id = "U0BEN", name"#,
            r#""U0BEN" is no person in Slack"#,
        ),
        (
            ben,
            r#"id = "T0EXAMPLE/C0BEN", name"#,
            r#""T0EXAMPLE/C0BEN" is no person in Slack"#,
        ),
        (
            ben,
            r#"id = "T0EXAMPLE/U0ADA", name"#,
            r#"stands in the group "leads" and in one before it"#,
        ),
        (
            r#"name = "Ada""#,
            r#"name = "Ada\nDecision:""#,
            "is no name on one line",
        ),
        (r#"name = "Ada""#, r#"name = " ""#, "is no name on one line"),
        (
            r#"may = "none""#,
            r#"may = "write""#,
            "T0EXAMPLE/U0CLEO may write and has no name",
        ),
        (
            r#""T0EXAMPLE/U0CLEO""#,
            r#""T0EXAMPLE/U0BEN""#,
            "T0EXAMPLE/U0BEN has two lines",
        ),
        (
            r#"["docs", "src/shop"]"#,
            "[]",
            "the source example/site opens no path",
        ),
        (
            r#""src/shop""#,
            r#""../shop""#,
            r#""../shop" of the source example/site is no path in it"#,
        ),
        (
            r#""src/shop""#,
            r#""/shop""#,
            r#""/shop" of the source example/site is no path in it"#,
        ),
        (
            r#"{ live = { site = "https://example.com" } }"#,
            r#""newest""#,
            "unknown variant `newest`, expected `main` or `live`",
        ),
        (
            r#""https://example.com" }"#,
            r#""https://example.com", workflow = "deploy.yml" }"#,
            "unknown field `workflow`",
        ),
        (
            r#""https://example.com""#,
            r#""http://example.com""#,
            r#""http://example.com" is no address"#,
        ),
        (
            r#"level = "company" }"#,
            r#"level = "company", requests = true }"#,
            "the source example/site is read as it is live, so it can't tell of its pull requests",
        ),
        (
            "[limits]",
            "[[source]]\nrepository = \"example/site\"\nat = \"main\"\nopen = [{ paths = [\"docs\"], level = \"work\" }]\n[limits]",
            "example/site has two lines that differ in `at` or `private`",
        ),
        (
            r#"[{ paths = ["docs", "src/shop"], level = "company" }]"#,
            "[]",
            "the source example/site opens no path",
        ),
        (
            r#"level = "company" }]"#,
            "level = \"company\" }]\nlevel = \"work\"",
            "the source example/site opens nothing that is clear",
        ),
        (
            "kept_for_writers = 20",
            "kept_for_writers = 61",
            "kept_for_writers is more than day",
        ),
        (
            "tasks_a_day = 20",
            "tasks_a_day = 20\nteam_an_hour = 2\nteam_kept_for_writers = 3",
            "team_kept_for_writers is more than team_an_hour",
        ),
        (
            "an_answer = 0.05",
            "an_answer = 0.0",
            "dollars_an_answer is no price",
        ),
        (
            "an_answer = 0.05",
            "an_answer = nan",
            "dollars_an_answer is no price",
        ),
        (r#""3m""#, r#""0s""#, "answer_within is no time"),
        (r#""a-model""#, r#"" ""#, "model is empty"),
        (
            "at_once = 3",
            "at_once = 3\nweek = 9",
            "unknown field `week`",
        ),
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

/// Breaks: read a link of another site; lose the zeros of the time, or the thread on the way to the daemon; or refuse a link
/// for a thread that it can't stand in.
#[test]
fn a_link_names_a_message_in_whichever_workspace() {
    let workspace = "T0EXAMPLE".parse().expect("a workspace");
    let message = ChatMessage::Slack {
        conversation: "T0EXAMPLE/C0TEAM".parse().expect("a channel"),
        time: "1766000001.000100".parse().expect("a time"),
    };
    let link = "https://acme.slack.com/archives/C0TEAM/p1766000001000100";
    for (query, thread) in [
        ("", None),
        ("?cid=C0TEAM", None),
        (
            "?thread_ts=1766000000.000100&cid=C0TEAM",
            Some("1766000000.000100"),
        ),
        (
            "?cid=C0TEAM&thread_ts=1766000000.000100",
            Some("1766000000.000100"),
        ),
        ("?thread_ts=1766000002.000100", None),
        ("?thread_ts=soon", None),
    ] {
        let read: SlackLink = format!("{link}{query}").parse().expect("a link");
        let named = Threaded {
            message: message.clone(),
            thread: thread.map(|time| time.parse().expect("a time")),
        };
        assert_eq!(read.in_workspace(&workspace), Ok(named), "{query}");
        assert_eq!(read.to_string().parse(), Ok(read));
    }
    for text in [
        "https://acme.example.com/archives/C0TEAM/p1766000001000100",
        "https://acme.slack.com/archives/U0ADA/p1766000001000100",
        "https://acme.slack.com/archives/C0TEAM/p000100",
        "https://acme.slack.com/archives/C0TEAM",
    ] {
        assert!(text.parse::<SlackLink>().is_err(), "{text} read");
    }
}

/// Break: take every conversation for a channel.
#[test]
fn a_message_to_the_application_alone_stands_in_no_channel() {
    for (id, channel) in [("C0TEAM", true), ("G0LEADS", true), ("D0ADA", false)] {
        let id = format!("T0EXAMPLE/{id}");
        let conversation: SlackConversation = id.parse().expect("a conversation");
        let read = id.parse::<SlackChannel>().ok();
        assert_eq!(
            read.as_ref().map(ToString::to_string),
            channel.then_some(id)
        );
        assert_eq!(
            SlackPlace::from(conversation),
            read.map_or(SlackPlace::Direct, SlackPlace::Channel)
        );
    }
}

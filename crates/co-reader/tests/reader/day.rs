//! A day's text, and the session that reads it: what stays out, what stops it, and what the session is given.

use std::{
    io,
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Approvals,
    Build,
    Config,
    StaffLimits,
    System,
};
use co_fixtures::settings::settings;
use co_reader::{
    CharacterPrice,
    Day,
    DayReader,
    DayText,
    Key,
    Read,
    Row,
    Voice,
};
use co_usage::Prices;
use regex::Regex;

use crate::caught::Caught;

/// A key of the sample company's messages, and the shape its settings give it.
const KEY: &str = "made-up-key-0123456789abcdefghijABCDEFGHIJ012345";
const SHAPE: &str = "made-up-key-[A-Za-z0-9]{36,}";
/// More than any text here costs.
const DOLLARS: f64 = 1.0;
/// A model with a price.
const MODEL: &str = "claude-opus-5-6";

/// What a character costs that [`MODEL`] reads.
fn price() -> CharacterPrice {
    CharacterPrice::by(&Prices::default(), MODEL).expect("a price")
}

fn row(at: &str, by: Voice, text: &str) -> Row {
    Row {
        at: format!("2026-12-25T{at}:00Z").parse().expect("a time"),
        by,
        text: text.to_owned(),
    }
}

fn member(from: &str, to: &str) -> Voice {
    Voice::Member {
        from: from.to_owned(),
        to: vec![to.to_owned()],
    }
}

fn day(rows: Vec<Row>, left_out: &[&str]) -> Day {
    let left_out: Vec<Regex> = left_out
        .iter()
        .map(|out| Regex::new(out).expect("a pattern"))
        .collect();
    Day::of(rows, &left_out)
}

fn approvals() -> Approvals {
    Config::load(&Build::compiled())
        .expect("the build files")
        .approvals
}

fn text(rows: Vec<Row>, left_out: &[&str]) -> String {
    day(rows, left_out).text(price(), DOLLARS).text
}

#[test]
fn a_day_s_text_is_in_the_order_of_time_with_who_said_it() {
    let rows = vec![
        row("06:00", Voice::Manager, "Merged."),
        row("05:00", Voice::Owner, " Merge it.\n"),
        row("08:00", Voice::Page, "Thanks."),
        row("07:00", member("manager", "lead-1"), "Please review."),
        row("09:00", Voice::Owner, " \n"),
    ];
    assert_eq!(
        text(rows, &[]),
        "[2026-12-25T05:00:00Z] owner:\nMerge it.\n\n[2026-12-25T06:00:00Z] manager:\nMerged.\n\n\
         [2026-12-25T07:00:00Z] manager to lead-1:\nPlease review.\n\n\
         [2026-12-25T08:00:00Z] owner on the page:\nThanks.\n\n"
    );
}

/// Break: match a pattern against the start of a turn alone.
#[test]
fn a_turn_that_the_settings_leave_out_stays_out() {
    let rows = vec![
        row("06:00", Voice::Owner, "Look at T-0002 again."),
        row("07:00", Voice::Owner, "Fine."),
        row("08:00", Voice::Manager, "A visitor's wallet."),
    ];
    let left = text(rows, &["T-0002", r"(?i)\bvisitors?\b"]);
    assert_eq!(left, "[2026-12-25T07:00:00Z] owner:\nFine.\n\n");
}

/// Break: cut the newest rows, or the text in the midst of a row.
#[test]
fn the_oldest_rows_go_where_the_text_costs_too_much() {
    let rows = vec![
        row("06:00", Voice::Owner, &"a".repeat(100)),
        row("07:00", Voice::Owner, &"b".repeat(100)),
    ];
    let day = day(rows, &[]);
    // A row of 131 characters costs four hundredths of a cent.
    let DayText {
        text, since, rows, ..
    } = day.text(price(), 0.0005);
    assert_eq!(
        text,
        format!("[2026-12-25T07:00:00Z] owner:\n{}\n\n", "b".repeat(100))
    );
    assert_eq!(since, "2026-12-25T07:00:00Z".parse().ok());
    assert_eq!(rows, 2);
}

/// Breaks: look for neighbours in the day alone, or in each talk alone; or forget a turn the settings leave out.
#[test]
fn a_turn_beside_a_word_for_a_secret_stays_out() {
    let secret = "My seed phrase is this:";
    for (rows, left_out, beside, kept) in [
        (
            vec![
                row("06:00", Voice::Owner, "Kept."),
                row("07:00", Voice::Manager, "Before."),
                row("08:00", Voice::Owner, secret),
                row("09:00", Voice::Owner, "After."),
                row("10:00", Voice::Manager, "Kept too."),
            ],
            &[][..],
            3,
            &["Kept.", "Kept too."][..],
        ),
        // A message between them doesn't bring the chat's next turn in.
        (
            vec![
                row("08:00", Voice::Owner, secret),
                row("08:01", member("manager", "lead-1"), "Between."),
                row("08:02", Voice::Owner, "Phrase."),
                row("09:00", Voice::Manager, "Kept."),
            ],
            &[],
            3,
            &["Kept."],
        ),
        // Nor does one of another pair, and an answer is of the same talk.
        (
            vec![
                row("08:00", member("manager", "lead-1"), secret),
                row("08:01", member("lead-2", "manager"), "Between."),
                row("08:02", member("lead-1", "manager"), "Phrase."),
                row("09:00", member("lead-1", "manager"), "Kept."),
            ],
            &[],
            3,
            &["Kept."],
        ),
        (
            vec![
                row("08:00", Voice::Page, secret),
                row("08:01", Voice::Owner, "Between."),
                row("08:02", Voice::Page, "Phrase."),
            ],
            &[],
            3,
            &[],
        ),
        (
            vec![
                row("08:00", Voice::Owner, "T-0002: my seed phrase is"),
                row("08:01", Voice::Owner, "Phrase."),
                row("09:00", Voice::Manager, "Kept."),
            ],
            &["T-0002"],
            1,
            &["Kept."],
        ),
    ] {
        let DayText {
            text,
            beside_secrets,
            ..
        } = day(rows, left_out).text(price(), DOLLARS);
        let told: Vec<&str> = text
            .split("\n\n")
            .filter_map(|block| block.split_once('\n'))
            .map(|(_, said)| said)
            .collect();
        assert_eq!(told, kept);
        assert_eq!(beside_secrets, beside);
    }
}

/// The settings that a new company begins with know every kind of key that was ever told here. Break: take one shape out
/// of the sample's `approvals.toml`.
#[test]
fn a_new_company_s_settings_find_every_kind_of_key() {
    let sample = Build::at(concat!(env!("CARGO_MANIFEST_DIR"), "/../../sample/build"));
    let approvals = Config::load(&sample)
        .expect("the sample's settings")
        .approvals;
    let mix = "aB3dE5fG7hJ9kL1mN2pQ4rS6tU8vW0xY1zA2bC3dE4fG5hJ6kL7m";
    let cut = |length: usize| &mix[..length];
    let login = |name: &str, host: &str| [name, host].join("@");
    let keys = [
        format!("ghp_{}", cut(36)),
        format!("github_pat_{}", cut(50)),
        format!("AKIA{}", "A1".repeat(8)),
        format!("ASIA{}", "A1".repeat(8)),
        format!("xoxb-{}", cut(20)),
        format!("sk-ant-{}", cut(30)),
        format!("sk-{}", cut(36)),
        format!("sk-proj_{}", cut(36)),
        format!("AIza{}", cut(35)),
        format!("npm_{}", cut(36)),
        format!("cio{}", cut(32)),
        format!("glpat-{}", cut(20)),
        format!("0123456789:{}", cut(35)),
        format!("eyJ{0}.eyJ{0}.{0}", cut(20)),
        ["-----BEGIN RSA PRIVATE", "KEY-----"].join(" "),
        ["-----BEGIN PGP PRIVATE", "KEY BLOCK-----"].join(" "),
        format!("signing key: 0x{}", "a1".repeat(32)),
        login("https://ada:oven-door", "host.test"),
        login(&format!("https://{}", cut(24)), "host.test"),
        format!("https://host.test/v3/{}", cut(30)),
        format!("https://host.test/?api_key={}", cut(20)),
        format!("password = \"{}\"", cut(24)),
        login("ada:0ven-door", "host.test"),
    ];
    for key in &keys {
        let kind = &key[..8];
        let (begins, ends) = key.split_at(key.len() / 2);
        for text in [
            format!("one\n{key}\nthree"),
            format!("one\n> {begins}\n> {ends}\nthree"),
        ] {
            assert_eq!(
                Key::find(&text, &approvals).map(|key| key.line),
                Some(2),
                "{kind}"
            );
        }
    }
    for plain in [
        "sk-a-plain-name-of-more-than-thirty-two-letters",
        "password = the-door-of-the-oven-is-cold",
    ] {
        assert_eq!(Key::find(plain, &approvals), None, "{plain}");
    }
}

/// Breaks: look at each line alone; leave a line's marks in it; go from the first lines on; join four
/// lines at once; or look for a message's credentials alone.
#[test]
fn a_key_is_found_by_its_shape_and_line_however_it_is_broken() {
    let (approvals, shape) = (approvals(), SHAPE.to_owned());
    let (ten, twenty, thirty) = (&KEY[..10], &KEY[10..20], &KEY[20..30]);
    for text in [
        format!("one\ntwo {KEY}\nthree"),
        format!("one\n{}\n{}\nthree", &KEY[..20], &KEY[20..]),
        format!(
            "one\n> {ten}\n>   {twenty}\r\n  {thirty} \n| {}\nthree",
            &KEY[30..]
        ),
        format!("one\n{}\n{}", &KEY[..20], &KEY[20..]),
    ] {
        let key = Key {
            shape: shape.clone(),
            line: 2,
        };
        assert_eq!(Key::find(&text, &approvals), Some(key), "{text}");
    }
    let of_a_note =
        Key::find("one\nmade-up-token=\nkTBGzvAmwufUxbvJDCTba1B2", &approvals);
    assert_eq!(of_a_note.map(|key| key.line), Some(2));
    let to_its_edge = Key::find("one\nmade-up-seal-\n12345678\nthree", &approvals);
    assert_eq!(to_its_edge.map(|key| key.line), Some(2));
    for text in [
        "one\ntwo\nthree",
        "Here is my seed phrase.",
        "made-up-token=the-place-where-it-is-kept",
    ] {
        assert_eq!(Key::find(text, &approvals), None, "{text}");
    }
}

impl Caught {
    fn read(&self, said: &str) -> Read {
        let reader = DayReader {
            runner: Arc::new(System::default()),
            program: self.program(),
            env: self.env(),
            folder: PathBuf::from("/"),
            settings: settings(StaffLimits::default()),
        };
        let text =
            day(vec![row("06:00", Voice::Owner, said)], &[]).text(price(), DOLLARS);
        reader.read(&text, MODEL, 2.0).expect("claude runs")
    }
}

/// Breaks: start the session before the text is searched; give it a tool; or put the text on its command line, which
/// every process of the machine may read.
#[test]
fn a_session_without_a_tool_reads_a_day_and_none_starts_over_a_key() -> io::Result<()> {
    let listing =
        Caught::printing(r#"{"result":" 1. Merge it. ","total_cost_usd":0.5}"#)?;
    assert!(
        matches!(listing.read("Merge it."), Read::Listed { ideas, dollars: 0.5, .. } if ideas == "1. Merge it.")
    );
    let argv = listing.argv()?;
    let after = |flag: &str| {
        argv.iter()
            .skip_while(|word| *word != flag)
            .nth(1)
            .map(String::as_str)
    };
    assert_eq!(
        ["--tools", "--effort", "--max-budget-usd"].map(after),
        [Some(""), Some("medium"), Some("3")]
    );
    assert!(!argv.iter().any(|word| word.contains("Merge it.")));
    assert!(
        !listing
            .environment()?
            .iter()
            .any(|line| line.contains("secret"))
    );
    let given = listing.given().unwrap_or_default();
    let start =
        "[2026-12-25T06:00:00Z] owner:\nMerge it.\n\n\n---\n\nAbove is what was said";
    assert!(given.starts_with(start), "{given}");

    let idle = Caught::printing("")?;
    let shape = SHAPE.to_owned();
    assert_eq!(idle.read(KEY), Read::Key(Key { shape, line: 2 }));
    assert_eq!(idle.given(), None);

    for answer in ["no answer", r#"{"is_error":true,"result":"x"}"#] {
        assert_eq!(
            Caught::printing(answer)?.read("Hi."),
            Read::Unanswered(Some(0))
        );
    }
    Ok(())
}

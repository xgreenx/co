//! A day's text, and the session that reads it: what stays out, what stops it, and what the session is given.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use co_core::System;
use co_reader::{Day, DayReader, DayText, Key, Read, Row, Voice};
use regex::Regex;

use crate::caught::Caught;

/// A made-up key, in parts, so that no search takes it for one.
const KEY: &str = concat!("sk-", "ant-made0up0for0the0test0only0aaaaaaaaaa");
/// More than any text here costs.
const DOLLARS: f64 = 1.0;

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
    let left_out: Vec<Regex> = left_out.iter().map(|out| Regex::new(out).expect("a pattern")).collect();
    Day::of(rows, &left_out)
}

fn text(rows: Vec<Row>, left_out: &[&str]) -> String {
    day(rows, left_out).text(DOLLARS).text
}

#[test]
fn a_day_s_text_is_in_the_order_of_time_with_who_said_it() {
    let rows = vec![
        row("06:00", Voice::Manager, "Merged."),
        row("05:00", Voice::Owner, " Merge it.\n"),
        row("08:00", Voice::Page, "Thanks."),
        row("07:00", member("manager", "lead-1"), "Please review."),
        row("09:00", Voice::Owner, "<command-name>/clear"),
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
    let DayText { text, since, rows, .. } = day.text(0.0005);
    assert_eq!(text, format!("[2026-12-25T07:00:00Z] owner:\n{}\n\n", "b".repeat(100)));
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
            text, beside_secrets, ..
        } = day(rows, left_out).text(DOLLARS);
        let told: Vec<&str> = text
            .split("\n\n")
            .filter_map(|block| block.split_once('\n'))
            .map(|(_, said)| said)
            .collect();
        assert_eq!(told, kept);
        assert_eq!(beside_secrets, beside);
    }
}

/// Breaks: look at each line alone; leave a line's marks in it; or take every long word after `sk-` for a key.
#[test]
fn a_key_is_found_by_its_kind_and_line_however_it_is_broken() {
    let kind = "Anthropic or OpenAI key";
    let (ten, twenty, thirty) = (&KEY[..10], &KEY[10..20], &KEY[20..30]);
    for text in [
        format!("one\ntwo {KEY}\nthree"),
        format!("one\n{}\n{}\nthree", &KEY[..20], &KEY[20..]),
        format!("one\n> {ten}\n>   {twenty}\r\n  {thirty} \n| {}\nthree", &KEY[30..]),
        format!("one\n{}\n{}", &KEY[..20], &KEY[20..]),
    ] {
        assert_eq!(Key::find(&text), Some(Key { kind, line: 2 }), "{text}");
    }
    for text in [
        "one\ntwo\nthree",
        "Here is my seed phrase.",
        "the sk-review-of-the-reader-and-its-own-settings-file branch",
    ] {
        assert_eq!(Key::find(text), None, "{text}");
    }
}

/// Every kind once, by a value made up here. Break: drop a kind, or what one asks beside its shape.
#[test]
fn each_kind_of_key_is_found_and_what_only_looks_like_one_is_not() {
    let (word, digits) = ("abcdefghij", "0123456789");
    let mixed = format!("{word}{digits}");
    for (kind, text) in [
        ("GitHub token", format!("ghp_{mixed}{mixed}")),
        ("AWS key id", format!("AKIA{}", "A1".repeat(8))),
        ("Slack token", format!("xoxb-{digits}")),
        ("Google key", format!("AIza{mixed}{word}{}", &digits[..5])),
        ("npm, crates.io or GitLab token", format!("glpat-{mixed}")),
        ("Telegram bot token", format!("{digits}:{mixed}{word}{}", &digits[..5])),
        ("signed token", format!("eyJ{mixed}.eyJ{mixed}.{word}")),
        ("private key", format!("private key: 0x{}", "a1".repeat(32))),
        ("private key", ["-----BEGIN RSA PRIVATE", "KEY-----"].join(" ")),
        (
            "address with a password or key",
            ["https://ada:engine-room", "host.test"].join("@"),
        ),
        ("address with a password or key", format!("https://{mixed}@host.test")),
        (
            "address with a password or key",
            format!("https://host.test/v3/{mixed}{word}"),
        ),
        (
            "address with a password or key",
            format!("https://host.test/?api_key={mixed}"),
        ),
        ("value named as a secret", format!("password = \"{mixed}\"")),
        (
            "value named as a secret",
            format!("secret={word}{word}-password: {mixed}"),
        ),
        ("SSH or PGP key", ["ssh-ed25519", "AAAAC3"].join(" ")),
        ("login with its password", ["ada:engine-room", "host.test"].join("@")),
    ] {
        assert_eq!(Key::find(&text), Some(Key { kind, line: 1 }), "{text}");
    }
    for text in [
        format!("password = \"{word}{word}\""),
        format!("password = \"{digits}{digits}\""),
        format!("https://{word}{word}@host.test"),
        "the password: none".to_owned(),
    ] {
        assert_eq!(Key::find(&text), None, "{text}");
    }
}

fn read(claude: &Caught, said: &str) -> Read {
    let reader = DayReader {
        runner: Arc::new(System::default()),
        program: claude.program(),
        env: claude.env(),
        folder: PathBuf::from("/"),
    };
    let text = day(vec![row("06:00", Voice::Owner, said)], &[]).text(DOLLARS);
    reader.read(&text, "a-model", 2.0).expect("claude runs")
}

/// Breaks: start the session before the text is searched; give it a tool; or put the text on its command line, which
/// every process of the machine may read.
#[test]
fn a_session_without_a_tool_reads_a_day_and_none_starts_over_a_key() -> io::Result<()> {
    let listing = Caught::printing(r#"{"result":" 1. Merge it. ","total_cost_usd":0.5}"#)?;
    assert!(matches!(read(&listing, "Merge it."), Read::Listed { ideas, dollars: 0.5, .. } if ideas == "1. Merge it."));
    let argv = listing.argv()?;
    let after = |flag: &str| argv.iter().skip_while(|word| *word != flag).nth(1).map(String::as_str);
    assert_eq!((after("--tools"), after("--max-budget-usd")), (Some(""), Some("3")));
    assert!(!argv.iter().any(|word| word.contains("Merge it.")));
    assert!(!listing.environment()?.iter().any(|line| line.contains("secret")));
    let given = listing.given().unwrap_or_default();
    let start = "[2026-12-25T06:00:00Z] owner:\nMerge it.\n\n\n---\n\nAbove is what was said";
    assert!(given.starts_with(start), "{given}");

    let idle = Caught::printing("")?;
    let kind = "Anthropic or OpenAI key";
    assert_eq!(read(&idle, KEY), Read::Key(Key { kind, line: 2 }));
    assert_eq!(idle.given(), None);

    for answer in ["no answer", r#"{"is_error":true,"result":"x"}"#] {
        assert_eq!(read(&Caught::printing(answer)?, "Hi."), Read::Unanswered(Some(0)));
    }
    Ok(())
}

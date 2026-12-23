//! What the owner's page shows of a text: one plain line, or nothing where the text names what `page.toml` lists or
//! holds a credential.

use std::fs;

use co_core::{Build, Config, ConfigError, Held, LONGEST_TEXT, Line, PageScreen, Repo, Stored, TaskId};

/// The pull request a task of the sample's list links.
const LINKED: &str = "https://github.com/acme/site/pull/41";

fn repo(name: &str) -> Repo {
    name.parse().expect("a repo")
}

/// What the store holds of the sample's tasks: each entry of its list stands there.
fn stored(task: &TaskId) -> Option<Stored> {
    let mut held = Stored::default();
    match task.as_str() {
        "T-0008" => held.prs.push(LINKED.parse().expect("a link")),
        "T-0004" => held.rows.extend(["Prices".to_owned(), "Colours".to_owned()]),
        "T-0005" => held.decisions.extend(["P-0009".parse().expect("an id")]),
        _ => return None,
    }
    Some(held)
}

fn screen_of(stored: impl Fn(&TaskId) -> Option<Stored>) -> PageScreen {
    let build = Build::compiled();
    let approvals = Config::load(&build).expect("the sample loads").approvals;
    let list = build.unnamed().expect("page.toml reads");
    list.screen(stored, approvals).expect("the patterns compile")
}

fn screen() -> PageScreen {
    screen_of(stored)
}

/// Break: take a task's number without its end, and `T-00081` goes too.
#[test]
fn a_text_names_each_kind_of_entry() {
    let screen = screen();
    assert!(screen.missing().is_empty());
    for text in [
        "T-0008",
        "see t8cv and wait",
        "branch dev/T-0008-colours",
        "T\u{2011}0008",
        "t 0008",
        "Prices of T-0004",
        "T-0004/Prices",
        "as P-0009 says",
        "(p-9)",
    ] {
        assert!(screen.names([text], &[]), "{text}");
    }
    for text in [
        "T-0080",
        "T-00081",
        "part8",
        "it can't 8",
        "T-0004",
        "Prices",
        "T-0004/Colours",
        "P-0090",
        "MAP-9",
        "",
    ] {
        assert!(!screen.names([text], &[]), "{text}");
    }
}

/// Break: ask each text for the whole entry.
#[test]
fn a_record_names_a_row_across_its_fields() {
    let screen = screen();
    assert!(screen.names(["T-0004", "blocked", "Prices"], &[]));
    assert!(!screen.names(["T-0004", "blocked", "Colours"], &[]));
    assert!(!screen.names(["T-0003", "blocked", "Prices"], &[]));
}

/// Break: give each pull request patterns of its own, and the set outgrows what the crate compiles.
#[test]
fn a_task_may_link_thousands_of_pull_requests() {
    let screen = screen_of(|task| {
        let mut held = stored(task)?;
        let links = (1000..6000).map(|n| format!("https://github.com/acme/app/pull/{n}"));
        held.prs.extend(links.map(|link| link.parse().expect("a link")));
        Some(held)
    });
    assert!(screen.names(["app#5999"], &[]));
    assert!(!screen.names(["app#6000"], &[]));
}

/// A listed pull request and one that a listed task links are named alike, in any case. A bare number counts only in a
/// record of that repository's task. Break: leave out one of the three patterns, and its texts pass.
#[test]
fn a_text_names_a_pull_request_in_each_spelling() {
    let screen = screen();
    for text in [
        "https://github.com/acme/shop/pull/70",
        "https://github.com/acme/shop/pull/70/files#diff",
        LINKED,
        "acme/shop#70",
        "shop#70",
        "Shop 70",
        "`shop` #70",
        "shop PR 70",
        "shop, pull request #70",
        "PR 70 of shop",
        "pull request #70 in acme/shop",
        "site#41 merged",
    ] {
        assert!(screen.names([text], &[]), "{text}");
    }
    for text in [
        "shop#701",
        "shop 7",
        "my-shop#70",
        "https://github.com/acme/other/pull/70",
        "PR 70 of shop-tools",
        "PR 70",
        "#70",
        "the shop sold 70",
    ] {
        assert!(!screen.names([text], &[]), "{text}");
    }
    let (shop, site) = (repo("acme/shop"), repo("acme/site"));
    for text in ["#70", "(#70)", "PR 70", "after PR#70 merges"] {
        assert!(screen.names([text], std::slice::from_ref(&shop)), "{text}");
        assert!(!screen.names([text], std::slice::from_ref(&site)), "{text}");
    }
}

/// An entry its task does not hold may stand there under a new name, so the whole task is hidden with its pull requests.
/// Break: go on to the next entry where a row is not found.
#[test]
fn an_entry_that_finds_nothing_hides_its_whole_task() {
    let renamed = |task: &TaskId| {
        let mut held = stored(task)?;
        if held.rows.remove("Prices") {
            held.rows.insert("Costs".to_owned());
            held.prs
                .push("https://github.com/acme/app/pull/5".parse().expect("a link"));
        }
        held.decisions.clear();
        Some(held)
    };
    let screen = screen_of(renamed);
    let missing: Vec<String> = screen.missing().iter().map(ToString::to_string).collect();
    assert_eq!(missing, ["T-0004/Prices", "T-0005/P-0009"]);
    for text in ["T-0004", "T-0004/Costs", "app#5", "T-0005", "P-0009"] {
        assert!(screen.names([text], &[]), "{text}");
    }

    let screen = screen_of(|_| None);
    let missing: Vec<String> = screen.missing().iter().map(ToString::to_string).collect();
    assert_eq!(missing, ["T-0008", "T-0004/Prices", "T-0005/P-0009"]);
    for text in ["T-0008", "T-0004", "T-0005", "shop#70"] {
        assert!(screen.names([text], &[]), "{text}");
    }
}

/// Break: cut the text before it is judged, or judge it with the unseen marks in it.
#[test]
fn a_line_is_judged_whole_and_without_unseen_marks() {
    let screen = screen();
    let held = |text: &str| Line::of(text, &screen, &[]).expect_err("held");
    let long = "word ".repeat(100);
    let key = format!("npm_{}", "a1B2c3D4e5F6".repeat(3));

    assert_eq!(held(&format!("{long}T-0008")), Held::Unnamed);
    for mark in [
        '\u{200b}',
        '\u{202e}',
        '\u{2066}',
        '\u{ad}',
        '\u{feff}',
        '\u{e0041}',
        '\0',
    ] {
        assert_eq!(held(&format!("after T-00{mark}08")), Held::Unnamed, "{mark:?}");
        assert_eq!(held(&key.replace("B2", &format!("B{mark}2"))), Held::Secret, "{mark:?}");
    }
    let halved = format!("{}{key}", "x ".repeat(LONGEST_TEXT / 2 - 10));
    assert_eq!(held(&halved), Held::Secret);
    assert_eq!(held(" \n\u{200b}\t"), Held::Empty);
}

/// Break: keep a line break, a mark that turns the text, or the characters after the last one that fits.
#[test]
fn a_line_is_one_plain_line_of_bounded_length() {
    let screen = screen();
    let line = |text: &str| Line::of(text, &screen, &[]).expect("a line").to_string();
    assert_eq!(
        line("  The\tsign-in\r\n\u{2028}page \u{202e}<b>works</b> "),
        "The sign-in page <b>works</b>"
    );

    let whole = "é".repeat(LONGEST_TEXT);
    assert_eq!(line(&whole), whole);
    let cut = line(&format!("{whole}é"));
    assert_eq!(cut.chars().count(), LONGEST_TEXT);
    assert!(cut.ends_with("é…"), "{cut}");
}

/// Break: derive the reader, and a text that was never a line comes in over the socket.
#[test]
fn only_a_line_reads_back_as_one() {
    let line = Line::of("The sign-in page", &screen(), &[]).expect("a line");
    let wire = serde_json::to_string(&line).expect("it writes");
    assert_eq!(serde_json::from_str::<Line>(&wire).expect("it reads"), line);
    for text in ["", " a", "a\nb", "a\u{202e}b", &"a".repeat(LONGEST_TEXT + 1)] {
        let wire = serde_json::to_string(text).expect("it writes");
        assert!(serde_json::from_str::<Line>(&wire).is_err(), "{text:?}");
    }
}

/// Without its list the page shows nothing. Break: read a missing file as an empty list.
#[test]
fn a_missing_or_broken_list_is_refused() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    assert!(matches!(build.unnamed(), Err(ConfigError::Read { .. })));
    for text in [
        "unnamed = [",
        "",
        "unnamed = [\"T-8\"]",
        "unnamed = [\"T-0008/\"]",
        "unnamed = [\"P-0009\"]",
        "unnamed = [\"http://github.com/acme/shop/pull/70\"]",
        "unnamed = []\nshown = []",
    ] {
        fs::write(folder.path().join("page.toml"), text).expect("the file");
        assert!(matches!(build.unnamed(), Err(ConfigError::Toml { .. })), "{text}");
    }
}

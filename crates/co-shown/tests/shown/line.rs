//! What the owner's page shows of a text: one plain line, or nothing where the text names what `page.toml` lists or
//! holds a credential, an address or somebody's name.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::Debug,
    fs,
    path::PathBuf,
    slice,
    str::FromStr,
    time::Duration,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Config,
    ConfigError,
    Done,
    Home,
    LONGEST_TEXT,
    ProviderId,
    Repo,
    RunError,
    TaskId,
    Way,
};
use co_fixtures::logs::Warnings;
use co_shown::{
    Held,
    Line,
    PageFile,
    PageList,
    PageScreen,
    Passage,
    Shows,
    Site,
    SiteName,
    Speech,
    Stored,
};

/// The pull request a task of the sample's list links.
const LINKED: &str = "https://github.com/acme/site/pull/41";

fn id<T: FromStr<Err: Debug>>(text: &str) -> T {
    text.parse().expect("an id")
}

/// What the store holds of the sample's tasks: each entry of its list stands there.
fn stored() -> BTreeMap<TaskId, Stored> {
    let linking = Stored {
        prs: vec![id(LINKED)],
        ..Stored::default()
    };
    let planned = Stored {
        rows: BTreeSet::from(["Prices".to_owned(), "Colours".to_owned()]),
        ..Stored::default()
    };
    let deciding = Stored {
        decisions: BTreeSet::from([id("P-0009")]),
        ..Stored::default()
    };
    BTreeMap::from([
        (id("T-0008"), linking),
        (id("T-0004"), planned),
        (id("T-0005"), deciding),
    ])
}

fn screen_of(stored: &BTreeMap<TaskId, Stored>) -> PageScreen {
    let build = Build::compiled();
    let approvals = Config::load(&build).expect("the sample loads").approvals;
    let list = PageList::of(&build).expect("page.toml reads");
    list.screen(stored, approvals)
        .expect("the patterns compile")
}

fn screen() -> PageScreen {
    screen_of(&stored())
}

/// Break: take a task's number without its end, and `T-00081` goes too; or read a range by its two ends alone.
#[test]
fn a_text_names_each_kind_of_entry() {
    let screen = screen();
    assert!(screen.missing().is_empty());
    for text in [
        "T-0008",
        "see t8-fix and wait",
        "task 8",
        "task-0008",
        "Tasks #8",
        "branch dev/T-0008-colours",
        "T\u{2011}0008",
        "t 0008",
        "T-0007, 0008",
        "T-0007/8",
        "tasks 7 and 8",
        "tasks 6, 7, and #8",
        "T-0007..T-0009",
        "T-0007 … T-0009",
        "T-0007-T-0009",
        "tasks 7 to 9",
        "tasks 7–9",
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
        "T-0007, 80",
        "T-0009..T-0012",
        "T-0007-2026-12-23",
        "T-0007 - 300 tests pass",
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
    let mut stored = stored();
    let task = stored.get_mut(&id("T-0008")).expect("the task");
    task.prs.extend(
        (1000..6000).map(|n| id(&format!("https://github.com/acme/app/pull/{n}"))),
    );
    let screen = screen_of(&stored);
    assert!(screen.names(["app#5999"], &[]));
    assert!(!screen.names(["app#6000"], &[]));
}

/// A pull request on the list is named by its repository and its number, wherever they stand. Break: ask for them side by
/// side, or for the number without the word that touches it.
#[test]
fn a_record_names_a_listed_pull_request_by_repository_and_number() {
    let screen = screen();
    for text in [
        "https://github.com/acme/shop/pull/70",
        "shop#70",
        "Shop 70",
        "PRs 69 and 70 of shop",
        "PR70 of shop",
        "shop's PR 70",
        "gh pr view 70 --repo acme/shop",
        "the shop sold 70",
    ] {
        assert!(screen.names([text], &[]), "{text}");
    }
    assert!(screen.names(["acme/shop", "70"], &[]));
    for text in [
        "shop#701",
        "shop 7",
        "my-shop#70",
        "PR 70 of shop-tools",
        "PR701 of shop",
        "PR 70",
        "https://github.com/acme/other/pull/70",
    ] {
        assert!(!screen.names([text], &[]), "{text}");
    }
    let (shop, site): (Repo, Repo) = (id("acme/shop"), id("acme/site"));
    for text in ["#70", "PR70", "PRs 69 and 70", "pull requests 69, 70", "70"] {
        assert!(screen.names([text], slice::from_ref(&shop)), "{text}");
        assert!(!screen.names([text], slice::from_ref(&site)), "{text}");
    }
}

/// One that a listed task links is named in each spelling, in any case, and by a bare number only in a record of its
/// repository's task. Break: leave out one of the three patterns, or the numbers before or after it in a list.
#[test]
fn a_text_names_a_linked_pull_request_in_each_spelling() {
    let screen = screen();
    for text in [
        LINKED,
        "https://github.com/acme/site/pull/41/files#diff",
        "acme/site#41",
        "Site 41",
        "`site` #41",
        "site PR 41",
        "site, pull request #41",
        "site's PR 41",
        "site PRs 40, 41",
        "site #40 and #41",
        "PR 41 of site",
        "PR 41 (site)",
        "PRs 41 and 42 of site",
        "PRs 40 and 41 of site",
        "pull request #41 in acme/site",
        "gh pr view 41 --repo acme/site",
        "gh pr merge 41 -R acme/site",
    ] {
        assert!(screen.names([text], &[]), "{text}");
    }
    for text in [
        "site#411",
        "site 4",
        "my-site#41",
        "PR 41 of site-tools",
        "PR 41",
        "#41",
        "the site sold 41",
    ] {
        assert!(!screen.names([text], &[]), "{text}");
    }
    let (shop, site): (Repo, Repo) = (id("acme/shop"), id("acme/site"));
    for text in [
        "#41",
        "(#41)",
        "PR 41",
        "after PR#41 merges",
        "PRs 40 and 41",
        "pull requests 40, 41",
    ] {
        assert!(screen.names([text], slice::from_ref(&site)), "{text}");
        assert!(!screen.names([text], slice::from_ref(&shop)), "{text}");
    }
}

/// An entry its task does not hold may stand there under a new name, so the whole task is hidden with its pull requests.
/// Break: go on to the next entry where a row is not found.
#[test]
fn an_entry_that_finds_nothing_hides_its_whole_task() {
    let mut renamed = stored();
    let planned = renamed.get_mut(&id("T-0004")).expect("the task");
    planned.rows = BTreeSet::from(["Costs".to_owned()]);
    planned.prs = vec![id("https://github.com/acme/app/pull/5")];
    renamed
        .get_mut(&id("T-0005"))
        .expect("the task")
        .decisions
        .clear();
    let screen = screen_of(&renamed);
    let missing: Vec<String> = screen.missing().iter().map(ToString::to_string).collect();
    assert_eq!(missing, ["T-0004/Prices", "T-0005/P-0009"]);
    for text in ["T-0004", "T-0004/Costs", "app#5", "T-0005", "P-0009"] {
        assert!(screen.names([text], &[]), "{text}");
    }

    let screen = screen_of(&BTreeMap::new());
    let missing: Vec<String> = screen.missing().iter().map(ToString::to_string).collect();
    assert_eq!(missing, ["T-0008", "T-0004/Prices", "T-0005/P-0009"]);
    for text in ["T-0008", "T-0004", "T-0005", "shop#70"] {
        assert!(screen.names([text], &[]), "{text}");
    }
}

/// Break: cut the text before it is judged, judge it with the unseen marks in it, or judge one reading alone.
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
        assert_eq!(
            held(&format!("after T-00{mark}08")),
            Held::Unnamed,
            "{mark:?}"
        );
        assert_eq!(
            held(&key.replace("B2", &format!("B{mark}2"))),
            Held::Secret,
            "{mark:?}"
        );
    }
    for before in [
        "x\0",
        "x\u{200b}",
        "\u{1b}[32m",
        "x\u{1b}[0m",
        "x\u{1b}]0;title\u{7}",
    ] {
        assert_eq!(
            held(&format!("{before}T-0008")),
            Held::Unnamed,
            "{before:?}"
        );
        assert_eq!(held(&format!("{before}{key}")), Held::Secret, "{before:?}");
    }
    let halved = format!("{}{key}", "x ".repeat(LONGEST_TEXT / 2 - 10));
    assert_eq!(held(&halved), Held::Secret);
    assert_eq!(held(" \n\u{200b}\t"), Held::Empty);
}

/// Break: ask an address for the end of a word before it, or read `platforms` as an empty list.
#[test]
fn a_text_that_says_who_somebody_is_stays_out() {
    let screen = screen();
    let wallet = format!("0x{}aa", "0".repeat(38));
    for (text, kind) in [
        (format!("Paid out to {wallet} today."), Held::Wallet),
        (format!("paid_to_{wallet}"), Held::Wallet),
        (format!("in 0x{}", "1b".repeat(32)), Held::Wallet),
        ("The wallet 0x1234…abcd holds it.".to_owned(), Held::Wallet),
        (
            "The wallet 0x1234...abcd holds it.".to_owned(),
            Held::Wallet,
        ),
        ("The wallet 0x12…ab holds it.".to_owned(), Held::Wallet),
        ("The wallet 0x123...456 holds it.".to_owned(), Held::Wallet),
        (
            "The wallet 0x1234 … abcd holds it.".to_owned(),
            Held::Wallet,
        ),
        (
            "Write to somebody@example.com first.".to_owned(),
            Held::Mail,
        ),
        (
            "Write to somebody＠example.com first.".to_owned(),
            Held::Mail,
        ),
        (
            "Write to some\u{200b}body@exam\u{200b}ple.com".to_owned(),
            Held::Mail,
        ),
        (
            "https://example.com/?email=some.body%40example.com".to_owned(),
            Held::Mail,
        ),
        ("Asked by @some_body, answered.".to_owned(), Held::Handle),
        ("Asked by @0xsomebody, answered.".to_owned(), Held::Handle),
        ("Asked by @j.smith.".to_owned(), Held::Handle),
        ("See x.example/li.wei for it.".to_owned(), Held::Handle),
        ("Asked by @1234567890.".to_owned(), Held::Handle),
        ("x:0xsomebody joins the list.".to_owned(), Held::Handle),
        ("x:1234567890 joins the list.".to_owned(), Held::Handle),
        ("Nobody came through 0xsomebody.x".to_owned(), Held::Handle),
        ("(@some-body)".to_owned(), Held::Handle),
        ("asked by ＠some_body".to_owned(), Held::Handle),
        ("https://example.com/@some_body/".to_owned(), Held::Handle),
        ("X:SOME_BODY joins the list.".to_owned(), Held::Handle),
        (
            "See https://example.com/x/some_body for it.".to_owned(),
            Held::Handle,
        ),
        ("Nobody came through some_body.x".to_owned(), Held::Handle),
        (
            "The page of some_body.x. It stays empty.".to_owned(),
            Held::Handle,
        ),
        (
            "Nobody came through some_body.x... yet".to_owned(),
            Held::Handle,
        ),
        ("(See some_body.x.)".to_owned(), Held::Handle),
        ("The page some_body.x/ is empty.".to_owned(), Held::Handle),
        (
            "See https://www.x.example/some_body for it.".to_owned(),
            Held::Handle,
        ),
        ("See x.example/1234567890 for it.".to_owned(), Held::Handle),
        (
            "See https://some_body.x.example/ for it.".to_owned(),
            Held::Handle,
        ),
        ("The call came from 8.8.8.8.".to_owned(), Held::Ip),
        ("address:8.8.8.8:443".to_owned(), Held::Ip),
        ("from ec2-8-8-8-8.compute.example.com".to_owned(), Held::Ip),
        ("from 10.0.0.1 8.8.8.8".to_owned(), Held::Ip),
        ("from [2001:4860:4860::8888]:443".to_owned(), Held::Ip),
        ("from 2001:4860:4860::/48 alone".to_owned(), Held::Ip),
        ("address:2001:4860:4860::8888".to_owned(), Held::Ip),
    ] {
        assert_eq!(Line::of(&text, &screen, &[]), Err(kind), "{text}");
    }
    for text in [
        "Pull request 12 is merged at 0a1b2c3d4e.",
        "The package @scope/name and image@latest have a new version.",
        "The daemon answers on 127.0.0.1:9020 and 192.168.1.4.",
        "It is pinned to tool @v1.24 here.",
        "The machine ip-10-0-0-1 answers.",
        "The bytes 0x10..0x20 are free.",
        "It reads point.x.abs() and point.x(1).",
        "The page is reached at 100.101.102.103 alone.",
        "The browser is at 159.0.8154.112 now.",
        "`Shape::found` replaces `a::b::cafe`.",
        "The site https://x.example is up.",
        "It ran from 14:29:49 to 15:02:11.",
        "The limit is 0x10 calls, then x:1 of them waits.",
    ] {
        assert!(Line::of(text, &screen, &[]).is_ok(), "{text}");
    }
}

/// Break: leave the start of a text, or a sign that is no space, out of what may stand before a word.
#[test]
fn a_shape_starts_where_a_word_does() {
    let screen = screen();
    let shapes = [
        ("x:some_body", Held::Handle),
        ("some_body.x", Held::Handle),
        ("x.example/some_body", Held::Handle),
        ("some_body.x.example", Held::Handle),
        ("ec2-8-8-8-8", Held::Ip),
    ];
    for (shape, kind) in shapes {
        for before in ["", " ", "—", "…", "\n", "(", "-", ".", "«", "💡"] {
            let text = format!("{before}{shape}");
            assert_eq!(Passage::of(&text, &[], &screen, &[]), Err(kind), "{text:?}");
        }
    }
    // Behind a letter, a digit or a `_` these are the end of another word.
    for shape in ["x:some_body", "x.example/some_body", "ec2-8-8-8-8"] {
        for before in ["a", "é", "7", "_"] {
            let text = format!("{before}{shape}");
            assert!(Passage::of(&text, &[], &screen, &[]).is_ok(), "{text:?}");
        }
    }
}

/// Break: keep an answer under the text alone, without its repositories; read what was said of a record for its text; or
/// keep the answers of the last list.
#[test]
fn a_judge_says_the_same_again_and_another_list_judges_anew() {
    let screen = screen();
    let shop: Repo = "acme/shop".parse().expect("a repo");
    let site: Repo = "acme/site".parse().expect("a repo");
    let texts = [
        "#70 is in.",
        "T-0008",
        "x:some_body",
        "T-0004",
        "Prices",
        "All is well.",
    ];
    let judged = |screen: &PageScreen| {
        let each = texts.iter().flat_map(|text| {
            [&[][..], slice::from_ref(&shop), slice::from_ref(&site)].map(|repos| {
                (screen.names([*text], repos), Line::of(text, screen, repos))
            })
        });
        (
            each.collect::<Vec<_>>(),
            screen.names(["T-0004", "Prices"], &[]),
            screen.names(["T-0004Prices"], &[]),
        )
    };
    let first = judged(&screen);
    assert_eq!(judged(&screen), first);
    assert_eq!(
        judged(&screen_of(&stored())),
        first,
        "as a judge that was asked nothing yet"
    );
    assert!(
        first.1 && !first.2,
        "a row is named by its task and its word, in two texts"
    );
    // A list whose tasks are gone hides them whole.
    let anew = screen_of(&BTreeMap::new());
    assert!(!screen.names(["T-0004"], &[]) && anew.names(["T-0004"], &[]));
}

/// Break: count each time a text is asked for.
#[test]
fn a_held_text_is_counted_once_by_its_kind_and_never_logged() {
    let screen = screen();
    let ((), log) = Warnings::during(|| {
        for text in [
            "one@example.com",
            "one@example.com",
            "8.8.8.8",
            "two@example.com",
            "a plain line",
        ] {
            let _line = Line::of(text, &screen, &[]);
        }
    });
    assert_eq!(log.lines().count(), 3, "{log}");
    assert_eq!(log.matches("a mail address").count(), 2, "{log}");
    assert!(log.contains("texts=2"), "{log}");
    assert!(
        !log.contains("example.com") && !log.contains("8.8.8.8"),
        "{log}"
    );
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

/// Break: cut a long text as a line is cut, or judge its pieces alone, and the owner answers for words that were never
/// shown, or a name split over two pieces goes out.
#[test]
fn a_whole_text_loses_no_word_and_is_judged_as_one() {
    let screen = screen();
    let whole = |text: &str| Line::whole(text, &screen, &[]);
    let long = "deliver on Sunday ".repeat(60);
    let text = format!("Two changes:\n\n{long}\n{}", "x".repeat(LONGEST_TEXT + 1));
    let lines = whole(&text).expect("the lines");
    let words = |text: &str| {
        text.split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let shown: Vec<String> = lines.iter().map(Line::to_string).collect();
    assert_eq!(shown[0], "Two changes:");
    assert_eq!(words(&shown[1..4].join(" ")), words(&long));
    assert_eq!(shown[4..].concat(), "x".repeat(LONGEST_TEXT + 1));
    for line in &lines {
        let wire = serde_json::to_string(line).expect("it writes");
        assert_eq!(
            serde_json::from_str::<Line>(&wire).expect("it reads"),
            *line
        );
    }
    assert_eq!(whole(" \n"), Ok(Vec::new()));

    let split = format!("{}T-0008", "x ".repeat(LONGEST_TEXT / 2 - 1));
    assert_eq!(whole(&split), Err(Held::Unnamed));
}

/// Break: derive the reader, and a text that was never a line comes in over the socket.
#[test]
fn only_a_line_reads_back_as_one() {
    let line = Line::of("The sign-in page", &screen(), &[]).expect("a line");
    let wire = serde_json::to_string(&line).expect("it writes");
    assert_eq!(serde_json::from_str::<Line>(&wire).expect("it reads"), line);
    for text in [
        "",
        " a",
        "a\nb",
        "a\u{202e}b",
        &"a".repeat(LONGEST_TEXT + 1),
    ] {
        let wire = serde_json::to_string(text).expect("it writes");
        assert!(serde_json::from_str::<Line>(&wire).is_err(), "{text:?}");
    }
}

/// Break: join `~/` to the settings' folder, and the page looks at a file no build reads.
#[test]
fn the_quiet_file_is_the_one_the_settings_name() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    assert_eq!(PageFile::quiet(&build).expect("no settings"), None);
    let home = Home::of_user().expect("a home");
    for (named, file) in [
        ("", None),
        (
            "quiet = \"/var/builds/quiet\"",
            Some(PathBuf::from("/var/builds/quiet")),
        ),
        (
            "quiet = \"~/builds/quiet\"",
            Some(home.path().join("builds/quiet")),
        ),
    ] {
        fs::write(
            folder.path().join("page.toml"),
            format!("unnamed = []\n{named}"),
        )
        .expect("the file");
        assert_eq!(
            PageFile::quiet(&build).expect("the settings read"),
            file,
            "{named}"
        );
    }
}

/// Break: take a path as written, and a program named from no folder is looked up wherever `co page` started.
#[test]
fn the_page_s_speech_program_is_named_by_full_paths_and_its_sum() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    let read = |speech: &str| {
        fs::write(
            folder.path().join("page.toml"),
            format!("unnamed = []\n{speech}"),
        )
        .expect("the file");
        Speech::of(&build)
    };
    let sum = "a".repeat(64);
    let speech = |program: &str, model: &str, sandbox: &str| {
        read(&format!(
            "[speech]\nprogram = {program:?}\nsum = {sum:?}\nmodel = {model:?}\nsandbox = {sandbox:?}\nsandbox_sum = {sum:?}\n"
        ))
    };
    assert_eq!(read("").expect("the settings read"), None);
    let named = speech("/opt/speech", "/opt/model.gguf", "/opt/speech.sb")
        .expect("the settings read");
    let named = named.expect("a program");
    assert_eq!(
        (
            named.program.to_str(),
            named.sum.to_string(),
            named.model.to_str(),
            named.sandbox.to_str(),
            named.sandbox_sum.to_string()
        ),
        (
            Some("/opt/speech"),
            sum.clone(),
            Some("/opt/model.gguf"),
            Some("/opt/speech.sb"),
            sum.clone()
        )
    );
    assert_eq!(named.idle, Speech::IDLE);
    let idle = read(&format!(
        "[speech]\nprogram = \"/opt/speech\"\nsum = {sum:?}\nmodel = \"/m\"\nsandbox = \"/s\"\nsandbox_sum = {sum:?}\nidle = \"5s\"\n"
    ));
    assert_eq!(
        idle.expect("the settings read").map(|speech| speech.idle),
        Some(Duration::from_secs(5))
    );
    for refused in [
        speech("speech", "/opt/model.gguf", "/opt/speech.sb"),
        speech("/opt/speech", "model.gguf", "/opt/speech.sb"),
        speech("/opt/speech", "/opt/model.gguf", "speech.sb"),
        read(&format!(
            "[speech]\nprogram = \"/opt/speech\"\nsum = \"abc\"\nmodel = \"/m\"\nsandbox = \"/s\"\nsandbox_sum = {sum:?}\n"
        )),
    ] {
        assert!(
            matches!(refused, Err(ConfigError::Toml { .. })),
            "{refused:?}"
        );
    }
}

/// Break: read a login, a host or a header's name as it comes, and a page opens to whoever sends none.
#[test]
fn the_page_s_site_names_its_owner_and_the_proxy_s_headers() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    let read = |site: &str| {
        fs::write(
            folder.path().join("page.toml"),
            format!("unnamed = []\n{site}"),
        )
        .expect("the file");
        Site::of(&build)
    };
    let site = |host: &str, owner: &str, asked: &str, login: &str, outside: &str| {
        read(&format!(
            "[site]\nhost = {host:?}\nowner = {owner:?}\nasked = {asked:?}\nlogin = {login:?}\noutside = {outside:?}\n"
        ))
    };
    let (host, owner) = ("mac.example:8443", "ada@example");
    let (asked, login, outside) = ("Proxy-Host", "Proxy-Login", "Proxy-Outside");
    assert_eq!(read("").expect("the settings read"), None);
    assert_eq!(
        site(host, owner, asked, login, outside).expect("the settings read"),
        Some(Site {
            host: id(host),
            owner: id(owner),
            asked: id(asked),
            login: id(login),
            outside: id(outside),
            sign_in: None,
        })
    );
    for refused in [
        site("", owner, asked, login, outside),
        site("https://mac.example", owner, asked, login, outside),
        site(host, "", asked, login, outside),
        site(host, "ada example", asked, login, outside),
        site(host, owner, "", login, outside),
        site(host, owner, asked, "", outside),
        site(host, owner, asked, login, ""),
        site(host, owner, asked, login, "Proxy-Outside:"),
        read("[site]\nhost = \"mac.example\"\n"),
    ] {
        assert!(
            matches!(refused, Err(ConfigError::Toml { .. })),
            "{refused:?}"
        );
    }
}

/// Breaks, each in turn: name `https` for a `localhost` name, and its owner can't sign in there; or `http` for a host that
/// only begins or ends like one, and what the owner sends goes over the network unsealed.
#[test]
fn a_page_on_this_machine_alone_goes_without_https() {
    let origin = |host: &str| host.parse::<SiteName>().expect("a host").origin();
    for here in [
        "localhost",
        "localhost:8444",
        "co.localhost:8444",
        "Co.LocalHost",
    ] {
        assert_eq!(origin(here), format!("http://{here}"));
    }
    for away in [
        "mac.example:8444",
        "localhost.example",
        "notlocalhost",
        "127.0.0.1:8444",
    ] {
        assert_eq!(origin(away), format!("https://{away}"));
    }
}

/// Breaks, each in turn: take `known = 0`, and whoever once signed in needs no proof; take a known browser that shows
/// more than a new one; count the providers alone, and one provider with a passkey is refused; or take an address with a
/// login in it, whose host is the text after the `@`. Or take a provider that says nothing of its nonce for one that sends
/// none.
#[test]
fn the_page_s_site_says_how_many_proofs_open_it_and_who_vouches() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    const SITE: &str = "unnamed = []\n[site]\nhost = \"mac.example\"\nowner = \"ada@example\"\nasked = \"Host\"\n\
                        login = \"Proxy-Login\"\noutside = \"Proxy-Outside\"\n";
    let sign_in = |new: usize, known: usize, provider: &str| {
        let text =
            format!("{SITE}[site.sign_in]\nnew = {new}\nknown = {known}\n{provider}");
        fs::write(folder.path().join("page.toml"), text).expect("the file");
        Site::of(&build).map(|site| site.expect("a site").sign_in.expect("a sign-in"))
    };
    let provider = |id: &str, token: &str| {
        format!(
            "[site.sign_in.providers.{id}]\nname = \"Example\"\nissuer = \"https://id.example\"\n\
             authorize = \"https://id.example/o/v2/auth\"\ntoken = {token:?}\nclient = \"12-ab.id.example\"\n"
        )
    };
    const TOKEN: &str = "https://id.example/token";
    let one = provider("example", TOKEN);

    let read = sign_in(2, 1, &one).expect("the settings read");
    assert_eq!((read.new, read.known), (2, 1));
    let vouches = &read.providers[&id::<ProviderId>("example")];
    assert_eq!(&*vouches.token, TOKEN);
    assert_eq!((vouches.shows, vouches.nonce), (None, true));
    let read = sign_in(2, 1, &format!("{one}shows = \"email\"\nnonce = false\n"))
        .expect("the settings read");
    let vouches = &read.providers[&id::<ProviderId>("example")];
    assert_eq!((vouches.shows, vouches.nonce), (Some(Shows::Email), false));
    assert_eq!(
        sign_in(1, 1, "").expect("a passkey alone").providers.len(),
        0
    );
    assert_eq!(
        Site::of(&build)
            .expect("the settings read")
            .expect("a site")
            .hosts()
            .internet,
        None
    );
    sign_in(1, 1, "internet = \"mac.example:10000\"\n").expect("the settings read");
    let hosts = Site::of(&build)
        .expect("the settings read")
        .expect("a site")
        .hosts();
    assert_eq!(&**hosts.at(Way::Inside).expect("a host"), "mac.example");
    assert_eq!(
        &**hosts.at(Way::Internet).expect("a host"),
        "mac.example:10000"
    );

    for (new, known) in [(0, 0), (1, 0), (1, 2), (3, 1)] {
        let refused = sign_in(new, known, &one);
        assert!(
            matches!(refused, Err(ConfigError::Toml { .. })),
            "{new} {known}: {refused:?}"
        );
    }
    for token in [
        "http://id.example/token",
        "https://",
        "https:///token",
        "https://id.example@other.example/token",
        "https://id.example/token?a=b",
        "https://id.example/to\"ken",
        "https://id.example/to\nken",
    ] {
        let refused = sign_in(2, 1, &provider("example", token));
        assert!(
            matches!(refused, Err(ConfigError::Toml { .. })),
            "{token:?}: {refused:?}"
        );
    }
    let refused = sign_in(2, 1, &provider("Example", TOKEN));
    assert!(
        matches!(refused, Err(ConfigError::Toml { .. })),
        "{refused:?}"
    );
}

/// git, whose origin's main holds one text of `page.toml`.
struct OriginMain(&'static str);

impl CommandRunner for OriginMain {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        assert_eq!(
            command.argv(),
            ["git", "show", "refs/remotes/origin/main:./page.toml"]
        );
        Ok(Done {
            program: "git".to_owned(),
            code: Some(0),
            signal: None,
            stdout: self.0.into(),
            stderr: Vec::new(),
        })
    }
}

/// Break: read the working tree, and whoever writes there names who vouches for the owner.
#[test]
fn who_vouches_for_the_owner_is_read_from_origin_s_main() {
    let folder = tempfile::tempdir().expect("a folder");
    fs::write(folder.path().join("page.toml"), "unnamed = []\n[site]\n")
        .expect("the file");
    let site = Site::on_main(&Build::at(folder.path()), &OriginMain("unnamed = []"));
    assert_eq!(site.expect("the settings read"), None);
}

/// Without its list the page shows nothing. Break: read a missing file as an empty list.
#[test]
fn a_missing_or_broken_list_is_refused() {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    assert!(matches!(
        PageList::of(&build),
        Err(ConfigError::Read { .. })
    ));
    for text in [
        "unnamed = [",
        "",
        "unnamed = [\"T-8\"]",
        "unnamed = [\"T-0008/\"]",
        "unnamed = [\"P-0009\"]",
        "unnamed = [\"http://github.com/acme/shop/pull/70\"]",
        "unnamed = []\nshown = []",
        "unnamed = []\n[versions]\nrepository = \"acme/deployment\"",
        "unnamed = []\nplatforms = \"x\"",
    ] {
        fs::write(folder.path().join("page.toml"), text).expect("the file");
        assert!(
            matches!(PageList::of(&build), Err(ConfigError::Toml { .. })),
            "{text}"
        );
    }
}

/// Break: keep a mark that turns the text around it, join the lines, or judge the words alone and not their shapes.
#[test]
fn a_passage_keeps_its_lines_and_no_hidden_mark() {
    let screen = screen();
    let shown = |text: &str| Passage::of(text, &[], &screen, &[]).map(String::from);
    let text = "- a\n  - b\tc\n\n```\nd\n```";
    assert_eq!(shown(text), Ok(text.to_owned()));
    assert_eq!(shown("a\u{202e}b\r\nc\u{1b}[31md"), Ok("ab\ncd".to_owned()));
    assert_eq!(shown("see task\n8"), Err(Held::Unnamed));
    assert_eq!(
        shown("Write to\nsomebody@example.com first."),
        Err(Held::Mail)
    );
    assert_eq!(shown("a\u{200b}"), Ok("a".to_owned()));
    let read: Result<Passage, _> = serde_json::from_str("\"a\\u202eb\"");
    assert!(read.is_err());
}

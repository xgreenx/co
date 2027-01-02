//! co-callers' suite: a change of a small program, and the ways from it up to the commands, hooks, duties and files that
//! reach it.

mod affected;
mod answered;
mod checkout;
mod code;
mod compiled;
mod contracts;
mod copies;
mod doors;
mod fetched;
mod flows;
mod form;
mod free;
mod guards;
mod holes;
mod last_build;
mod lints;
mod loaded;
mod older;
mod opens;
mod own_tests;
mod packages;
mod page;
mod readers;
mod reads;
mod remarks;
#[cfg(target_os = "macos")]
mod sandbox;
mod scriptlints;
mod sent;
mod solidity;
mod suites;
mod uses;
mod versions;
mod words;

use co_callers::{
    Answer,
    Brought,
    BuildError,
    Changed,
    Count,
    Entries,
    Index,
    Kind,
    Namer,
    NoIndex,
    Reading,
    Shelf,
    Source,
    TraceShelf,
    WIDE,
    Way,
    Why,
};
use co_core::{
    Sha,
    System,
};
use code::{
    LIB,
    Name,
    Post,
    TESTS,
    scip,
};
use jiff::Timestamp;
use serde::Deserialize;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io::{
        self,
        Read as _,
    },
    path::PathBuf,
    sync::LazyLock,
    time::{
        Duration,
        SystemTime,
    },
};

/// No folder.
pub(crate) const NOWHERE: &str = "/nowhere";

/// The clippy that reads the code of these tests: the one that `TESTED_CLIPPY` names as they are built, else what `cargo build --release`
/// makes in its folder.
pub(crate) static CLIPPY: LazyLock<PathBuf> = LazyLock::new(|| {
    let made = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../clippy/1.101.0/target/release/co-clippy"
    );
    let clippy = PathBuf::from(option_env!("TESTED_CLIPPY").unwrap_or(made));
    assert!(
        clippy.is_file(),
        "no clippy at {}. Build it: `rustup toolchain install 1.101.0 --profile minimal --component rustc-dev,llvm-tools`, \
         `sh clippy/fetch.sh 1.101.0`, then `cargo build --release --locked` in clippy/1.101.0",
        clippy.display()
    );
    clippy
});

/// A way as a test reads it.
trait Told {
    /// The way in one line: its entry point, then its callers from the changed name on, an unsure one with a `?`.
    fn told(&self) -> String;
}

impl Told for Way {
    fn told(&self) -> String {
        let through: Vec<String> = self
            .through
            .iter()
            .map(|step| format!("{}{}", step.name, if step.unsure { "?" } else { "" }))
            .collect();
        let tested = if self.tested { "" } else { ", untested" };
        format!(
            "{:?} {}{tested}: {}",
            self.entry.kind,
            self.entry.name,
            through.join(" < ")
        )
    }
}

/// The one changed name of `changed`, with its ways.
fn only(changed: Vec<Changed>) -> (String, Vec<String>) {
    let [changed] = <[Changed; 1]>::try_from(changed).expect("one changed name");
    (changed.name, changed.ways.iter().map(Way::told).collect())
}

#[test]
fn a_change_leads_up_to_the_command_and_the_duty() {
    let (name, ways) = only(Post::new().changed(&[("    1;", "    4;")]));
    assert_eq!(name, "size");
    assert_eq!(
        ways,
        [
            "Command send: checked < deliver < SendArgs::run",
            "Duty the drill, untested: checked < deliver < Drill::pass",
        ]
    );
}

#[test]
fn a_command_goes_by_its_own_name_and_a_hook_by_its_rule() {
    let (_, ways) = only(Post::new().changed(&[("    Box::<", "    let _ = Box::<")]));
    assert_eq!(
        ways,
        [
            "Command look, untested: WatchArgs::run",
            "Hook hook before-stop, untested: StopArgs::run",
        ]
    );
}

#[test]
fn a_call_through_a_trait_is_unsure() {
    let (name, ways) = only(Post::new().changed(&[("        2;", "        5;")]));
    assert_eq!(name, "Post::carry");
    assert_eq!(
        ways,
        [
            "Command look, untested: Carries::carry? < listed < WatchArgs::run",
            "Hook hook before-stop, untested: Carries::carry? < listed < StopArgs::run",
        ]
    );
}

#[test]
fn what_another_repository_calls_is_reached_from_who_names_the_type() {
    let (name, ways) = only(Post::new().changed(&[("        3;", "        6;")]));
    assert_eq!(name, "Settings::from_str");
    assert_eq!(ways, ["FileForm read_settings, untested: read_settings?"]);
}

#[test]
fn a_changed_constant_reaches_who_reads_it() {
    let (name, ways) = only(Post::new().changed(&[("u32 = 3", "u32 = 4")]));
    assert_eq!(name, "LIMIT");
    assert_eq!(ways[0], "Command send: deliver < SendArgs::run");
}

#[test]
fn a_changed_entry_point_is_its_own_way() {
    let changed = Post::new().changed(&[(
        "fn run() {\n        deliver();",
        "fn run() {\n        deliver();\n        7;",
    )]);
    let (name, ways) = only(changed);
    assert_eq!(name, "SendArgs::run");
    assert_eq!(ways, ["Command send: "]);
}

#[test]
fn a_comment_changes_nothing() {
    assert_eq!(
        Post::new().changed(&[("Says it once", "Says it twice")]),
        []
    );
}

#[test]
fn a_new_function_is_reached_from_its_new_callers() {
    let post = Post::new();
    let new = "    fresh();\n}\n\nfn fresh() {\n    fresher();\n}\n\nfn fresher() {\n    8;\n}\n";
    let names: &[Name] = &[
        ("    fresh();", "fresh().", None),
        ("fn fresh()", "fresh().", Some("fn fresh()")),
        ("    fresher();", "fresher().", None),
        ("fn fresher()", "fresher().", Some("fn fresher()")),
    ];
    let changed = post.changed_with(&[("    1;\n}\n", new)], names);
    let fresh = changed
        .iter()
        .find(|changed| changed.name == "fresh")
        .expect("it is told");
    assert_eq!(
        fresh.ways[0].told(),
        "Command send: size < checked < deliver < SendArgs::run"
    );
    assert_eq!(fresh.at.line, fresh.ways[0].through[0].at.line + 3);
    let fresher = changed
        .iter()
        .find(|changed| changed.name == "fresher")
        .expect("it is told");
    assert_eq!(
        fresher.ways[0].told(),
        "Command send: fresh < size < checked < deliver < SendArgs::run"
    );
}

#[test]
fn a_new_duty_is_an_entry_point() {
    let duty = "pub struct Sweep {}\n\nimpl Duty for Sweep {\n    fn pass() {\n        1;\n    }\n}\n\nfn listed";
    let changed = Post::new().changed_with(
        &[("fn listed", duty)],
        &[
            ("struct Sweep", "Sweep#", Some("pub struct Sweep")),
            (
                "    fn pass() {\n        1;",
                "impl#[Sweep][Duty]pass().",
                Some("    fn pass() {\n        1;"),
            ),
        ],
    );
    let pass = changed.iter().find(|one| one.name == "Sweep::pass");
    let ways = &pass.expect("it is told").ways;
    assert_eq!(
        ways.iter().map(Way::told).collect::<Vec<_>>(),
        ["Duty Sweep, untested: "]
    );
}

#[test]
fn a_call_that_is_taken_out_leads_nowhere() {
    let changed =
        Post::new().changed(&[("    checked();\n", "    9;\n"), ("    1;", "    4;")]);
    let size = changed
        .iter()
        .find(|changed| changed.name == "size")
        .expect("it is told");
    assert_eq!(size.ways, []);
}

#[test]
fn the_body_of_each_function_on_a_way_is_told() {
    let post = Post::new();
    let new = "    fresh();\n}\n\n/// New.\n#[inline]\nfn fresh() {\n    8;\n}\n";
    let names: &[Name] = &[
        ("    fresh();", "fresh().", None),
        ("fn fresh()", "fresh().", Some("/// New.")),
    ];
    let changed = post.changed_with(&[("    1;\n}\n", new)], names);
    let fresh = changed
        .iter()
        .find(|changed| changed.name == "fresh")
        .expect("it is told");
    let text = post.text();
    let lines = |body: &std::ops::Range<u32>| -> Vec<&str> {
        let (first, end) = (body.start as usize, body.end as usize);
        text.lines().skip(first - 1).take(end - first).collect()
    };
    assert_eq!(
        lines(&fresh.body),
        ["/// New.", "#[inline]", "fn fresh() {", "    8;", "}"]
    );
    let through = &fresh.ways[0].through;
    assert_eq!(
        lines(&through[0].body),
        ["fn size() {", "    fresh();", "}"]
    );
    assert_eq!(
        lines(&through[1].body),
        ["fn checked() {", "    size();", "}"]
    );
}

/// Its old body stays, under another name.
#[test]
fn a_function_that_moves_and_leaves_its_body_is_one_change() {
    let post = Post::new();
    let changed = post.changed_with(
        &[
            ("fn checked() {", "fn other() {"),
            (
                "fn listed() {",
                "fn checked() {\n    3;\n}\n\nfn listed() {",
            ),
        ],
        &[
            ("fn other()", "other().", Some("fn other()")),
            ("fn checked()", "checked().", Some("fn checked()")),
        ],
    );
    let checked: Vec<&Changed> =
        changed.iter().filter(|one| one.name == "checked").collect();
    let line = post
        .text()
        .lines()
        .position(|line| line == "fn checked() {");
    let line = u32::try_from(line.expect("it stands there") + 1).expect("a line");
    assert_eq!(
        checked.iter().map(|one| one.at.line).collect::<Vec<_>>(),
        [line]
    );
}

#[test]
fn a_function_that_moves_keeps_its_callers() {
    let body = "fn size() {\n    1;\n}\n\n";
    let moved = format!("{body}fn read_settings");
    let changed = Post::new().changed_with(
        &[(body, ""), ("fn read_settings", &moved)],
        &[("fn size()", "size().", Some("fn size()"))],
    );
    let (name, ways) = only(changed);
    assert_eq!(name, "size");
    assert_eq!(ways[0], "Command send: checked < deliver < SendArgs::run");
}

#[test]
fn the_places_are_those_of_the_head() {
    let post = Post::new();
    let changed = post.changed(&[
        (
            "#[derive(Parser)]\n",
            "// One.\n// Two.\n#[derive(Parser)]\n",
        ),
        ("    1;", "    4;"),
    ]);
    let before = post.index.clone();
    let plain = {
        let post = Post::new();
        post.changed(&[("    1;", "    4;")])
    };
    assert_eq!(before.commit(), &post.base);
    assert_eq!(changed[0].at.line, plain[0].at.line + 2);
    assert_eq!(
        changed[0].ways[0].entry.at.line,
        plain[0].ways[0].entry.at.line + 2
    );
    assert_eq!(
        changed[0].ways[0].through[0].at.line,
        plain[0].ways[0].through[0].at.line + 2
    );
    assert_eq!(changed[0].at.file, LIB);
}

#[test]
fn what_others_changed_before_the_base_is_not_told() {
    let post = Post::new();
    let base = post.change(&[
        ("u32 = 3", "u32 = 4"),
        ("#[derive(Parser)]\n", "// One.\n#[derive(Parser)]\n"),
    ]);
    let head = post.change(&[("    1;", "    4;")]);
    let reaches = post.reaches(&base, head.clone());
    assert_eq!(&reaches.index, &head);
    let (name, ways) = only(reaches.changed);
    assert_eq!(name, "size");
    assert_eq!(ways.len(), 2);
}

/// They stand in one block of lines for git.
#[test]
fn a_function_that_another_change_added_beside_the_own_one_is_not_told() {
    let post = Post::new();
    let beside = |name: &str| format!("fn {name}() {{\n    8;\n}}\n\nfn size() {{");
    let base = post.change_with(
        &[("fn size() {", &beside("merged"))],
        &[("fn merged()", "merged().", Some("fn merged()"))],
    );
    let head = post.change_with(
        &[("fn size() {", &beside("fresh"))],
        &[("fn fresh()", "fresh().", Some("fn fresh()"))],
    );
    let changed = post.reaches(&base, head).changed;
    let names: Vec<&str> = changed
        .iter()
        .map(|changed| changed.name.as_str())
        .collect();
    assert_eq!(names, ["fresh"]);
}

/// The clone's settings may name one for each file that a branch's attributes choose.
#[test]
fn a_change_is_read_without_a_program_of_the_clone() {
    let post = Post::new();
    post.write(".gitattributes", "*.rs diff=other\n");
    post.git(&["config", "diff.other.textconv", "touch started; cat"]);
    let head = post.change(&[("    1;", "    4;")]);
    assert_eq!(only(post.reaches(&post.base, head).changed).0, "size");
    assert!(!post.has("started"), "it started the clone's program");
}

#[test]
fn an_index_is_the_same_once_it_was_written_and_read() {
    let index = Post::new().index;
    let written = index.written().expect("written");
    assert_eq!(Index::read(written.as_slice()).expect("read"), index);
}

/// Breaks: hold the whole text of an index before any of it is parsed.
#[test]
fn an_index_is_parsed_as_it_is_read() {
    let mut rest = io::repeat(b' ').take(1 << 20);
    let refused = Index::read(b"{]".chain(&mut rest)).expect_err("no index");
    assert!(refused.is_syntax(), "{refused}");
    assert_eq!(rest.limit(), 1 << 20, "it read on behind the fault");
}

#[test]
fn a_file_that_breaks_off_is_no_index() {
    let (whole, post) = (scip(), Post::new());
    let cut = post.indexed(&post.base, &whole[..whole.len() - 3]);
    assert!(matches!(cut, Err(BuildError::Scip(_))), "{cut:?}");
}

#[test]
fn a_repository_without_settings_has_its_commands_as_entry_points() {
    let post = Post::new();
    let bare = post.without_rules();
    let head = post.change(&[("    1;", "    4;")]);
    let reaches = post.reaches(&bare, head);
    assert_eq!(
        only(reaches.changed).1,
        ["Command send: checked < deliver < SendArgs::run"]
    );
}

#[test]
fn the_kinds_have_the_names_the_settings_use() {
    for (kind, name) in [
        (Kind::FileForm, "\"file-form\""),
        (Kind::Button, "\"button\""),
    ] {
        assert_eq!(serde_json::to_string(&kind).expect("written"), name);
    }
}

/// Break: answer by the index of the base.
#[test]
fn a_shelf_answers_by_the_index_of_the_head_alone() {
    let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    let head = post.change(&[("    1;", "    4;")]);
    let asked = post.asked(&post.base, &head);
    let answer = || {
        shelf
            .reaches(&asked, &System::default())
            .expect("an answer")
    };
    shelf.keep(&post.index, None).expect("kept");
    let none = |why| Answer::NoIndex {
        head: head.clone(),
        why,
    };
    assert_eq!(answer(), none(None));

    let why = Why::Hindered("it does not compile".to_owned());
    let never = NoIndex::Never(why.clone());
    shelf.keep_none(&head, None, never).expect("kept");
    assert_eq!(answer(), none(Some(why)));
    let not_now = NoIndex::NotNow {
        why: "the disk is full".to_owned(),
        again: "2026-12-17T10:00:00Z".parse().expect("a time"),
    };
    shelf.keep_none(&head, None, not_now).expect("kept");
    let why = "the disk is full; the next try is at 2026-12-17T10:00:00Z".to_owned();
    assert_eq!(answer(), none(Some(Why::Hindered(why))));

    shelf.keep(&post.index_now(&head), None).expect("kept");
    let Answer::Reaches(reaches) = answer() else {
        panic!("it has an index");
    };
    assert_eq!(reaches.index, head);
    assert_eq!(only(reaches.changed).0, "size");
}

/// The fields of a commit's note that a program reads which knows nothing of a lost reading.
#[derive(Debug, PartialEq, Deserialize)]
struct NoteBefore {
    tries: u32,
    reading: Reading,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum WrittenBefore {
    V1(NoteBefore),
}

/// Breaks: store a lost reading in a form that an earlier program does not read; take one that the commit may have caused for
/// lost; or leave the index of a commit as it is whose next reading was lost, though the cause is gone.
#[test]
fn a_lost_reading_is_told_from_any_other() {
    let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    let [lost, other] = ["b", "c"].map(|name| name.repeat(40).parse().expect("a commit"));
    let now = Timestamp::UNIX_EPOCH;
    let again = now + Duration::from_secs(60 * 60);
    let not_now = NoIndex::NotNow {
        why: "the machine was lost".to_owned(),
        again,
    };
    let indexed = post.index.commit();
    shelf.keep(&post.index, None).expect("kept");
    for commit in [&lost, indexed] {
        let loss = shelf.loss(commit, now).expect("a look");
        assert_eq!(loss.again, Some(again));
        let of = (commit, None);
        shelf.keep_lost(of, not_now.clone(), loss).expect("kept");
    }
    shelf
        .keep_none(&other, None, not_now.clone())
        .expect("kept");
    let due = || {
        [&lost, indexed, &other]
            .map(|commit| shelf.is_due(commit, None, now).expect("a look"))
    };
    assert_eq!(due(), [false; 3]);
    shelf.ended_well().expect("kept");
    assert_eq!(due(), [true, true, false]);
    assert!(shelf.holds(indexed).expect("a look"));

    let note = shelf.note(&lost).expect("a look").expect("a note");
    assert!(note.lost.is_some());
    let line = note.written().expect("a line");
    let WrittenBefore::V1(before) = serde_json::from_slice(&line).expect("it reads");
    let reading = Reading::None(not_now);
    assert_eq!(before, NoteBefore { tries: 1, reading });
    let note = shelf.note(&other).expect("a look").expect("a note");
    let line = String::from_utf8(note.written().expect("a line")).expect("a text");
    assert!(!line.contains("lost\":"), "{line}");
}

#[test]
fn each_direct_caller_is_told_though_two_lead_to_one_command() {
    let twice = (
        "        deliver();\n    }\n}\n\npub struct Watch",
        "        deliver();\n        size();\n    }\n}\n\npub struct Watch",
    );
    let changed = Post::new().changed_with(
        &[twice, ("    1;", "    4;")],
        &[("        size();", "size().", None)],
    );
    let size = changed
        .iter()
        .find(|changed| changed.name == "size")
        .expect("it is told");
    let callers: Vec<(&str, Option<String>)> = size
        .callers
        .iter()
        .map(|caller| {
            (
                caller.step.name.as_str(),
                caller.way.as_ref().map(Way::told),
            )
        })
        .collect();
    let command = |through: &str| Some(format!("Command send: {through}"));
    assert_eq!(
        callers,
        [
            ("SendArgs::run", command("SendArgs::run")),
            ("checked", command("checked < deliver < SendArgs::run")),
        ]
    );
    assert_eq!(size.above, 4);
}

/// The entry points that a change reaches, as a test reads them.
trait Traced {
    /// Each entry point with the changed names it has a trace to, and how many it reaches beside them.
    fn traced(&self) -> Vec<(String, Vec<String>, usize)>;
}

impl Traced for Entries<'_> {
    fn traced(&self) -> Vec<(String, Vec<String>, usize)> {
        let of = self.of.iter().map(|one| {
            let to = one
                .traces
                .iter()
                .map(|trace| trace.to.name.clone())
                .collect();
            (one.entry.name.clone(), to, one.others)
        });
        of.collect()
    }
}

#[test]
fn each_entry_point_is_told_once_with_a_trace_to_each_changed_name() {
    let post = Post::new();
    let new = "    1;\n}\n\nfn fresh() {\n    7;\n}\n";
    let watch = (
        "        listed();\n    }\n}\n\npub struct Stop",
        "        listed();\n        fresh();\n    }\n}\n\npub struct Stop",
    );
    let head = post.change_with(
        &[("    1;\n}\n", new), ("u32 = 3", "u32 = 4"), watch],
        &[
            ("        fresh();", "fresh().", None),
            ("fn fresh()", "fresh().", Some("fn fresh()")),
        ],
    );
    let reaches = post.reaches(&post.base, head);

    let all = reaches.entries(&[]);
    let names = |names: &[&str]| -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    };
    assert_eq!(
        all.traced(),
        [
            ("look".to_owned(), names(&["WatchArgs::run", "fresh"]), 0),
            ("send".to_owned(), names(&["LIMIT"]), 0),
            ("the drill".to_owned(), names(&["LIMIT"]), 0),
        ]
    );
    assert_eq!((all.wide.len(), all.elsewhere), (0, 0));

    let marked = reaches.entries(&names(&["fresh"]));
    assert_eq!(marked.traced(), [("look".to_owned(), names(&["fresh"]), 1)]);
    assert_eq!(marked.elsewhere, 2);
}

#[test]
fn a_name_that_many_entry_points_reach_has_no_trace_unless_it_is_marked() {
    let post = Post::new();
    let head = post.change(&[("    1;", "    4;")]);
    let mut reaches = post.reaches(&post.base, head);
    let ways = &mut reaches.changed[0].ways;
    let way = ways[0].clone();
    ways.extend((0..WIDE).map(|n| {
        let mut other = way.clone();
        other.entry.name = format!("command {n}");
        other
    }));

    let all = reaches.entries(&[]);
    assert_eq!((all.of.len(), all.elsewhere), (0, WIDE + 2));
    assert_eq!(all.wide, [(&reaches.changed[0], WIDE + 2)]);
    let marked = reaches.entries(&["size".to_owned()]);
    assert_eq!((marked.of.len(), marked.wide.len()), (WIDE + 2, 0));
}

/// Break: answer by an index that a member made as by one of a run.
#[test]
fn an_answer_says_who_made_its_index() {
    let post = Post::new();
    let head = post.change(&[("    1;", "    4;")]);
    let state = tempfile::tempdir().expect("a folder");
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    shelf.keep(&post.index_now(&head), None).expect("kept");
    for (shelf, source) in [
        (shelf.clone(), Source::Run),
        (shelf.by_hand(), Source::Member),
    ] {
        match shelf.reaches(&post.asked(&post.base, &head), &System::default()) {
            Ok(Answer::Reaches(reaches)) => assert_eq!(reaches.source, source),
            other => panic!("no answer: {other:?}"),
        }
    }
}

/// Breaks: read what another program made, or leave it there; let one that an open request needs go by its age or its size,
/// its head or the commit that it is compared with, or the newest of main; or keep the others past the days or the room.
#[test]
fn a_shelf_keeps_what_is_needed_and_the_last_days_within_its_room() {
    let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    let commits: Vec<Sha> = (1..=8)
        .map(|n| post.change(&[("    size();\n", &format!("    size();\n    {n};\n"))]))
        .collect();
    let [main, base, head, old, large, older, newer, newest] = commits.as_slice() else {
        panic!("eight")
    };
    for commit in &commits {
        let of_head = (commit == head).then_some(base);
        let index = post.indexed(commit, &scip()).expect("an index");
        shelf.keep(&index, of_head).expect("kept");
    }
    shelf.keep_main(main).expect("kept");
    let folder = state.path().join("indexes/a/post");
    let names = || -> BTreeSet<String> {
        let files = std::fs::read_dir(&folder).expect("the folder");
        files
            .map(|file| file.expect("a file").file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .collect()
    };
    let name = |commit: &Sha| -> String {
        let mut names = names().into_iter();
        names
            .find(|name| name.starts_with(commit.as_str()))
            .expect("it is kept")
    };
    let file = |commit: &Sha| {
        let path = folder.join(name(commit));
        let file = std::fs::File::options().write(true).open(path);
        file.expect("it is kept")
    };
    let hour = Duration::from_secs(3600);
    for (commit, age) in [
        (main, 200 * hour),
        (base, 200 * hour),
        (head, 200 * hour),
        (old, 97 * hour),
        (large, 9 * hour),
        (older, 10 * hour),
        (newer, 3 * hour),
        (newest, hour),
    ] {
        // Together they take more than all may, and so with each that is older; one of the two is needed.
        for (one, megabytes) in [(base, 200), (large, 100)] {
            if commit == one {
                file(commit).set_len(megabytes << 20).expect("grown");
            }
        }
        file(commit)
            .set_modified(SystemTime::now() - age)
            .expect("set back");
    }
    let maker = name(main).replace(main.as_str(), "");
    for left in ["3.gz", "0123456789abcdef.gz"] {
        let path = folder.join(format!("{}.{left}", post.base));
        std::fs::write(path, "of another program").expect("written");
        assert!(!shelf.holds(&post.base).expect("a look"));
    }
    std::fs::write(folder.join("missing.json"), "{}").expect("written");
    for left in ["branches", "heads"] {
        std::fs::create_dir(folder.join(left)).expect("a folder");
        std::fs::write(folder.join(left).join("one.3.gz"), "").expect("written");
    }

    shelf
        .keep_only(&[head.clone()].into(), &BTreeMap::new())
        .expect("kept");
    let mut stay: BTreeSet<String> = [main, base, head, newer, newest]
        .map(|commit| format!("{commit}{maker}"))
        .into();
    stay.insert("main.json".to_owned());
    assert_eq!(names(), stay);
}

/// Breaks: say that a change brings nothing since it touched no code from another commit; wait for a build of it that never
/// comes; read it again where it is compared with the same one; or take the word on it for git's.
#[test]
fn a_head_that_touched_no_code_did_so_from_one_commit() {
    let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    let head = post.change(&[("    1;", "    4;")]);
    let older = "a".repeat(40).parse::<Sha>().expect("a commit");
    let untouched = NoIndex::Never(Why::Untouched);
    shelf
        .keep_none(&head, Some(&post.base), untouched)
        .expect("kept");
    let brings = |base| {
        let asked = post.asked(base, &head);
        shelf
            .brings(&asked, &[LIB].into(), &System::default())
            .expect("an answer")
    };
    assert_eq!(brings(&post.base), Brought::Nothing);
    let Brought::Not { why, by_change } = brings(&older) else {
        panic!("another commit")
    };
    assert!(why.contains("changes no code since"), "{why}");
    assert!(!by_change);
    let now = Timestamp::UNIX_EPOCH;
    let is_due = |base| shelf.is_due(&head, base, now).expect("a look");
    let bases = [Some(&post.base), Some(&older), None];
    assert_eq!(bases.map(is_due), [false, true, true]);
    assert!(!shelf.change_waits(&head).expect("a look"));
    // Git finds code in it now.
    let asked = post.asked(&post.base, &head);
    let why = shelf.why_none(&asked, &System::default());
    assert_eq!(why.expect("a look"), None);
}

/// Breaks: pass over a change of a setting where the commit that it starts from lacks a part, which it may bring; or ask one
/// shelf alone for that commit, where a stranger's change starts from main and a pointed one from its own.
#[test]
fn a_setting_counts_as_code_where_its_start_was_read_in_part() {
    let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    post.write("Cargo.toml", "# another\n");
    let head = post.commit();
    let asked = post.asked(&post.base, &head);
    let whys = || {
        [&shelf, &shelf.stranger_s(7), &shelf.pointed()]
            .map(|shelf| shelf.why_none(&asked, &System::default()).expect("a look"))
    };
    let untouched = Some(Why::Untouched);
    assert_eq!(whys(), [(); 3].map(|()| untouched.clone()));
    let text = format!(
        r#"{{"commit":"{}","items":[],"files":[],"unread":{{"No Rust":"error"}}}}"#,
        post.base
    );
    let part = Index::read(text.as_bytes()).expect("an index");
    shelf.keep(&part, None).expect("kept");
    assert_eq!(whys(), [None, None, untouched]);
    shelf.pointed().keep(&part, None).expect("kept");
    assert_eq!(whys(), [None, None, None]);
}

/// Breaks: say nothing of a commit that nobody read where main holds no code, a stranger's too; or say it of one that a command
/// pointed at.
#[test]
fn a_main_branch_without_code_speaks_for_the_commits_beside_it() {
    let state = tempfile::tempdir().expect("a folder");
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    let [newest, unknown] =
        ["b", "a"].map(|name| name.repeat(40).parse::<Sha>().expect("a commit"));
    shelf.keep_main(&newest).expect("kept");
    let why = |shelf: &Shelf| shelf.why(&unknown).expect("a look");
    assert_eq!(why(&shelf), None, "main is not read yet");
    let nothing = NoIndex::Never(Why::NoCode);
    shelf.keep_none(&newest, None, nothing).expect("kept");
    let said = [&shelf, &shelf.stranger_s(7), &shelf.pointed()].map(why);
    assert_eq!(said, [Some(Why::NoCode), Some(Why::NoCode), None]);
}

/// Breaks: tell of it in another request, or not in its own; look beside it for the commit that it is compared with; or keep it
/// for an older head or a closed request, or let that commit go.
#[test]
fn a_stranger_s_head_is_read_for_its_own_request_alone() {
    let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    let [older, head] = [4, 5]
        .map(|n| post.change(&[("    size();\n", &format!("    size();\n    {n};\n"))]));
    let newest = "b".repeat(40).parse().expect("a commit");
    shelf.keep_main(&newest).expect("kept");
    shelf.keep(&post.index_now(&post.base), None).expect("kept");
    let stranger_s = shelf.stranger_s(7);
    for commit in [&older, &head] {
        stranger_s
            .keep(&post.index_now(commit), Some(&post.base))
            .expect("kept");
    }

    assert!(!shelf.holds(&head).expect("a look"), "ours");
    let has = |number, commit: &Sha| {
        let telling = shelf.clone().telling(number, commit).expect("a look");
        telling.holds(commit).expect("a look")
    };
    assert_eq!([has(7, &head), has(8, &head)], [true, false]);
    let waits = NoIndex::NotNow {
        why: "later".to_owned(),
        again: Timestamp::MAX,
    };
    shelf.keep_none(&post.base, None, waits).expect("kept");
    let asked = post.asked(&post.base, &head);
    let brought = stranger_s.brings(&asked, &[LIB].into(), &System::default());
    let Ok(Brought::Again(waits)) = brought else {
        panic!("{brought:?}")
    };
    assert!(waits.contains("branch began: later"), "{waits}");

    let base = state.path().join("indexes/a/post");
    let base = std::fs::read_dir(base)
        .expect("the folder")
        .find_map(|file| {
            let path = file.expect("a file").path();
            path.display()
                .to_string()
                .contains(post.base.as_str())
                .then_some(path)
        });
    let base = std::fs::File::options()
        .write(true)
        .open(base.expect("it is kept"));
    base.expect("it opens")
        .set_modified(SystemTime::now() - Duration::from_secs(200 * 3600))
        .expect("set back");
    let none = BTreeSet::new();
    shelf
        .keep_only(&none, &[(7, head.clone())].into())
        .expect("kept");
    let held = [&older, &head].map(|commit| stranger_s.holds(commit).expect("a look"));
    assert_eq!(held, [false, true]);
    assert!(
        shelf.note(&post.base).expect("a look").is_some(),
        "it is compared with it"
    );
    shelf.keep_only(&none, &BTreeMap::new()).expect("kept");
    assert!(!stranger_s.holds(&head).expect("a look"), "it is closed");
}

#[test]
fn every_way_is_kept_and_read_again() {
    let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
    let pr = "https://github.com/a/post/pull/7"
        .parse()
        .expect("a pull request");
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    let kept = TraceShelf::of(state.path(), &pr);
    // Two ways from one command: by `deliver` and past it.
    let by_itself = (
        "        deliver();\n    }\n}\n\npub struct Watch",
        "        deliver();\n        checked();\n    }\n}\n\npub struct Watch",
    );
    let base =
        post.change_with(&[by_itself], &[("        checked();", "checked().", None)]);
    let head = post.change(&[
        ("    1;", "    4;"),
        (
            "    checked();\n    LIMIT",
            "    checked();\n    checked();\n    LIMIT",
        ),
    ]);
    assert_eq!(
        shelf
            .traces(&post.asked(&base, &head), &System::default())
            .expect("a look"),
        None
    );
    shelf.keep(&post.index_now(&head), None).expect("kept");
    let traces = shelf.traces(&post.asked(&post.base, &head), &System::default());
    let traces = traces.expect("an answer").expect("it has an index");

    assert!(kept.read(&head).expect("a look").is_none());
    kept.keep(&traces).expect("kept");
    let traces = kept.read(&head).expect("read").expect("it is kept");
    let mut told: Vec<String> = traces.each("size").map(|way| way.told()).collect();
    told.sort_unstable();
    assert_eq!(
        told,
        [
            "Command send: checked < SendArgs::run",
            "Command send: checked < deliver < SendArgs::run",
            "Duty the drill, untested: checked < deliver < Drill::pass",
        ]
    );
    assert_eq!(traces.count("size"), Count::All(3));
    let shortest = traces.shortest("size");
    let shortest: Vec<String> = shortest.iter().map(|way| way.told()).collect();
    assert_eq!(
        shortest,
        [
            "Command send: checked < SendArgs::run",
            "Duty the drill, untested: checked < deliver < Drill::pass",
        ]
    );
    assert_eq!(kept.newest().expect("read").as_ref(), Some(&traces));
    let written = String::from_utf8(traces.written().expect("written")).expect("text");
    assert!(written.contains(LIB) && !written.contains("crates/post/src/other.rs"));
    let path = state.path().join(format!("traces/a/post/7/{head}.json.gz"));
    assert!(path.exists(), "{}", path.display());
}

#[test]
fn a_loop_is_named_and_gone_through_once() {
    let post = Post::new();
    let head = post.change_with(
        &[
            ("    1;", "    deliver();"),
            ("u32 = 3", "u32 = 4"),
            ("fn deliver() {\n", "fn deliver() {\n    7;\n"),
        ],
        &[("    deliver();\n}", "deliver().", None)],
    );
    let traces = post.traces(&head);
    let mut circle = traces.loops();
    assert_eq!(traces.count("size"), Count::All(2));
    circle.iter_mut().for_each(|names| names.sort_unstable());
    assert_eq!(circle, [["checked", "deliver", "size"]]);
    let mut told: Vec<String> = traces.each("size").map(|way| way.told()).collect();
    told.sort_unstable();
    assert_eq!(
        told,
        [
            "Command send: checked < deliver < SendArgs::run",
            "Duty the drill, untested: checked < deliver < Drill::pass",
        ]
    );
}

/// The code has a test that calls `size`, and hands `Settings` to another repository's function.
#[test]
fn a_trace_holds_the_repository_s_own_code_alone_and_no_test() {
    let post = Post::new();
    let head = post.change(&[("    1;", "    4;"), ("        3;", "        5;")]);
    let traces = post.traces(&head);
    let changed: Vec<&str> = traces.changed().map(|(name, _)| name).collect();
    assert_eq!(changed, ["size", "Settings::from_str"]);
    let ways: Vec<Way> = changed.iter().flat_map(|name| traces.each(*name)).collect();
    assert_eq!(ways.len(), 3);
    for step in ways.iter().flat_map(|way| &way.through) {
        assert_eq!(step.at.file, LIB, "{}", step.name);
    }
    let written = String::from_utf8(traces.written().expect("written")).expect("text");
    assert!(
        written.contains(LIB) && !written.contains(TESTS),
        "{written}"
    );
}

/// Whoever names a type may meet its change, even where it has no function.
#[test]
fn a_changed_type_reaches_who_names_it() {
    let field = (
        "pub struct Settings {}",
        "pub struct Settings {\n    limit: u32,\n}",
    );
    let (name, ways) = only(Post::new().changed_with(
        &[field],
        &[("struct Settings", "Settings#", Some("pub struct Settings"))],
    ));
    assert_eq!(name, "Settings");
    assert_eq!(ways, ["FileForm read_settings, untested: read_settings"]);
    let flag = (
        "pub struct SendArgs {}",
        "pub struct SendArgs {\n    loud: bool,\n}",
    );
    let (name, ways) = only(Post::new().changed_with(
        &[flag],
        &[("struct SendArgs", "SendArgs#", Some("pub struct SendArgs"))],
    ));
    assert_eq!(
        (name.as_str(), ways),
        ("SendArgs", vec!["Command send: ".to_owned()])
    );
}

/// Breaks: see nothing where only the attributes above an item go; or take the item after one that goes whole for changed.
#[test]
fn an_attribute_that_goes_changes_the_item_below_it() {
    let names = |old: &str, new: &str| {
        let changed = Post::new().changed(&[(old, new)]);
        changed.into_iter().map(|one| one.name).collect::<Vec<_>>()
    };
    assert_eq!(names("#[derive(Parser)]\n", ""), ["Cli"]);
    let hook = "pub enum HookArgs {\n    BeforeStop(StopArgs),\n}\n";
    let with = format!("#[derive(Subcommand)]\n{hook}");
    assert_eq!(names(&with, hook), ["HookArgs"]);
    assert!(!names(&format!("{with}\n"), "").contains(&"SendArgs".to_owned()));
}

/// Break: count only the lines that begin as an attribute does as its item's, and see nothing of a change of the others.
#[test]
fn a_line_inside_an_attribute_is_of_the_item_below_it() {
    let names = |old: &str, new: &str| {
        let post = Post::new();
        let wide = post.change(&[(
            "#[derive(Parser)]",
            "#[derive(\n    Parser,\n    Debug,\n)]\n#[must_use]",
        )]);
        let head = post.change(&[(old, new)]);
        let changed = post.reaches(&wide, head).changed;
        changed.into_iter().map(|one| one.name).collect::<Vec<_>>()
    };
    assert_eq!(names("    Debug,\n", "    Clone,\n"), ["Cli"]);
    assert_eq!(names("    Debug,\n", ""), ["Cli"]);
    assert_eq!(names("    Debug,\n", "    Debug,\n    Clone,\n"), ["Cli"]);
    assert_eq!(
        names("#[derive(\n    Parser,\n    Debug,\n)]\n", ""),
        ["Cli"]
    );
}

/// A direct call does not hide those who reach the function by the type, as `parse` does.
#[test]
fn who_names_the_type_is_told_beside_a_direct_call() {
    let post = Post::new();
    let direct = post.change_with(
        &[("    LIMIT;", "    Settings::from_str();")],
        &[(
            "    Settings::from_str();",
            "impl#[Settings][FromStr]from_str().",
            None,
        )],
    );
    let head = post.change(&[("        3;", "        5;")]);
    let reaches = post.reaches(&direct, head);
    let callers = &reaches.changed[0].callers;
    let callers: Vec<(&str, bool)> = callers
        .iter()
        .map(|caller| (caller.step.name.as_str(), caller.step.unsure))
        .collect();
    assert_eq!(callers, [("deliver", false), ("read_settings", true)]);
}

/// Breaks: leave out what an unchanged line of a changed function uses, or tell it as used by an added one; name what a
/// function uses that the change leaves; or name what the change alters itself.
#[test]
fn what_a_changed_function_uses_is_told_with_its_lines() {
    let calls = (
        "        deliver();\n    }\n}\n\npub struct Watch",
        "        deliver();\n        size();\n    }\n}\n\npub struct Watch",
    );
    let names: &[Name] = &[("        size();", "size().", None)];
    let named = |changes: &[(&str, &str)]| {
        let post = Post::new();
        let head = post.change_with(changes, names);
        let named = post.reaches(&post.base, head).named;
        assert!(named.iter().all(|one| !one.is_type));
        let told = named
            .into_iter()
            .map(|one| (one.name, one.body.len(), one.added));
        told.collect::<Vec<_>>()
    };
    let guard = || ("deliver".to_owned(), 5, false);
    assert_eq!(named(&[calls]), [guard(), ("size".to_owned(), 3, true)]);
    assert_eq!(named(&[calls, ("    1;", "    4;")]), [guard()]);
}

/// Break: name a changed item in the outline of its file, or leave out one that the change leaves.
#[test]
fn the_rest_of_a_changed_file_is_told() {
    let post = Post::new();
    let head = post.change(&[("    1;", "    4;")]);
    let reaches = post.reaches(&post.base, head);
    let outline = reaches.outline.iter().map(|one| one.name.as_str());
    let outline: Vec<&str> = outline.collect();
    assert!(outline.contains(&"checked"), "{outline:?}");
    assert!(!outline.contains(&"size"), "{outline:?}");
}

/// Breaks: leave out a step up the call stack, or name a function at two of them; tell what a caller calls that is not one
/// step nearer; take who reads a constant for a caller; or leave that one out.
#[test]
fn the_functions_above_a_change_are_told_step_by_step() {
    let told = |old: &str, new: &str| {
        let post = Post::new();
        let head = post.change(&[(old, new)]);
        let reaches = post.reaches(&post.base, head);
        let names = |namers: &[Namer]| -> Vec<String> {
            let one =
                |one: &Namer| format!("{} > {}", one.step.name, one.uses.join(", "));
            namers.iter().map(one).collect()
        };
        let steps: Vec<Vec<String>> = reaches
            .steps
            .iter()
            .map(|step| names(&step.callers))
            .collect();
        (steps, names(&reaches.users))
    };
    let (steps, users) = told("    1;", "    4;");
    let above: [&[&str]; 3] = [
        &["checked > size"],
        &["deliver > checked"],
        &["SendArgs::run > deliver", "Drill::pass > deliver"],
    ];
    assert_eq!(steps, above);
    assert_eq!(users, Vec::<String>::new());
    let (steps, users) = told("LIMIT: u32 = 3", "LIMIT: u32 = 4");
    assert_eq!(steps, Vec::<Vec<String>>::new());
    assert_eq!(users, ["deliver > LIMIT"]);
}

/// Breaks: tell who names the type of a changed function as one who uses a changed type; or take who names a changed type for
/// unsure, as if a trait stood between.
#[test]
fn who_uses_a_changed_type_is_sure_and_who_may_run_a_function_by_its_type_is_not() {
    let told = |change: (&str, &str), names: &[Name]| {
        let post = Post::new();
        let head = post.change_with(&[change], names);
        let reaches = post.reaches(&post.base, head);
        let names = |namers: &[Namer]| -> Vec<(String, bool)> {
            let one = |one: &Namer| (one.step.name.clone(), one.step.unsure);
            namers.iter().map(one).collect()
        };
        (names(&reaches.users), names(&reaches.by_type))
    };
    let reads = |unsure: bool| vec![("read_settings".to_owned(), unsure)];
    let of_type = told(
        ("pub struct Settings {}", "pub struct Settings(u8);"),
        &[("struct Settings", "Settings#", Some("pub struct Settings"))],
    );
    assert_eq!(of_type, (reads(false), Vec::new()));
    let of_function = told(("        3;", "        6;"), &[]);
    assert_eq!(of_function, (Vec::new(), reads(true)));
}

/// Breaks: take a caller that changed too for sure since the first name that it uses is, though a later one is not.
#[test]
fn a_changed_caller_is_unsure_where_one_of_its_uses_is() {
    let post = Post::new();
    let head = post.change_with(
        &[
            ("pub struct Settings {}", "pub struct Settings(u8);"),
            ("        3;", "        6;"),
            ("::<Settings>();\n", "::<Settings>();\n    7;\n"),
        ],
        &[("struct Settings", "Settings#", Some("pub struct Settings"))],
    );
    let callers = post.reaches(&post.base, head).changed_callers(|_| true);
    let callers: Vec<(&str, String, bool)> = callers
        .iter()
        .map(|one| (one.step.name.as_str(), one.uses.join(", "), one.step.unsure))
        .collect();
    let uses = "Settings, Settings::from_str".to_owned();
    assert_eq!(callers, [("read_settings", uses, true)]);
}

/// A module of tests inside the program, a function for tests alone and a new benchmark are no callers and no change;
/// a folder whose name ends in `tests` is the program's.
#[test]
fn code_that_serves_tests_alone_is_left_out() {
    let post = Post::new();
    let tests =
        "#[cfg(test)]\nmod tests {\n    fn helper() {\n        size();\n    }\n}\n";
    let names: &[Name] = &[
        ("mod tests", "tests/", Some("#[cfg(test)]\nmod tests")),
        ("fn helper()", "tests/helper().", Some("    fn helper()")),
        ("        size();", "size().", None),
        (
            "fn double()",
            "double().",
            Some("#[cfg(test)]\nfn double()"),
        ),
        ("    size();\n}\n\nfn read_settings", "size().", None),
    ];
    let changed = post.changed_with(&[
        ("    1;", "    4;"),
        (
            "fn read_settings",
            &format!("{tests}\n#[cfg(test)]\nfn double() {{\n    size();\n}}\n\nfn read_settings"),
        ),
    ], names);
    let (name, _) = only(changed.clone());
    assert_eq!(name, "size");
    let callers: Vec<&str> = changed[0]
        .callers
        .iter()
        .map(|caller| caller.step.name.as_str())
        .collect();
    assert_eq!(callers, ["checked"]);

    let post = Post::new();
    for folder in ["benches", "examples", "tests", "contests/src"] {
        let own = format!("{folder}/new/fresh().");
        post.add(
            &format!("crates/{folder}/new.rs"),
            "fn fresh() {\n    size();\n}\n",
            &[
                ("fn fresh()", &own, Some("fn fresh()")),
                ("    size();", "size().", None),
            ],
        );
    }
    let head = post.change(&[("    1;", "    4;")]);
    let changed = post.reaches(&post.base, head).changed;
    let told: Vec<(&str, &str)> = changed
        .iter()
        .map(|one| (one.name.as_str(), one.at.file.as_str()))
        .collect();
    assert_eq!(
        told,
        [
            ("contests::src::new::fresh", "crates/contests/src/new.rs"),
            ("size", LIB),
        ]
    );
}

/// Break: tell it by the name that it had.
#[test]
fn a_function_with_another_name_is_told_by_that_alone() {
    let changed = Post::new().changed_with(
        &[
            ("fn size() {", "fn length() {"),
            (
                "    size();\n}\n\nfn length",
                "    length();\n}\n\nfn length",
            ),
        ],
        &[
            ("    length();", "length().", None),
            ("fn length()", "length().", Some("fn length()")),
        ],
    );
    let told: Vec<(&str, bool)> = changed
        .iter()
        .map(|changed| (changed.name.as_str(), changed.new))
        .collect();
    assert_eq!(told, [("checked", false), ("length", true)]);
    assert_eq!(
        changed[1].ways[0].told(),
        "Command send: checked < deliver < SendArgs::run"
    );
}

#[test]
fn a_new_implementation_is_reached_by_its_trait() {
    let letter = "pub struct Letter {}\n\nimpl Carries for Letter {\n    fn carry() {\n        9;\n    }\n}\n\npub \
                  struct Post {}";
    let changed = Post::new().changed_with(
        &[("pub struct Post {}", letter)],
        &[
            ("struct Letter", "Letter#", Some("pub struct Letter")),
            (
                "    fn carry() {\n        9;",
                "impl#[Letter][Carries]carry().",
                Some("    fn carry() {\n        9;"),
            ),
        ],
    );
    let carry = changed.iter().find(|one| one.name == "Letter::carry");
    let ways: Vec<String> = carry
        .expect("it is told")
        .ways
        .iter()
        .map(Way::told)
        .collect();
    assert_eq!(
        ways,
        [
            "Command look, untested: Carries::carry? < listed < WatchArgs::run",
            "Hook hook before-stop, untested: Carries::carry? < listed < StopArgs::run",
        ]
    );
}

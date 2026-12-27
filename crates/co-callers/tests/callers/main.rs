//! co-callers' suite: a change of a small program, and the ways from it up to the commands, hooks, duties and files that
//! reach it.

mod code;
mod compiled;
mod doors;
#[cfg(target_os = "macos")]
mod fence;
mod lints;
mod newcode;
mod page;
mod uncalled;
mod uses;

use co_callers::{
    Answer,
    BuildError,
    Changed,
    Count,
    Entries,
    Index,
    Kind,
    Shelf,
    Source,
    TraceShelf,
    WIDE,
    Way,
};
use co_core::{
    Sha,
    System,
};
use code::{
    LIB,
    Post,
    TESTS,
    scip,
    scip_with,
};
use std::{
    path::PathBuf,
    sync::LazyLock,
    time::{
        Duration,
        SystemTime,
    },
};

/// The clippy that reads the code of these tests: the one that `TESTED_CLIPPY` names as they are built, else what `cargo build --release`
/// makes in its folder.
pub(crate) static CLIPPY: LazyLock<PathBuf> = LazyLock::new(|| {
    let made = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../clippy/1.100.1/target/release/co-clippy"
    );
    let clippy = PathBuf::from(option_env!("TESTED_CLIPPY").unwrap_or(made));
    assert!(clippy.is_file(), "no clippy at {}", clippy.display());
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
    let changed = post.changed(&[("    1;\n}\n", new)]);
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
fn a_word_on_a_new_line_that_many_have_means_none_of_them() {
    let new = "    self.pass();\n    Drill::pass();\n    Other::pass();\n    1;\n";
    let drill = (
        "        deliver();\n    }\n}\n\nfn deliver",
        "        deliver();\n        8;\n    }\n}\n\nfn deliver",
    );
    let changed = Post::new().changed(&[
        drill,
        ("fn size() {\n    1;\n", &format!("fn size() {{\n{new}")),
    ]);
    let pass = changed
        .iter()
        .find(|changed| changed.name == "Drill::pass")
        .expect("it is told");
    let ways: Vec<String> = pass.ways.iter().map(Way::told).collect();
    assert_eq!(
        ways[1],
        "Command send: size < checked < deliver < SendArgs::run"
    );
    let line = |name: &str| {
        changed
            .iter()
            .find(|changed| changed.name == name)
            .expect("it is told")
            .at
            .line
    };
    assert_eq!(pass.ways[1].through[0].at.line, line("size") + 2);
}

#[test]
fn a_new_duty_is_an_entry_point() {
    let duty = "impl<T: Copy> Duty for Sweep<T> {\n    fn pass() {\n        1;\n    }\n}\n\nfn listed";
    let (name, ways) = only(Post::new().changed(&[("fn listed", duty)]));
    assert_eq!(
        (name.as_str(), ways),
        ("Sweep::pass", vec!["Duty Sweep, untested: ".to_owned()])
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
    let changed = post.changed(&[("    1;\n}\n", new)]);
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
    let changed = post.changed(&[
        ("fn checked() {", "fn other() {"),
        (
            "fn listed() {",
            "fn checked() {\n    3;\n}\n\nfn listed() {",
        ),
    ]);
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
    let changed = Post::new().changed(&[(body, ""), ("fn read_settings", &moved)]);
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
fn the_index_of_an_earlier_commit_serves_and_tells_the_own_changes_alone() {
    let post = Post::new();
    let base = post.change(&[
        ("u32 = 3", "u32 = 4"),
        ("#[derive(Parser)]\n", "// One.\n#[derive(Parser)]\n"),
    ]);
    let head = post.change(&[("    1;", "    4;")]);
    let reaches = post.reaches(&base, head);
    assert_eq!((&reaches.index, reaches.behind), (&post.base, 1));
    let (name, ways) = only(reaches.changed);
    assert_eq!(name, "size");
    assert_eq!(ways.len(), 2);
}

/// They stand in one block of lines for git.
#[test]
fn a_function_that_another_change_added_beside_the_own_one_is_not_told() {
    let post = Post::new();
    let beside = |name: &str| format!("fn {name}() {{\n    8;\n}}\n\nfn size() {{");
    let base = post.change(&[("fn size() {", &beside("merged"))]);
    let head = post.change(&[("fn size() {", &beside("fresh"))]);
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
    let written = serde_json::to_vec(&index).expect("written");
    assert_eq!(
        serde_json::from_slice::<Index>(&written).expect("read"),
        index
    );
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
    let index = post.indexed(&bare, &scip()).expect("an index");
    let head = post.change(&[("    1;", "    4;")]);
    let reaches = index
        .reaches(&post.asked(&bare, &head), &System::default())
        .expect("git answers");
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

#[test]
fn a_shelf_answers_by_the_nearest_index_before_the_base() {
    let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    let base = post.change(&[("u32 = 3", "u32 = 4")]);
    let head = post.change(&[("    1;", "    4;")]);
    let asked = post.asked(&base, &head);
    let answer = shelf
        .reaches(&asked, &System::default())
        .expect("an answer");
    assert_eq!(
        answer,
        Answer::NoIndex {
            base: base.clone(),
            why: None
        }
    );

    shelf.keep(&post.index).expect("kept");
    let Answer::Reaches(reaches) = shelf
        .reaches(&asked, &System::default())
        .expect("an answer")
    else {
        panic!("it has an index");
    };
    assert_eq!(reaches.index, post.base);
    assert_eq!(only(reaches.changed).0, "size");
}

#[test]
fn each_direct_caller_is_told_though_two_lead_to_one_command() {
    let twice = (
        "        deliver();\n    }\n}\n\npub struct Watch",
        "        deliver();\n        size();\n    }\n}\n\npub struct Watch",
    );
    let changed = Post::new().changed(&[twice, ("    1;", "    4;")]);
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
    let head = post.change(&[("    1;\n}\n", new), ("u32 = 3", "u32 = 4"), watch]);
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

#[test]
fn an_index_of_the_head_answers_without_a_look_at_new_lines() {
    let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    // The indexer knows nothing of the new caller, so that the answer shows whose index served.
    let head = post.change(&[("    1;", "    4;"), ("        2;", "        size();")]);
    let asked = post.asked(&post.base, &head);
    shelf.keep(&post.index).expect("kept");
    let callers = |answer: Answer| -> (Sha, u32, Vec<String>) {
        let Answer::Reaches(reaches) = answer else {
            panic!("it has an index")
        };
        let size = reaches
            .changed
            .iter()
            .find(|changed| changed.name == "size")
            .expect("it is told");
        let names = size
            .callers
            .iter()
            .map(|caller| caller.step.name.clone())
            .collect();
        (reaches.index, reaches.behind, names)
    };
    let by_base = callers(
        shelf
            .reaches(&asked, &System::default())
            .expect("an answer"),
    );
    assert_eq!(
        by_base,
        (
            post.base.clone(),
            0,
            vec!["checked".into(), "Post::carry".into()]
        )
    );

    let merged = tempfile::tempdir().expect("a folder");
    let shelf_of_main =
        Shelf::of(merged.path(), &"a/post".parse().expect("a repository"));
    for commit in [&post.base, &head] {
        let index = post.indexed(commit, &scip()).expect("an index");
        shelf_of_main.keep(&index).expect("kept");
    }
    let by_main = callers(
        shelf_of_main
            .reaches(&asked, &System::default())
            .expect("an answer"),
    );
    assert_eq!(by_main, (head.clone(), 0, vec!["checked".into()]));
}

/// Break: answer by an index that a member made as by one of a run.
#[test]
fn an_answer_says_who_made_its_index() {
    let post = Post::new();
    let head = post.change(&[("    1;", "    4;")]);
    let state = tempfile::tempdir().expect("a folder");
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    shelf.keep(&post.index).expect("kept");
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

/// Files of other forms are passed over, and go; so does the folder of the branches' own indexes.
#[test]
fn a_shelf_keeps_the_last_days_within_its_room() {
    let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    let commits: Vec<Sha> = (1..=8)
        .map(|n| post.change(&[("    size();\n", &format!("    size();\n    {n};\n"))]))
        .collect();
    for commit in &commits {
        shelf
            .keep(&post.indexed(commit, &scip()).expect("an index"))
            .expect("kept");
    }
    let folder = state.path().join("indexes/a/post");
    let file = |commit: &Sha| {
        let path = folder.join(format!("{commit}.3.gz"));
        std::fs::File::options()
            .write(true)
            .open(path)
            .expect("it is kept")
    };
    // With the fourth all of them take more than they may.
    file(&commits[3]).set_len(300 * 1024 * 1024).expect("grown");
    let hour = Duration::from_secs(3600);
    let ages = [
        120 * hour,
        97 * hour,
        9 * hour,
        8 * hour,
        7 * hour,
        3 * hour,
        2 * hour,
        hour,
    ];
    for (commit, age) in commits.iter().zip(ages) {
        file(commit)
            .set_modified(SystemTime::now() - age)
            .expect("set back");
    }

    let newest = commits.last().expect("the newest");
    let asked = post.asked(newest, newest);
    for ending in ["0.gz", "gz"] {
        std::fs::write(
            folder.join(format!("{}.{ending}", post.base)),
            "of another form",
        )
        .expect("written");
        assert!(!shelf.holds(&post.base).expect("a look"));
        shelf
            .reaches(&asked, &System::default())
            .expect("an answer");
    }
    let branches = folder.join("branches");
    std::fs::create_dir(&branches).expect("a folder");
    std::fs::write(branches.join("one.3.gz"), "of a branch").expect("written");
    shelf
        .keep(&post.indexed(newest, &scip()).expect("an index"))
        .expect("kept");
    let mut kept: Vec<String> = std::fs::read_dir(&folder)
        .expect("the folder")
        .map(|file| {
            file.expect("a file")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    kept.sort_unstable();
    let mut last: Vec<String> = commits[4..]
        .iter()
        .map(|commit| format!("{commit}.3.gz"))
        .collect();
    last.sort_unstable();
    assert_eq!(kept, last);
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
    let base = post.change(&[by_itself]);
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
    shelf.keep(&post.index).expect("kept");
    let traces = shelf.traces(&post.asked(&post.base, &head), &System::default());
    let traces = traces.expect("an answer").expect("it has an index");

    assert!(!kept.holds(&head).expect("a look"));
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
    assert!(traces.passes(LIB) && !traces.passes("crates/post/src/other.rs"));
    let path = state.path().join(format!("traces/a/post/7/{head}.json.gz"));
    assert!(path.exists(), "{}", path.display());
}

#[test]
fn a_loop_is_named_and_gone_through_once() {
    let post = Post::new();
    let head = post.change(&[
        ("    1;", "    deliver();"),
        ("u32 = 3", "u32 = 4"),
        ("fn deliver() {\n", "fn deliver() {\n    7;\n"),
    ]);
    let traces = post
        .index
        .traces(&post.asked(&post.base, &head), &System::default())
        .expect("git answers");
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
    let traces = post
        .index
        .traces(&post.asked(&post.base, &head), &System::default())
        .expect("git answers");
    let changed: Vec<&str> = traces.changed().map(|(name, _)| name).collect();
    assert_eq!(changed, ["size", "Settings::from_str"]);
    let ways: Vec<Way> = changed.iter().flat_map(|name| traces.each(*name)).collect();
    assert_eq!(ways.len(), 3);
    for step in ways.iter().flat_map(|way| &way.through) {
        assert_eq!(step.at.file, LIB, "{}", step.name);
    }
    assert!(!traces.passes(TESTS));
}

/// Whoever names a type may meet its change, even where it has no function.
#[test]
fn a_changed_type_reaches_who_names_it() {
    let field = (
        "pub struct Settings {}",
        "pub struct Settings {\n    limit: u32,\n}",
    );
    let (name, ways) = only(Post::new().changed(&[field]));
    assert_eq!(name, "Settings");
    assert_eq!(ways, ["FileForm read_settings, untested: read_settings?"]);
    let flag = (
        "pub struct SendArgs {}",
        "pub struct SendArgs {\n    loud: bool,\n}",
    );
    let (name, ways) = only(Post::new().changed(&[flag]));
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
    let direct = post.change(&[("    LIMIT;", "    Settings::from_str();")]);
    let called =
        scip_with(&[("    LIMIT;", "impl#[Settings][FromStr]from_str().", None)]);
    let index = post.indexed(&direct, &called).expect("an index");
    let head = post.change(&[("        3;", "        5;")]);
    let reaches = index
        .reaches(&post.asked(&direct, &head), &System::default())
        .expect("git answers");
    let callers = &reaches.changed[0].callers;
    let callers: Vec<(&str, bool)> = callers
        .iter()
        .map(|caller| (caller.step.name.as_str(), caller.step.unsure))
        .collect();
    assert_eq!(callers, [("deliver", false), ("read_settings", true)]);
}

/// A module of tests inside the program, a function for tests alone and a new benchmark are no callers and no change;
/// a folder whose name ends in `tests` is the program's.
#[test]
fn code_that_serves_tests_alone_is_left_out() {
    let post = Post::new();
    let tests =
        "#[cfg(test)]\nmod tests {\n    fn helper() {\n        size();\n    }\n}\n";
    let changed = post.changed(&[
        ("    1;", "    4;"),
        (
            "fn read_settings",
            &format!("{tests}\n#[cfg(test)]\nfn double() {{\n    size();\n}}\n\nfn read_settings"),
        ),
    ]);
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
        post.write(
            &format!("crates/{folder}/new.rs"),
            "fn fresh() {\n    size();\n}\n",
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
        [("size", LIB), ("new::fresh", "crates/contests/src/new.rs")]
    );
}

//! A repository's own list beside what its files hold.

use co_lints::Standing;
use std::collections::BTreeSet;

const FILES: [(&str, &str); 2] = [
    (
        "a.rs",
        "fn told(way: &Way) {}\nfn told(way: &Way) {}\nfn branch(page: &Sha) {}\n",
    ),
    ("b.rs", "fn ask(room: &Room) {}\n"),
];

fn list(text: &str) -> Standing {
    toml::from_str(text).expect("the list reads")
}

/// Breaks: let one name in the list stand for two functions; read a name for every file; name a way round the rule; or let
/// an id pass.
#[test]
fn only_a_function_that_the_list_does_not_name_is_new() {
    let judged = |text: &str| list(text).judge(FILES).to_string();
    let mend = "make it a method, or a trait's where the type is another crate's";
    let whole = "[standing]\n\"a.rs\" = [\"told\", \"told\", \"branch\"]\n\"b.rs\" = [\"ask\"]\n";
    assert_eq!(judged(whole), "");
    assert_eq!(
        judged(&whole.replacen("\"told\", ", "", 1)),
        format!("a.rs:2: fn told belongs on Way: {mend}\n")
    );
    assert_eq!(
        judged(&whole.replace("\"b.rs\" = [\"ask\"]\n", "")),
        format!("b.rs:1: fn ask belongs on Room: {mend}\n")
    );
    assert_eq!(
        judged(&whole.replace(", \"branch\"", "")),
        format!("a.rs:3: fn branch belongs on Sha: {mend}\n")
    );
}

/// Break: keep a name whose function is gone, and the next one of that name passes unseen.
#[test]
fn a_name_whose_function_is_gone_leaves_the_list() {
    let judged = list("[standing]\n\"a.rs\" = [\"told\", \"old\"]\n\"c.rs\" = [\"old\"]\n").judge(FILES);
    assert_eq!(
        judged.gone,
        [
            ("a.rs".to_owned(), "old".to_owned()),
            ("c.rs".to_owned(), "old".to_owned())
        ]
    );
}

/// Break: leave out a function, or a file that has one, from the first list.
#[test]
fn the_first_list_takes_all_that_stand_and_passes() {
    let first = Standing::default().taken_anew(FILES).expect("the files are Rust");
    let stand = "[standing]\n\"a.rs\" = [\"told\", \"told\", \"branch\"]\n\"b.rs\" = [\"ask\"]\n";
    assert_eq!(first, list(stand));
    assert!(first.judge(FILES).passes());
    assert_eq!(list(&toml::to_string_pretty(&first).expect("it is written")), first);
}

/// Breaks: end the reading at the first file that is no Rust; leave out its name or line; or call the functions gone that
/// the list names in it.
#[test]
fn a_file_that_does_not_read_is_named_and_the_others_are_judged() {
    let list = list("[standing]\n\"bad.rs\" = [\"old\"]\n");
    let files = [
        ("a.rs", "fn {}\n"),
        ("bad.rs", "\nfn {}\n"),
        ("c.rs", "fn told(way: &Way) {}\n"),
    ];
    let judged = list.judge(files);
    assert!(!judged.passes());
    assert_eq!((judged.unread.len(), judged.new.len(), judged.gone.len()), (2, 1, 0));
    let said = judged.to_string();
    assert!(
        said.starts_with("a.rs, line 1: ") && said.contains("\nbad.rs, line 2: "),
        "{said}"
    );
    let unread = list.taken_anew(files).expect_err("a list of half the files");
    assert!(unread.to_string().starts_with("a.rs, line 1: "), "{unread}");
}

/// Breaks: show what is refused as a warning; print the plain lines, and GitHub shows nothing on the request; leave a comma in the name of a file, which ends
/// the field; or leave a carriage return in the words.
#[test]
fn github_shows_each_thing_to_mend_at_its_line() {
    let list = list("[standing]\n\"c.rs\" = [\"old\\r\"]\n");
    let text = "\nfn told(way: &Way) {}\n";
    let judged = list.judge([("a,b.rs", text), ("bad.rs", "fn {}\n")]);
    let shown = judged.on_github(None).to_string();
    let lines: Vec<&str> = shown.lines().collect();
    let [unread, new, gone] = lines.as_slice() else {
        panic!("{shown}")
    };
    assert!(
        unread.starts_with("::warning file=bad.rs,line=1::it does not read: "),
        "{unread}"
    );
    assert!(
        new.starts_with("::warning file=a%2Cb.rs,line=2::fn told belongs on Way: "),
        "{new}"
    );
    assert_eq!(
        *gone,
        "::warning file=c.rs,line=1::fn old%0D is free no more: take it out of free-functions.toml"
    );
    assert_eq!(
        judged.refused_on_github().to_string(),
        shown.replace("::warning ", "::error ")
    );
}

/// Break: warn of every file, and each request shows what others merged.
#[test]
fn a_request_is_warned_only_of_the_files_it_changes() {
    let list = list("[standing]\n\"gone.rs\" = [\"old\"]\n");
    let judged = list.judge([("bad.rs", "fn {}\n"), FILES[1], ("mine.rs", FILES[1].1)]);
    let changed = BTreeSet::from(["mine.rs".to_owned()]);
    let shown = judged.on_github(Some(&changed)).to_string();
    let lines: Vec<&str> = shown.lines().collect();
    let [unread, theirs, mine, gone] = lines.as_slice() else {
        panic!("{shown}")
    };
    assert!(unread.starts_with("bad.rs:1: it does not read: "), "{unread}");
    assert!(theirs.starts_with("b.rs:1: fn ask belongs on Room: "), "{theirs}");
    assert!(
        mine.starts_with("::warning file=mine.rs,line=1::fn ask belongs on Room: "),
        "{mine}"
    );
    assert_eq!(
        *gone,
        "gone.rs:1: fn old is free no more: take it out of free-functions.toml"
    );
}

/// Breaks: take a new function in; or keep one that is gone.
#[test]
fn a_list_that_names_some_is_only_rid_of_what_is_gone() {
    let old = list("[standing]\n\"a.rs\" = [\"told\", \"old\"]\n\"c.rs\" = [\"old\"]\n");
    let anew = old.taken_anew(FILES).expect("the files are Rust");
    assert_eq!(anew, list("[standing]\n\"a.rs\" = [\"told\"]\n"));
    assert_eq!(anew.judge(FILES).new.len(), 3);
}

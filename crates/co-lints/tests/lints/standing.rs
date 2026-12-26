//! A repository's own list beside what its files hold.

use co_lints::{Free, Standing};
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

/// Breaks: let one name in the list stand for two functions; read a name for every file; or pass over a plain type.
#[test]
fn only_a_function_that_the_list_does_not_name_is_new() {
    let judged = |text: &str| list(text).judge(FILES).to_string();
    let told = "belongs on Way: make it a method, or a trait's where the type is another crate's; or write `// stays free: <why>` above it\n";
    let ask = "b.rs:1: fn ask belongs on Room: make it a method, or a trait's where the type is another crate's; or write `// stays free: <why>` above it\n";
    let plain = "plain = [\"Sha\"]\n[standing]\n";

    assert_eq!(
        judged(&format!(
            "{plain}\"a.rs\" = [\"told\", \"told\"]\n\"b.rs\" = [\"ask\"]\n"
        )),
        ""
    );
    assert_eq!(
        judged(&format!("{plain}\"a.rs\" = [\"told\"]\n\"b.rs\" = [\"ask\"]\n")),
        format!("a.rs:2: fn told {told}")
    );
    assert_eq!(judged(&format!("{plain}\"a.rs\" = [\"told\", \"told\"]\n")), ask);
    assert!(judged("").contains("a.rs:3: fn branch belongs on Sha"));
}

/// Break: keep a name whose function is gone, and the next one of that name passes unseen.
#[test]
fn a_name_whose_function_is_gone_leaves_the_list() {
    let judged =
        list("plain = [\"Sha\", \"Way\", \"Room\"]\n[standing]\n\"a.rs\" = [\"told\"]\n\"c.rs\" = [\"old\"]\n");
    let judged = judged.judge(FILES);
    assert_eq!(judged.new, []);
    assert_eq!(
        judged.gone,
        [
            ("a.rs".to_owned(), "told".to_owned()),
            ("c.rs".to_owned(), "old".to_owned())
        ]
    );
}

/// Break: write the list without its plain types, or a file that has nothing to name.
#[test]
fn the_list_taken_anew_passes_and_keeps_its_plain_types() {
    let old = list("plain = [\"Sha\", \"Room\"]\n");
    let anew = old.taken_anew(FILES).expect("the files are Rust");
    assert_eq!(anew.plain, old.plain);
    assert_eq!(anew.standing, [("a.rs".to_owned(), vec!["told".to_owned(); 2])].into());
    let judged = anew.judge(FILES);
    assert_eq!(judged.to_string(), "");
    let read = list(&toml::to_string_pretty(&anew).expect("it is written"));
    assert_eq!(read, anew);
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

/// Breaks: print the plain lines, and GitHub shows nothing on the request; leave a comma in the name of a file, which ends
/// the field; or leave a carriage return in the words.
#[test]
fn github_shows_each_thing_to_mend_at_its_line() {
    let list = list("[standing]\n\"c.rs\" = [\"old\\r\"]\n");
    let text = "\nfn told(way: &Way) {}\n// stays free: a table takes it\nfn a(way: &Way) {}\n";
    let shown = list
        .judge([("a,b.rs", text), ("bad.rs", "fn {}\n")])
        .on_github(None)
        .to_string();
    let lines: Vec<&str> = shown.lines().collect();
    let [unread, new, gone, stays] = lines.as_slice() else {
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
        "::warning file=c.rs,line=1::fn old%0D is free no more: take it out of the list"
    );
    assert_eq!(*stays, "a,b.rs:4: fn a stays free: a table takes it");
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
    assert_eq!(*gone, "gone.rs:1: fn old is free no more: take it out of the list");
}

/// Breaks: let a function stay without a reason; read a comment that stands above another item; or write one that stays
/// into the list.
#[test]
fn a_function_with_a_reason_stays_free_and_is_shown() {
    let text = "
// stays free: the hook's table takes plain functions
#[inline]
fn a(way: &Way) {}
/// Says it.
// stays free:
fn b(way: &Way) {}
// stays free: not this one
struct Between;
fn c(way: &Way) {}
#[inline]
// stays free: among its attributes
fn d(way: &Way) {}
";
    let judged = Standing::default().judge([("a.rs", text)]);
    let names = |found: &[(String, Free)]| -> Vec<String> { found.iter().map(|(_, free)| free.name.clone()).collect() };
    assert_eq!(names(&judged.stays), ["a", "d"]);
    assert_eq!(names(&judged.new), ["b", "c"]);
    let shown = "a.rs:4: fn a stays free: the hook's table takes plain functions\n";
    assert!(judged.to_string().contains(shown), "{judged}");
    let anew = Standing::default()
        .taken_anew([("a.rs", text)])
        .expect("the file is Rust");
    assert_eq!(anew.standing["a.rs"], ["b", "c"]);
}

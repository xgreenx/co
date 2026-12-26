//! A repository's own list beside what its files hold.

use co_lints::{Free, Standing};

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
    let judged = |text: &str| list(text).judge(FILES).expect("the files are Rust").to_string();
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
    let judged = judged.judge(FILES).expect("the files are Rust");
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
    let judged = anew.judge(FILES).expect("the files are Rust");
    assert_eq!(judged.to_string(), "");
    let read = list(&toml::to_string_pretty(&anew).expect("it is written"));
    assert_eq!(read, anew);
}

/// Break: leave out the file's name.
#[test]
fn a_file_that_does_not_read_is_named() {
    let unread = Standing::default()
        .judge([("bad.rs", "fn {}")])
        .expect_err("it is no Rust");
    assert!(unread.to_string().starts_with("bad.rs, line 1: "), "{unread}");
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
    let judged = Standing::default().judge([("a.rs", text)]).expect("the file is Rust");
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

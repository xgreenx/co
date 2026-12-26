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

/// Breaks: let one name in the list stand for two functions; read a name for every file; or pass over a plain type.
#[test]
fn only_a_function_that_the_list_does_not_name_is_new() {
    let judged = |text: &str| list(text).judge(FILES).to_string();
    let mend = |line: &str| {
        format!(
            "make it a method, or a trait's where the type is another crate's. Where that is wrong, put `\"{line}: <why>\",` \
             into `stays = [ ]` at the top of free-functions.toml, with your reason in place of <why>\n"
        )
    };
    let told = format!("belongs on Way: {}", mend("a.rs: told"));
    let ask = format!("b.rs:1: fn ask belongs on Room: {}", mend("b.rs: ask"));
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

/// Breaks: show what is refused as a warning; print the plain lines, and GitHub shows nothing on the request; leave a comma in the name of a file, which ends
/// the field; or leave a carriage return in the words.
#[test]
fn github_shows_each_thing_to_mend_at_its_line() {
    let list = list("stays = [\"a,b.rs: a: a table takes it\"]\n[standing]\n\"c.rs\" = [\"old\\r\"]\n");
    let text = "\nfn told(way: &Way) {}\nfn a(way: &Way) {}\n";
    let judged = list.judge([("a,b.rs", text), ("bad.rs", "fn {}\n")]);
    let shown = judged.on_github(None).to_string();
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
        "::warning file=c.rs,line=1::fn old%0D is free no more: take it out of free-functions.toml"
    );
    assert_eq!(*stays, "a,b.rs:3: fn a stays free: a table takes it");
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

/// The line goes into the list as the refusal prints it. Breaks: read an entry for each function of its name, for every
/// file, or with no reason of its own; let one whose function is gone stay; or refuse where the list tells why.
#[test]
fn the_line_that_a_refusal_prints_lets_the_function_stay_once_it_tells_why() {
    let files = [("a.rs", "fn told(way: &Way) {}\nfn told(way: &Way) {}\n"), ("b.rs", "")];
    let refused = Standing::default().judge(files);
    assert!(!refused.passes());
    let said = refused.to_string();
    let line = said.split('`').nth(1).expect("the line for the list");
    let with = |entries: &str| toml::from_str::<Standing>(&format!("stays = [{entries}]\n"));

    let unsaid = with(line).expect_err("it has no reason yet").to_string();
    assert!(
        unsaid.contains("is not `<file>: <function>: <why>` with a reason of its own"),
        "{unsaid}"
    );
    assert!(with("\"a.rs: told: \"").is_err() && with("\"a.rs: told\"").is_err());
    let line = line.replace("<why>", "a hook's table: it takes plain functions");
    let once = with(&line).expect("it reads").judge(files);
    assert_eq!((once.stays.len(), once.new.len()), (1, 1));
    let twice = with(&line.repeat(2)).expect("it reads");
    let judged = twice.judge(files);
    assert!(judged.passes());
    let shown = "a.rs:1: fn told stays free: a hook's table: it takes plain functions\n";
    assert!(judged.to_string().starts_with(shown), "{judged}");

    let moved = twice.judge([("b.rs", files[0].1)]);
    assert_eq!((moved.new.len(), moved.gone.len()), (2, 2));
    let written = toml::to_string_pretty(&twice).expect("it is written");
    assert_eq!(list(&written), twice);
}

/// Breaks: take a new function in without its reason; or keep one that is gone, of either kind.
#[test]
fn a_list_that_names_some_is_only_rid_of_what_is_gone() {
    let old = list(
        "stays = [\"a.rs: gone: a table\", \"b.rs: ask: a table\"]\n[standing]\n\"a.rs\" = [\"told\", \"old\"]\n\"c.rs\" = [\"old\"]\n",
    );
    let anew = old.taken_anew(FILES).expect("the files are Rust");
    let left = "stays = [\"b.rs: ask: a table\"]\n[standing]\n\"a.rs\" = [\"told\"]\n";
    assert_eq!(anew, list(left));
    assert_eq!(anew.judge(FILES).new.len(), 2);
}

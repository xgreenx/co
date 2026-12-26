//! `scopes.toml` and what it finds that a change touches.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::{
    Build,
    ScopeName,
};
use co_review::{
    outside::ChangedFile,
    scope::{
        HeadFiles,
        Scopes,
        Touched,
    },
};

/// A scope for each way a line tells one.
const SETTINGS: &str = r#"
skip = ['(^|/)tests/']
comment = '^\s*//'
tests = ['^#\[cfg\(test\)\]']
[[scope]]
name = "public-item"
files = ['\.rs$']
added = ['^pub fn (?P<name>\w+)']
[[scope]]
name = "removal"
files = ['\.rs$']
removed = ['^(?:pub )?fn (?P<name>\w+)']
[[scope]]
name = "stored-shape"
files = ['\.rs$']
skip = ['^page/']
within = ['^#\[derive\(Serialize\)\]']
added = ['^\s+\w+: ']
removed = ['^\s+\w+: ']
unless = ['skipped']
[[scope]]
name = "test"
files = ['(^|/)tests/']
skip = []
added = ['#\[test\]']
[[scope]]
name = "large"
files = ['\.txt$']
added = ['\S']
lines = 2
[[scope]]
name = "library-item"
files = ['\.rs$']
added = ['^pub fn (?P<name>\w+)']
library = true
[[scope]]
name = "dependency"
files = ['Cargo\.toml$']
within = ['^\[dependencies\]']
added = ['^\w+ =']
"#;

/// A line that puts a change in a scope: the scope, the file, the line.
type Found = (String, String, Option<usize>);

/// What the change of `files` touches, each a path, a patch and a text at the head: the scope, the file, the line.
fn touched(files: &[(&str, &str, &str)]) -> Vec<Found> {
    touched_beside(files, &[]).1
}

/// The same, with the texts of `beside` at the head, each a path and its text; and the files that the scopes ask for to
/// tell a library.
fn touched_beside(
    files: &[(&str, &str, &str)],
    beside: &[(&str, &str)],
) -> (BTreeSet<String>, Vec<Found>) {
    let folder = tempfile::tempdir().expect("a folder");
    let build = Build::at(folder.path());
    assert!(
        Scopes::of(&build).expect("no refusal").is_none(),
        "no such file, no scopes"
    );
    fs::write(folder.path().join("scopes.toml"), SETTINGS).expect("the settings");
    let scopes = Scopes::of(&build).expect("the settings").expect("a file");
    let holds =
        |name: &str| scopes.holds(&ScopeName::try_from(name.to_owned()).expect("a name"));
    assert!(
        holds("large") && !holds("small"),
        "a scope is known by its name"
    );
    let changed: Vec<ChangedFile<'_>> = files
        .iter()
        .map(|&(path, patch, text)| ChangedFile { path, patch, text })
        .collect();
    let shown = |Touched { scope, id, line }: Touched| (scope.to_string(), id.file, line);
    let telling = scopes.telling(files.iter().map(|&(path, ..)| path));
    let beside: HeadFiles = beside
        .iter()
        .map(|&(path, text)| (path.to_owned(), Some(text.to_owned())))
        .collect();
    let found = scopes
        .scopes(&changed, &beside)
        .into_iter()
        .map(shown)
        .collect();
    (telling, found)
}

/// `scope`, `file` and `line`, as [`touched`] gives them.
fn found(scope: &str, file: &str, line: Option<usize>) -> Found {
    (scope.to_owned(), file.to_owned(), line)
}

/// Breaks: compare names within a file alone, and the moved item is new and gone; compare none, and the changed one is.
#[test]
fn an_item_is_new_or_gone_only_where_no_other_line_of_the_change_has_its_name() {
    let one = (
        "a.rs",
        "@@ -1,3 +1,1 @@\n-pub fn moved(a: u8) {}\n-pub fn gone() {}\n-pub fn kept() {}\n+pub fn kept(a: u8) {}\n",
        "pub fn kept(a: u8) {}\n",
    );
    let other = (
        "b.rs",
        "@@ -0,0 +1,2 @@\n+pub fn moved(b: u8) {}\n+pub fn new() {}\n",
        "pub fn moved(b: u8) {}\npub fn new() {}\n",
    );
    let expected = [
        found("public-item", "b.rs", Some(2)),
        found("removal", "a.rs", None),
    ];
    assert_eq!(touched(&[one, other]), expected);
}

/// Breaks: read past the item's end, and the plain type's field counts; leave out `unless` or a scope's `skip`, and one
/// more does.
#[test]
fn a_scope_within_an_item_reads_that_item_alone() {
    let text = "#[derive(Serialize)]\nstruct A {\n    a: u8,\n    skipped: u8,\n}\nstruct B {\n    b: u8,\n}\n";
    let patch = "@@ -1,5 +1,8 @@\n #[derive(Serialize)]\n struct A {\n+    a: u8,\n+    skipped: u8,\n }\n struct B {\n+    b: \
                 u8,\n }\n";
    let stored = [found("stored-shape", "a.rs", Some(3))];
    assert_eq!(
        touched(&[("a.rs", patch, text), ("page/a.rs", "", "")]),
        stored
    );
    assert_eq!(touched(&[("page/a.rs", patch, text)]), []);
}

/// Breaks: judge a removed line by the text at the head, and the tests' function is gone while the type's field is not.
#[test]
fn a_removed_line_is_judged_by_the_text_it_stood_in() {
    let patch = "@@ -1,13 +1,3 @@\n fn a() {}\n-#[derive(Serialize)]\n-struct A {\n-    a: u8,\n-}\n+fn b() {}\n-struct B {\n-    b: \
                 u8,\n-}\n fn c() {}\n-#[cfg(test)]\n-mod tests {\n-fn d() {}\n-}\n";
    let gone = [found("stored-shape", "a.rs", None)];
    assert_eq!(
        touched(&[("a.rs", patch, "fn a() {}\nfn b() {}\nfn c() {}\n")]),
        gone
    );
}

/// Breaks: compare the lines of files that no scope reads too, or those of the tests, and nothing is found.
#[test]
fn a_line_that_comes_from_where_a_scope_reads_nothing_is_new() {
    let to = ("a.rs", "@@ -0,0 +1 @@\n+pub fn a() {}\n", "pub fn a() {}\n");
    let gone = "@@ -1 +0,0 @@\n-pub fn a() {}\n";
    let tests = "@@ -1,4 +0,0 @@\n-#[cfg(test)]\n-mod tests {\n-pub fn a() {}\n-}\n";
    let new = [found("public-item", "a.rs", Some(1))];
    assert_eq!(touched(&[to, ("notes.md", gone, "")]), new);
    assert_eq!(touched(&[to, ("tests/a.rs", gone, "")]), new);
    assert_eq!(touched(&[to, ("b.rs", tests, "")]), new);
    assert_eq!(touched(&[to, ("b.rs", gone, "")]), []);
}

/// Break: end a table at its first blank line or its indent, and the second dependency is lost.
#[test]
fn a_table_reaches_to_the_next_header() {
    let text = "[package]\nname = 1\n[dependencies]\na = 1\n\nb = 1\n[lints]\nc = 1\n";
    let patch = "@@ -0,0 +1,8 @@\n+[package]\n+name = 1\n+[dependencies]\n+a = 1\n+\n+b = 1\n+[lints]\n+c = 1\n";
    let expected = [4, 6].map(|line| found("dependency", "Cargo.toml", Some(line)));
    assert_eq!(touched(&[("Cargo.toml", patch, text)]), expected);
}

/// Breaks: leave out the tests' mark, the comment or the settings' `skip`, and one more is found.
#[test]
fn tests_and_comments_put_a_change_in_no_scope() {
    let text = "#[cfg(test)]\nmod tests {\npub fn a() {}\n}\n// pub fn b() {}\n";
    let patch = "@@ -0,0 +1,5 @@\n+#[cfg(test)]\n+mod tests {\n+pub fn a() {}\n+}\n+// pub fn b() {}\n";
    let file = "@@ -0,0 +1,1 @@\n+pub fn c() {}\n";
    assert_eq!(
        touched(&[
            ("a.rs", patch, text),
            ("tests/a.rs", file, "pub fn c() {}\n")
        ]),
        []
    );
}

/// Break: leave out the settings' `skip` for each scope, and no test is found.
#[test]
fn a_scope_with_exceptions_of_its_own_reads_what_the_others_leave_out() {
    let text = "#[test]\npub fn a() {}\n";
    let file = "@@ -0,0 +1,2 @@\n+#[test]\n+pub fn a() {}\n";
    assert_eq!(
        touched(&[("tests/a.rs", file, text)]),
        [found("test", "tests/a.rs", Some(1))]
    );
}

/// Break: ask for more than `lines` in place of as many, and the second change is in no scope.
#[test]
fn a_scope_that_counts_needs_as_many_lines_in_all_files_together() {
    let one = "@@ -0,0 +1 @@\n+first\n";
    let other = "@@ -0,0 +1 @@\n+second\n";
    assert_eq!(touched(&[("a.txt", one, "first\n")]), []);
    assert_eq!(
        touched(&[("a.txt", one, "first\n"), ("b.txt", other, "second\n")]),
        [
            found("large", "a.txt", Some(1)),
            found("large", "b.txt", Some(1))
        ]
    );
}

/// A new `pub fn` in `path`, as a change gives it.
fn added_item(path: &str) -> (&str, &'static str, &'static str) {
    (
        path,
        "@@ -0,0 +1,1 @@\n+pub fn new() {}\n",
        "pub fn new() {}\n",
    )
}

/// The items of the library scope that a new item in each of `paths` touches, with `beside` at the head.
fn libraries(paths: &[&str], beside: &[(&str, &str)]) -> Vec<String> {
    let files: Vec<_> = paths.iter().map(|path| added_item(path)).collect();
    let (_, found) = touched_beside(&files, beside);
    let library = found
        .into_iter()
        .filter(|(scope, ..)| scope == "library-item");
    library.map(|(_, file, _)| file).collect()
}

/// Breaks: read the files of a library scope by path alone, and every one of these holds.
#[test]
fn a_scope_of_libraries_holds_for_the_source_of_a_published_library_alone() {
    let beside = [
        ("lib/Cargo.toml", "[package]\nname = \"lib\"\n"),
        ("lib/src/lib.rs", ""),
        ("program/Cargo.toml", "[package]\nname = \"program\"\n"),
        (
            "named/Cargo.toml",
            "[package]\nname = \"named\"\n[lib]\npath = \"src/named.rs\"\n",
        ),
        (
            "private/Cargo.toml",
            "[package]\nname = \"private\"\npublish = false\n",
        ),
        ("private/src/lib.rs", ""),
        (
            "nowhere/Cargo.toml",
            "[package]\nname = \"nowhere\"\npublish = []\n",
        ),
        ("nowhere/src/lib.rs", ""),
    ];
    let paths = [
        "lib/src/lib.rs",
        "lib/src/deep/item.rs",
        "lib/src/main.rs",
        "lib/src/bin/tool.rs",
        "lib/examples/one.rs",
        "program/src/main.rs",
        "program/src/item.rs",
        "named/src/named.rs",
        "private/src/lib.rs",
        "nowhere/src/lib.rs",
        "loose/src/lib.rs",
    ];

    let found = libraries(&paths, &beside);

    assert_eq!(
        found,
        [
            "lib/src/lib.rs",
            "lib/src/deep/item.rs",
            "named/src/named.rs"
        ]
    );
}

/// Breaks: stop at the first manifest, and the workspace's own hides the package; read `publish.workspace` from the
/// package, and the workspace's `false` is lost.
#[test]
fn a_package_is_told_by_the_nearest_manifest_with_a_package_and_its_workspace() {
    let workspace =
        "[workspace]\nmembers = [\"crates/*\"]\n[workspace.package]\npublish = false\n";
    let beside = [
        ("Cargo.toml", workspace),
        (
            "crates/kept/Cargo.toml",
            "[package]\nname = \"kept\"\npublish.workspace = true\n",
        ),
        ("crates/kept/src/lib.rs", ""),
        ("crates/out/Cargo.toml", "[package]\nname = \"out\"\n"),
        ("crates/out/src/lib.rs", ""),
        ("crates/out/src/parts/Cargo.toml", "[workspace]\n"),
    ];

    let found = libraries(
        &["crates/kept/src/lib.rs", "crates/out/src/parts/one.rs"],
        &beside,
    );

    assert_eq!(found, ["crates/out/src/parts/one.rs"]);
}

/// Breaks: ask for no manifest, and a change is read without what tells a library; ask for one beside a scope that does
/// not tell libraries, and every request reads more.
#[test]
fn a_scope_of_libraries_asks_for_the_manifests_above_the_files_it_reads() {
    let (telling, _) = touched_beside(
        &[added_item("crates/one/src/a.rs"), added_item("notes.txt")],
        &[],
    );

    let telling: Vec<&str> = telling.iter().map(String::as_str).collect();
    assert_eq!(
        telling,
        [
            "Cargo.toml",
            "crates/Cargo.toml",
            "crates/one/Cargo.toml",
            "crates/one/src/Cargo.toml",
            "crates/one/src/lib.rs",
            "crates/one/src/src/lib.rs",
            "crates/src/lib.rs",
            "src/lib.rs",
        ]
    );
}

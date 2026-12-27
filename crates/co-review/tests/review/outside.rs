//! `outside.toml` and the calls to other services it finds in a change.

use std::fs;

use co_core::Build;
use co_review::outside::{
    CallId,
    ChangedFile,
    OutsideCall,
    OutsideCalls,
    OutsideCallsError,
};

/// Two languages, three kinds of call, and one question for each.
const SETTINGS: &str = r#"
author = "Answer."
reviewer = "Judge."
skip = ['(^|/)tests/']
[question]
silent = "It never answers?"
[kind.chain-read]
what = "a read"
asks = ["silent"]
[kind.site-read]
what = "a page"
asks = ["silent"]
[kind.site-write]
what = "a post"
asks = ["silent"]
[example]
call = "a read"
question = "silent"
good = "shown: a.rs:1"
bad = "cannot: it answers."
why = "It hopes."
[language.rust]
files = [".rs"]
comment = '^\s*//'
names = ['^\s*fn ']
tests = ['^\s*#\[cfg\(test\)\]']
[[language.rust.call]]
kind = "chain-read"
find = ['\.call\(\)', '\.balance\(']
unless = ['mock\.']
[[language.rust.call]]
kind = "site-read"
find = ['http\.get\(']
[language.script]
files = [".ts"]
comment = '^\s*//'
[[language.script.call]]
kind = "site-write"
find = ['method: .POST']
[[language.script.call]]
kind = "site-read"
find = ['\bfetch\(']
"#;

/// The settings of a build whose `outside.toml` holds `text`.
fn read(text: &str) -> Result<OutsideCalls, OutsideCallsError> {
    let folder = tempfile::tempdir().expect("a folder");
    fs::write(folder.path().join("outside.toml"), text).expect("the settings");
    OutsideCalls::of(&Build::at(folder.path()))
        .map(|settings| settings.expect("the file"))
}

/// The calls of a file at `path` that a change gave `text`, by `patch`.
fn calls(path: &str, patch: &str, text: &str) -> Vec<OutsideCall> {
    let changed = ChangedFile { path, patch, text };
    read(SETTINGS).expect("the settings").calls(&changed)
}

/// The calls of a new file at `path` that holds `text`.
fn calls_in(path: &str, text: &str) -> Vec<OutsideCall> {
    let added: String = text.lines().map(|line| format!("+{line}\n")).collect();
    let patch = format!("@@ -0,0 +1,{} @@\n{added}", text.lines().count());
    calls(path, &patch, text)
}

/// Each call's kind and line.
fn found(calls: &[OutsideCall]) -> Vec<(String, usize)> {
    calls
        .iter()
        .map(|call| (call.kind.to_string(), call.line))
        .collect()
}

/// Breaks: count no equal line before it, and the second call has the first one's id; number the calls from the
/// patch's own start, and each line is wrong.
#[test]
fn a_changed_call_is_known_by_its_text_and_its_number_among_equal_lines() {
    let text = "let a = node.call();\nlet b = 1;\n  let a = node.call();\n";
    let patch = "@@ -1,2 +1,3 @@\n let a = node.call();\n-let b = 0;\n+let b = 1;\n+  let a = node.call();\n";
    let id = CallId {
        file: "src/a.rs".to_owned(),
        text: "let a = node.call();".to_owned(),
        nth: 2,
    };
    let kind = "chain-read".parse().expect("a kind");
    assert_eq!(
        calls("src/a.rs", patch, text),
        [OutsideCall { id, kind, line: 3 }]
    );
}

/// Break: open a new statement at each line, and the first read is two calls.
#[test]
fn the_lines_of_one_statement_are_one_call() {
    let text = "let a = node.balance(b)\n    .call()\n    .await;\nlet b = node.call();\nrun(|| {\n    node.call();\n    \
                http.get(url);\n})\n";
    let rust = found(&calls_in("src/a.rs", text));
    let kinds = [
        ("chain-read", 1),
        ("chain-read", 4),
        ("chain-read", 6),
        ("site-read", 7),
    ];
    assert_eq!(rust, kinds.map(|(kind, line)| (kind.to_owned(), line)));
    let bare = "const a = await fetch(one)\nconst b = await fetch(two)\n";
    assert_eq!(
        calls_in("src/a.ts", bare).len(),
        2,
        "no semicolon ends these"
    );
}

/// Breaks: end a statement at each `{`, and the post is two calls; keep the first line's kind, and it is a read.
#[test]
fn the_first_pattern_that_a_line_of_the_statement_matches_gives_its_kind() {
    let text = "const a = await fetch(url, {\n  headers: {\n    accept: '*',\n  },\n  method: 'POST',\n})\nif (a) {\n  \
                await fetch(url)\n}\n";
    let kinds =
        [("site-write", 1), ("site-read", 8)].map(|(kind, line)| (kind.to_owned(), line));
    assert_eq!(found(&calls_in("src/a.ts", text)), kinds);
}

/// Break: take each added line for a new one, and the moved call is found.
#[test]
fn a_line_that_only_moves_is_no_change() {
    let text = "if ready {\n    node.call();\n    node.balance(a);\n}\n";
    let patch = "@@ -1,1 +1,4 @@\n-node.call();\n+if ready {\n+    node.call();\n+    node.balance(a);\n+}\n";
    assert_eq!(
        found(&calls("src/a.rs", patch, text)),
        [("chain-read".to_owned(), 3)]
    );
}

/// Breaks: ask only of a changed line that calls, and the lost limit and the new argument are missed; count each line
/// that is taken away, and the indented one and the swapped ones are found.
#[test]
fn a_call_changes_with_any_line_of_its_statement() {
    let one = [("site-read".to_owned(), 1)];
    let lost = "@@ -1,4 +1,3 @@\n let a = http.get(url)\n-    .timeout(LIMIT)\n     .send();\n done();\n";
    let left = "let a = http.get(url)\n    .send();\ndone();\n";
    assert_eq!(found(&calls("src/a.rs", lost, left)), one);
    let last = "@@ -1,2 +1,1 @@\n fetch(url)\n-  .timeout(LIMIT)\n";
    assert_eq!(
        found(&calls("src/a.ts", last, "fetch(url)\n")),
        one,
        "the file's last line"
    );
    let argument = "@@ -1,3 +1,4 @@\n http.get(\n     url,\n+    agent,\n );\n";
    let text = "http.get(\n    url,\n    agent,\n);\n";
    assert_eq!(found(&calls("src/a.rs", argument, text)), one);
    let beside = "@@ -1,3 +1,2 @@\n-let b = 1;\n http.get(url);\n-let c = 2;\n done();\n";
    assert_eq!(
        calls("src/a.rs", beside, "http.get(url);\ndone();\n"),
        [],
        "other statements"
    );
    let indented = "@@ -1,3 +1,3 @@\n http.get(\n-  url,\n+    url,\n );\n";
    assert_eq!(calls("src/a.rs", indented, "http.get(\n    url,\n);\n"), []);
    let up = "@@ -1,4 +1,4 @@\n http.get(url)\n+    .b()\n     .a()\n-    .b()\n     .send();\n";
    let down = "@@ -1,4 +1,4 @@\n http.get(url)\n-    .a()\n     .b()\n+    .a()\n     .send();\n";
    let swapped = "http.get(url)\n    .b()\n    .a()\n    .send();\n";
    assert_eq!(calls("src/a.rs", up, swapped), [], "a line moved up");
    assert_eq!(calls("src/a.rs", down, swapped), [], "a line moved down");
}

/// Breaks: leave out the tests' marks, the comments, the declared names or `unless`, and a line more is found.
#[test]
fn a_test_a_comment_a_declaration_and_an_exception_call_nobody() {
    let text = "#[cfg(test)]\nmod tests {\n    fn a() {\n        node.call();\n    }\n}\n// node.call();\nfn \
                get(a: u8) -> u8 { http.get(a) }\nmock.call();\nnode.call();\n";
    assert_eq!(
        found(&calls_in("src/a.rs", text)),
        [("chain-read".to_owned(), 10)]
    );
    assert_eq!(calls_in("src/a.md", text), [], "a file of no language");
    assert_eq!(calls_in("crates/a/tests/a.rs", text), [], "a test's file");
    let settings = read(SETTINGS).expect("the settings");
    assert!(settings.reads("src/a.rs") && !settings.reads("crates/a/tests/a.rs"));
}

/// Break: check no name, and the settings are read.
#[test]
fn settings_that_name_a_kind_or_a_question_they_lack_are_refused() {
    let refused = |from: &str, to: &str| {
        read(&SETTINGS.replacen(from, to, 1))
            .expect_err("a refusal")
            .to_string()
    };
    let kind = refused("kind = \"site-read\"", "kind = \"key\"");
    assert_eq!(
        kind,
        "outside.toml: a call of rust has the kind key, which [kind] does not hold"
    );
    let asked = refused("asks = [\"silent\"]", "asks = [\"behind\"]");
    assert_eq!(
        asked,
        "outside.toml: chain-read asks behind, which [question] does not hold"
    );
    let example = refused("question = \"silent\"", "question = \"empty\"");
    assert_eq!(
        example,
        "outside.toml: [example] asks empty, which [question] does not hold"
    );
}

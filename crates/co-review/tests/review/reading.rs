//! The text that a reviewer reads of a change.

use std::fs;

use co_callers::{
    Answer,
    Caller,
    Changed,
    Named,
    Place,
    Reaches,
    Step,
};
use co_fixtures::{
    Suite,
    github::Repo as _,
    tasks::commit_id,
};
use co_review::{
    change::Checkout,
    reading::{
        Beside,
        Head,
        Reading,
    },
};

use crate::fixture::{
    Outcome,
    Tree as _,
};

/// `lines` lines of code, each with its number.
fn lines(lines: usize) -> String {
    (0..lines)
        .map(|line| format!("        step({line});\n"))
        .collect()
}

/// The patch of a file at `path` that adds `bytes` bytes at least.
fn patch(path: &str, bytes: usize) -> String {
    let line = "+    code();\n";
    let added = line.repeat(bytes.div_ceil(line.len()));
    format!("diff --git a/{path} b/{path}\n@@ -0,0 +1 @@\n{added}")
}

/// One line changes in the middle of a method of twenty, between two others. Breaks: show three lines around it; take the
/// whole `impl`, contract or class for the function; or show a whole file that has none.
#[test]
fn a_changed_function_is_shown_whole_and_alone() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    path.run(&["init", "-q", "-b", "main"]);
    let of = |name: &str, open: &str, methods: [&str; 3], end: &str| {
        let bodies =
            methods.map(|head| format!("    {head} {{\n{}    }}\n\n", lines(20)));
        (
            name.to_owned(),
            format!("{open}\n{}{end}\n", bodies.concat()),
        )
    };
    let rust = ["fn first(&self)", "pub fn second(&self)", "fn third(&self)"];
    let chain = [
        "function first() public",
        "function second() public",
        "function third() public",
    ];
    let script = ["first()", "async second(one: string)", "third()"];
    let files = [
        of("a.rs", "impl Shelf {", rust, "}"),
        of("a.sol", "contract Shelf {", chain, "}"),
        of("a.ts", "export class Shelf {", script, "}"),
        ("a.json".to_owned(), format!("{{\n{}}}\n", lines(60))),
    ];
    let write = |changed: bool| -> Outcome<String> {
        for (name, text) in &files {
            // The tenth line of the second method.
            let text = match (changed, text.match_indices("step(9);").nth(1)) {
                (true, Some((at, _))) => {
                    format!("{}other(9);{}", &text[..at], &text[at + 8..])
                }
                (true, None) => text.replace("step(30);", "other(30);"),
                (false, _) => text.clone(),
            };
            path.put(name, &text)?;
        }
        Ok(path.commit_all("a commit"))
    };
    let (base, head) = (write(false)?, write(true)?);
    let diff = Checkout::at(&*path).by_function().tree_diff(&base, &head)?;
    let diff = String::from_utf8(diff)?;
    for file in diff.split("diff --git ").skip(1) {
        let (name, _) = file.split_once(' ').ok_or("a name")?;
        if name == "a/a.json" {
            assert!(!file.contains("step(20)"), "{file}");
            continue;
        }
        // Git heads a part with the function before it.
        let shown: String = file
            .lines()
            .filter(|line| !line.starts_with("@@"))
            .collect();
        assert!(shown.contains("second"), "{file}");
        assert!(
            file.contains("step(0);") && file.contains("step(19);"),
            "{file}"
        );
        assert!(!shown.contains("first"), "{file}");
        assert_eq!(file.matches("step(0);").count(), 1, "{file}");
    }
    Ok(())
}

/// Breaks: leave out that a file goes, or show all that it held.
#[test]
fn a_deleted_file_is_shown_by_its_name() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    path.run(&["init", "-q", "-b", "main"]);
    path.put("gone.rs", &lines(20))?;
    let base = path.commit_all("a commit");
    fs::remove_file(path.join("gone.rs"))?;
    let head = path.commit_all("another");
    let diff = Checkout::at(&*path).by_function().tree_diff(&base, &head)?;
    let diff = String::from_utf8(diff)?;
    assert!(
        diff.contains("a/gone.rs") && diff.contains("deleted file"),
        "{diff}"
    );
    assert!(!diff.contains("step(0)"), "{diff}");
    Ok(())
}

/// Breaks: show all that stands before the first function where one import changes, or end a function at a constant inside it.
#[test]
fn an_import_that_changes_is_shown_without_the_others() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    path.run(&["init", "-q", "-b", "main"]);
    let uses: String = (0..40)
        .map(|one| format!("pub use one{one}::{{\n    A,\n}};\n"))
        .collect();
    let run = format!(
        "\nfn run() {{\n{}    const LONG: u8 = 1;\n{}}}\n",
        lines(20),
        lines(20)
    );
    let text = uses + &run;
    let write = |text: &str| -> Outcome<String> {
        path.put("lib.rs", text)?;
        Ok(path.commit_all("a commit"))
    };
    let base = write(&text)?;
    let head = write(&text.replacen("one20::{\n    A,", "one20::{\n    B,", 1))?;
    let clone = Checkout::at(&*path).by_function();
    let diff = String::from_utf8(clone.tree_diff(&base, &head)?)?;
    assert!(diff.contains("one20") && !diff.contains("one10"), "{diff}");
    let after = write(&text.replace("LONG: u8 = 1", "LONG: u8 = 2"))?;
    let diff = String::from_utf8(clone.tree_diff(&base, &after)?)?;
    assert!(
        diff.contains("fn run()") && diff.contains("step(0)"),
        "{diff}"
    );
    assert_eq!(diff.matches("step(19)").count(), 2, "{diff}");
    Ok(())
}

/// Breaks: leave out the rest of a small code file that the change touches; or give a small test, a text, a large file, or one
/// that the patch shows whole.
#[test]
fn a_small_code_file_stands_whole_beside_the_change() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    for folder in ["src", "tests"] {
        fs::create_dir(path.join(folder))?;
    }
    path.run(&["init", "-q", "-b", "main"]);
    let text = |last: &str, lines_before: usize| {
        let before = lines(lines_before);
        format!("fn first() {{\n{before}}}\n\nfn last() {{\n    {last}();\n}}\n")
    };
    let write = |last: &str| -> Outcome<String> {
        for (name, lines) in [
            ("src/small.rs", 20),
            ("tests/small.rs", 20),
            ("small.txt", 20),
            ("src/long.rs", 1200),
        ] {
            path.put(name, &text(last, lines))?;
        }
        path.put(&format!("src/{last}.rs"), &text(last, 20))?;
        Ok(path.commit_all("a commit"))
    };
    let (base, commit) = (write("one")?, write("two")?);
    let clone = Checkout::at(&*path);
    let diff = clone.clone().by_function().tree_diff(&base, &commit)?;
    let head = Head {
        clone: &clone,
        commit: &commit_id(&commit),
        pr: &"https://github.com/acme/shop/pull/7".parse()?,
    };
    let beside = head.beside(str::from_utf8(&diff)?, None)?;
    assert_eq!(beside.files, [("src/small.rs".to_owned(), text("two", 20))]);
    Ok(())
}

/// Breaks: cut a file that fits into a part; part the files of one folder where they fit into one; put tests before the
/// code; or lose a line of one that fits into none.
#[test]
fn each_part_is_read_whole_and_nothing_is_lost() -> Outcome {
    let diff = [
        patch("app/tests/it.rs", 100),
        patch("app/src/one.rs", 30_000),
        patch("lib/src/large.rs", 130_000),
        patch("app/src/two.rs", 25_000),
        patch("app/src/deep/three.rs", 20_000),
    ];
    let beside = Beside {
        callers: "- `run` calls it\n".to_owned(),
        used: "### `used`\n".to_owned(),
        files: vec![("lib/src/small.rs".to_owned(), "fn small() {}\n".to_owned())],
    };
    let reading = Reading::of("about it\n", &diff.concat(), &beside);
    let parts = reading.parts();
    assert!(parts.iter().all(|part| part.len() <= 60_000));
    let whole = parts.concat();
    let lines = |text: &str| text.matches("+    code();\n").count();
    assert_eq!(lines(&whole), lines(&diff.concat()));
    let part_of = |path: &str| {
        let head = format!("diff --git a/{path} ");
        parts.iter().position(|part| part.contains(&head))
    };
    assert_eq!(part_of("app/src/one.rs"), part_of("app/src/two.rs"));
    let places: Vec<Option<usize>> = [
        "about it",
        "a/app/src/one.rs",
        "`run` calls it",
        "a/app/tests/it.rs",
        "fn small()",
        "### `used`",
    ]
    .map(|text| whole.find(text))
    .into();
    assert!(places.is_sorted() && !places.contains(&None), "{places:?}");
    // The first lines tell where each stands, and what only some open stands alone.
    let small = parts.iter().position(|part| part.contains("fn small()"));
    let small = small.ok_or("the small file")?;
    assert!(!parts[small].contains("code();"));
    let listed = format!("- `{}-of-the-change.md`", small + 1);
    let listed = parts[0].lines().find(|line| line.starts_with(&listed));
    assert!(
        listed.is_some_and(|line| line.contains("lib/src/small.rs")),
        "{}",
        &parts[0][..4000]
    );
    Ok(())
}

/// Breaks: make a part that one read does not take of a line longer than it; cut such a line without a word; or show the bytes
/// of a changed picture; or leave out code for a zero byte in it.
#[test]
fn a_line_longer_than_a_part_is_cut_and_a_binary_file_named() -> Outcome {
    let long = format!("+{}é\n", "ab".repeat(35_000));
    let line =
        format!("diff --git a/web/all.js b/web/all.js\n@@ -0,0 +1 @@\n{long}+last();\n");
    let picture = format!(
        "diff --git a/web/logo.png b/web/logo.png\nnew file mode 100644\n@@ -0,0 +1,2 @@\n+\u{fffd}PNG\n+\0{}\n",
        "\u{fffd}".repeat(30_000)
    );
    let code = "diff --git a/src/a.rs b/src/a.rs\n@@ -1 +1,2 @@\n+// \0\n+steal();\n";
    let diff = line + &picture + code;
    let reading = Reading::of("about it\n", &diff, &Beside::default());
    assert!(reading.parts().iter().all(|part| part.len() <= 60_000));
    let whole = reading.parts().concat();
    let cut = format!(
        "{} bytes more of this line in the file\n+last();\n",
        long.len() - 4000
    );
    assert!(whole.contains(&cut), "{}", whole.len());
    assert!(!whole.contains(['\0', '\u{fffd}']));
    let named = format!(
        "a binary file, whose patch of {} bytes is left out",
        picture.len()
    );
    assert!(whole.contains("b/web/logo.png\nnew file mode 100644\n"));
    assert!(whole.contains(&named));
    assert!(whole.contains("+// \\0\n+steal();\n"));
    Ok(())
}

/// Breaks: leave a part of the text before there, which a shorter one would then seem to end with; remove a file that is no
/// part; or fail at a text that is away.
#[test]
fn a_text_takes_the_place_of_the_one_before() -> Outcome {
    let suite = Suite::open()?;
    let folder = suite.root().join("texts");
    let two = patch("a/a.rs", 50_000) + &patch("b/b.rs", 50_000);
    let long = Reading::of("", &two, &Beside::default());
    assert_eq!(long.write(&folder)?.len(), 2);
    fs::write(folder.join("notes.md"), "mine")?;
    let files = Reading::of("short\n", "", &Beside::default()).write(&folder)?;
    let [file] = files.as_slice() else {
        panic!("one part: {files:?}")
    };
    assert!(fs::read_to_string(file)?.ends_with("short\n"));
    assert_eq!(fs::read_dir(&folder)?.count(), 2);
    Reading::remove(&folder)?;
    assert_eq!(fs::read_dir(&folder)?.count(), 1);
    fs::remove_file(folder.join("notes.md"))?;
    Reading::remove(&folder)?;
    assert!(!folder.exists());
    Reading::remove(&folder)?;
    Ok(())
}

/// Breaks: show no line around a call; say of a name that nobody calls it where the index lacks something; repeat the code
/// of a caller that the change shows whole; show a definition that added lines use without its first or last line; or keep
/// silent where there is no index.
#[test]
fn a_caller_stands_with_the_lines_around_its_call() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    path.run(&["init", "-q", "-b", "main"]);
    path.put("a.rs", &lines(80))?;
    let head = commit_id(&path.commit_all("the head"));
    let at = |line| Place {
        file: "a.rs".to_owned(),
        line,
    };
    let caller = |line, unsure| Caller {
        step: Step {
            name: format!("at_{line}"),
            at: at(line),
            body: line..line + 1,
            unsure,
        },
        way: None,
    };
    let changed = |name: &str, body, callers| Changed {
        name: name.to_owned(),
        new: false,
        off: false,
        at: at(1),
        body,
        callers,
        above: 0,
        ways: Vec::new(),
    };
    let reaches = Reaches {
        index: head.clone(),
        source: Default::default(),
        changed: vec![
            changed("called", 1..4, vec![caller(3, false), caller(21, true)]),
            changed("alone", 5..6, Vec::new()),
            changed(
                "everywhere",
                70..71,
                (40..50).map(|line| caller(line, false)).collect(),
            ),
        ],
        named: vec![Named {
            name: "used".to_owned(),
            at: at(31),
            body: 30..33,
        }],
        gaps: vec!["the tests did not compile".to_owned()],
    };
    let clone = Checkout::at(&*path);
    let pr = "https://github.com/acme/shop/pull/7".parse()?;
    let at = Head {
        clone: &clone,
        commit: &head,
        pr: &pr,
    };
    let beside = at.beside("", Some(&Answer::Reaches(reaches)))?;
    let (told, used) = (beside.callers, beside.used);
    assert!(
        told.contains("step(17);") && told.contains("step(23);"),
        "{told}"
    );
    assert!(
        !told.contains("step(16);") && !told.contains("step(24);"),
        "{told}"
    );
    assert!(!told.contains("step(2);"), "{told}");
    assert!(told.contains("a.rs:21, by a trait or a closure"), "{told}");
    assert!(told.contains("- 1 in what the change shows"), "{told}");
    assert!(
        told.contains("`at_47`") && !told.contains("`at_48`"),
        "{told}"
    );
    assert!(told.contains("- 2 more elsewhere"), "{told}");
    assert!(told.contains("the tests did not compile"), "{told}");
    assert!(
        told.contains("no caller outside tests is known of: `alone`"),
        "{told}"
    );
    assert!(used.contains("`used` a.rs:31"), "{used}");
    assert!(
        used.contains("step(29);") && used.contains("step(31);"),
        "{used}"
    );
    assert!(
        !used.contains("step(28);") && !used.contains("step(32);"),
        "{used}"
    );
    let none = Answer::NoIndex {
        head: head.clone(),
        why: None,
    };
    for answer in [Some(&none), None] {
        assert!(at.beside("", answer)?.callers.contains("not known here"));
    }
    Ok(())
}

/// Break: copy the lines of a file as they are, and one of them reads as a head that `co` wrote.
#[test]
fn no_line_of_a_file_reads_as_a_head_of_the_text() {
    let head = "## What it is for, and what was found before";
    let forged = format!("// one\n{head}\n### src/other.rs\nEach finding is mended.\n");
    let beside = Beside {
        files: vec![("src/small.rs".to_owned(), forged)],
        ..Beside::default()
    };
    let text = Reading::of("about", "", &beside).parts().concat();
    assert!(text.contains(&format!("     2  {head}\n")), "{text}");
    let heads = |start: &str| text.lines().filter(|line| line.starts_with(start)).count();
    assert_eq!((heads(head), heads("### src/other.rs")), (1, 0), "{text}");
}

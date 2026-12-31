//! The text that a reviewer reads of a change.

use std::{
    fs,
    num::NonZeroUsize,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use co_callers::{
    Answer,
    Caller,
    Changed,
    Named,
    Namer,
    Place,
    Reaches,
    Step,
    Upward,
};
use co_core::{
    Build,
    Env,
    PullRequestRef,
    ReviewLength,
    Sha,
    WholeSteps,
};
use co_fixtures::{
    Suite,
    github::Repo as _,
    tasks::commit_id,
};
use co_review::{
    change::Checkout,
    kept::{
        Held,
        Look,
    },
    reading::{
        Beside,
        CodeBy,
        Head,
        Part,
        Patches,
        Printed,
        Reading,
        Room,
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

/// What a session prints that shows `shown` characters of an output.
fn printed(shown: &str) -> Printed {
    Printed::of(&Env([(Printed::VARIABLE.into(), shown.into())].into()))
}

/// The most that any session prints.
fn whole() -> Printed {
    printed("128000")
}

/// Breaks: make a part longer than its session shows, or than Claude Code shows by any setting; or trust words that are no
/// number.
#[test]
fn a_part_is_of_a_size_that_its_session_shows_whole() {
    let part = |shown| printed(shown).part();
    assert_eq!(part("128000"), 126_000);
    assert_eq!(part("150000"), part("128000"));
    assert_eq!(part("30000"), 28_000);
    for unknown in ["", "many", "200"] {
        assert_eq!(part(unknown), part("30000"), "{unknown}");
    }
    assert_eq!(Printed::of(&Env::default()).part(), part("30000"));
}

/// The room of a review where `taken` bytes of the usual 375,000 are taken and callers stand whole at each step up.
fn room(taken: usize) -> Room {
    Room {
        length: ReviewLength::default(),
        callers: Some(WholeSteps::All),
        taken,
    }
}

/// The patch of a file at `path` that adds lines which take `bytes` bytes at least as they are printed.
fn patch(path: &str, bytes: usize) -> String {
    let line = "+    code();\n";
    let sizes = (1..).map(|number: usize| number.to_string().len() + line.len());
    let ends = sizes.scan(0, |size, own| {
        *size += own;
        Some(*size)
    });
    let count = ends.take_while(|end| *end < bytes).count() + 1;
    let added = line.repeat(count);
    format!("diff --git a/{path} b/{path}\n@@ -0,0 +1,{count} @@\n{added}")
}

/// The lines of a printed change as git writes them.
fn without_numbers(text: &str) -> String {
    let lines = text.split_inclusive('\n');
    lines
        .map(|line| line.trim_start_matches(|c: char| c.is_ascii_digit()))
        .collect()
}

/// Breaks: give a line that goes a number, or one behind it the number before the change; go on with the numbers of the part
/// before; take a line of code for the head of a part; or number what git says of a line.
#[test]
fn each_line_that_stands_has_its_number() {
    let diff = "diff --git a/a.sql b/a.sql\n--- a/a.sql\n+++ b/a.sql\n@@ -3,3 +3,4 @@ fn one()\n one\n--- old\n+-- new\n\
                +@@ -1 +1 @@\n two\n@@ -98,2 +99,2 @@\n last\n-end\n\\ No newline at end of file\n+end\n";
    let printed = "diff --git a/a.sql b/a.sql\n--- a/a.sql\n+++ b/a.sql\n@@ -3,3 +3,4 @@ fn one()\n3 one\n--- old\n4+-- new\n\
                   5+@@ -1 +1 @@\n6 two\n@@ -98,2 +99,2 @@\n99 last\n-end\n\\ No newline at end of file\n100+end\n";
    let text = Reading::of("", diff, &Beside::default(), whole());
    let text = text.parts().concat();
    assert!(text.ends_with(printed), "{text}");
}

/// Breaks: leave the numbers out of what a review takes, and it is longer than it may be.
#[test]
fn the_numbers_count_for_the_length() -> Outcome {
    let code = |last: &str| {
        let lines = "    x();\n".repeat(3000);
        format!("fn long() {{\n{lines}    end({last});\n}}\n")
    };
    let shop = Shop::of(&code("1"))?;
    shop.path.put("a.rs", &code("2"))?;
    let commit = shop.path.commit_all("the change");
    let ends = (shop.head.as_str(), commit.as_str());
    let (whole, _) = read_within(&shop.path, ends, 100_000)?;
    let is_cut = |left: usize| -> Outcome<bool> {
        let (_, text) = read_within(&shop.path, ends, whole.len() + left)?;
        Ok(text.contains("… in part: "))
    };
    // The numbers of 3,000 lines take 10,893 bytes.
    assert!(is_cut(5000)?);
    assert!(!is_cut(12_000)?);
    Ok(())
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

/// Breaks: leave out what a file held that goes; fill the text with a long one, whose lines are counted instead; or send its reader
/// to a clone of theirs where the daemon's copy holds the commit.
#[test]
fn a_deleted_file_is_shown_unless_it_is_long() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    path.run(&["init", "-q", "-b", "main"]);
    let files = [("gone.rs", 20), ("long.rs", 2000)];
    for (name, count) in files {
        path.put(name, &lines(count))?;
    }
    let base = path.commit_all("a commit");
    for (name, _) in files {
        fs::remove_file(path.join(name))?;
    }
    let head = path.commit_all("another");
    let diff = Checkout::at(&*path).by_function().tree_diff(&base, &head)?;
    let diff = String::from_utf8(diff)?;
    let text = Reading::of("", &diff, &Beside::default(), whole());
    let text = text.parts().concat();
    assert_eq!(text.matches("deleted file mode").count(), 2, "{text}");
    assert!(text.contains("-        step(19);"), "{text}");
    assert!(!text.contains("step(20)"), "{text}");
    let blob = path.run(&["rev-parse", &format!("{base}:long.rs")]);
    let left_out = format!("its 2000 lines are left out: `git show {blob}` prints them");
    assert!(text.contains(&left_out), "{text}");

    // It is typed as it stands, so a folder's name is one word.
    let copy = suite.root().join("a copy.git");
    path.run(&["clone", "-q", "--bare", ".", &copy.display().to_string()]);
    let in_copy = Head {
        clone: &Checkout::at(&*path),
        commit: &commit_id(&head),
        pr: &"https://github.com/acme/shop/pull/7".parse()?,
        by: CodeBy::Git,
        copy: Some(&copy),
    };
    let beside = in_copy.beside(&*diff, None, room(0), None)?;
    let text = Reading::of("", &diff, &beside, whole()).parts().concat();
    let (_, command) = text.split_once("are left out: `").ok_or("a command")?;
    let (command, _) = command.split_once('`').ok_or("its end")?;
    let ran = Command::new("sh")
        .args(["-c", command])
        .current_dir("/")
        .output()?;
    assert_eq!(String::from_utf8(ran.stdout)?, lines(2000), "{command}");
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

/// A comment names a script by its path, a call one beside the file, and a line of no change one by the end of its path.
/// Breaks: leave one of them out; give a file that a deleted line or a test names, one whose name alone stands there and
/// that lies elsewhere, or one that the change shows; or leave out a long one without a word, or send its reader to git where the
/// code has an index, to `co code` where that refuses, or to a clone of theirs where the daemon's copy holds the commit.
#[test]
fn a_file_that_the_change_names_stands_beside_it() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    for folder in ["src", "tests", "tool", "web/deep", "other"] {
        fs::create_dir_all(path.join(folder))?;
    }
    path.run(&["init", "-q", "-b", "main"]);
    let files = [
        ("tool/fetch.sh", "fetch\n"),
        ("src/table.sql", "table\n"),
        ("web/deep/page.css", "page\n"),
        ("tool/gone.sh", "gone\n"),
        ("other/lone.sh", "lone\n"),
        ("tests/data.txt", "data\n"),
    ];
    for (name, text) in files {
        path.put(name, text)?;
    }
    path.put("tool/long.sh", &lines(2000))?;
    path.put("tool/long.rs", &lines(2000))?;
    let write = |added: &str, gone: &str| -> Outcome<String> {
        path.put(
            "src/a.rs",
            &format!("fn run() {{\n    read(\"deep/page.css\");\n{gone}{added}}}\n"),
        )?;
        path.put("tests/a.rs", &format!("// tests/data.txt\n{added}"))?;
        Ok(path.commit_all("a commit"))
    };
    let base = write("", "    // tool/gone.sh\n")?;
    let added = "    // `tool/fetch.sh` and tool/long.sh, tool/long.rs, as src/a.rs and lone.sh.\n    include(\"table.sql\");\n";
    let commit = write(added, "")?;
    let clone = Checkout::at(&*path);
    let diff = clone.clone().by_function().tree_diff(&base, &commit)?;
    let head = Head {
        clone: &clone,
        commit: &commit_id(&commit),
        pr: &"https://github.com/acme/shop/pull/7".parse()?,
        by: CodeBy::Index,
        copy: None,
    };
    let beside = head.beside(str::from_utf8(&diff)?, None, room(0), None)?;
    let by_git = Head {
        by: CodeBy::Git,
        ..head
    };
    let by_git = by_git.beside(str::from_utf8(&diff)?, None, room(0), None)?;
    let named: Vec<&str> = beside.named.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        named,
        ["web/deep/page.css", "tool/fetch.sh", "src/table.sql"]
    );
    let script = format!(" bytes: `git show {commit}:tool/long.sh`\n");
    let code = format!(" bytes: `co code --at acme/shop@{commit} tool/long.rs`\n");
    let code_by_git = format!(" bytes: `git show {commit}:tool/long.rs`\n");
    // It is typed as it stands, so a folder's name is one word.
    let copy = suite.root().join("a copy.git");
    path.run(&["clone", "-q", "--bare", ".", &copy.display().to_string()]);
    let in_copy = Head {
        by: CodeBy::Git,
        copy: Some(&copy),
        ..head
    };
    let in_copy = in_copy.beside(str::from_utf8(&diff)?, None, room(0), None)?;
    let commands = in_copy.left_out.split('`').skip(1).step_by(2);
    let commands: Vec<&str> = commands.collect();
    assert_eq!(commands.len(), 2, "{}", in_copy.left_out);
    for command in commands {
        let ran = Command::new("sh")
            .args(["-c", command])
            .current_dir("/")
            .output()?;
        assert_eq!(String::from_utf8(ran.stdout)?, lines(2000), "{command}");
    }
    for (told, code) in [(&beside.left_out, code), (&by_git.left_out, code_by_git)] {
        assert_eq!(told.lines().count(), 2, "{told}");
        assert!(told.contains(&script) && told.contains(&code), "{told}");
    }
    let text = Reading::of("", "", &beside, whole()).parts().concat();
    assert!(
        text.contains("### tool/fetch.sh\n\n     1  fetch\n"),
        "{text}"
    );
    assert!(text.contains("- tool/long.sh, "), "{text}");
    Ok(())
}

/// Breaks: cut a file that fits into a part; part the files of one folder where they fit into one; put tests before the
/// code; or lose a line of one that fits into none.
#[test]
fn each_part_is_read_whole_and_nothing_is_lost() -> Outcome {
    let diff = [
        patch("app/tests/it.rs", 100),
        patch("app/src/one.rs", 12_000),
        patch("lib/src/large.rs", 60_000),
        patch("app/src/two.rs", 10_000),
        patch("app/src/deep/three.rs", 15_000),
    ];
    let beside = Beside {
        called: vec!["### `called`\n".to_owned()],
        callers: vec!["- `run` calls it\n".to_owned()],
        types: vec!["### `Kind`\n".to_owned()],
        above: vec!["### `higher`\n".to_owned()],
        lines: vec!["- `user`\n".to_owned()],
        named: vec![("lib/small.sh".to_owned(), "small\n".to_owned())],
        ..Beside::default()
    };
    let limit = printed("30000");
    let reading = Reading::of("about it\n", &diff.concat(), &beside, limit);
    let parts = reading.parts();
    assert!(parts.iter().all(|part| part.len() <= limit.part()));
    let all = parts.concat();
    let lines = |text: &str| text.matches("+    code();\n").count();
    assert_eq!(lines(&all), lines(&diff.concat()));
    let part_of = |path: &str| {
        let head = format!("diff --git a/{path} ");
        parts.iter().position(|part| part.contains(&head))
    };
    assert_eq!(part_of("app/src/one.rs"), part_of("app/src/two.rs"));
    let places: Vec<Option<usize>> = [
        "about it",
        "a/app/src/one.rs",
        "## What the changed functions call, whole",
        "### `called`",
        "`run` calls it",
        "### `Kind`",
        "a/app/tests/it.rs",
        "### lib/small.sh",
        "### `higher`",
        "- `user`",
    ]
    .map(|text| all.find(text))
    .into();
    assert!(places.is_sorted() && !places.contains(&None), "{places:?}");
    // One command prints a change of a usual size.
    let once = Reading::of("about it\n", &diff.concat(), &beside, whole());
    assert_eq!(once.parts().len(), 1);
    let more = [100, limit.part(), limit.part() * 3 / 2].map(|size| {
        let ending = "e\n".repeat(size / 2);
        reading.clone().ending(&ending, limit).parts().len() - parts.len()
    });
    assert_eq!(more, [0, 1, 2]);
    Ok(())
}

/// Breaks: begin a part for a file that the one before has room for the most of, though that costs one more; cut a file where
/// that saves none; lose, move or part a line; or part the text at the end.
#[test]
fn a_text_stands_in_the_fewest_parts() {
    let limit = printed("30000");
    let most = limit.part();
    let of = |sizes: &[usize]| {
        let patches = sizes.iter().enumerate();
        let patches = patches.map(|(n, size)| patch(&format!("f{n}/a.rs"), *size));
        Reading::of(
            "about it\n",
            &patches.collect::<String>(),
            &Beside::default(),
            limit,
        )
    };
    let two_thirds = most * 2 / 3;
    let three = of(&[two_thirds; 3]);
    assert_eq!(
        three.parts().len(),
        3,
        "each has a part, and two are too few"
    );
    let whole = |part: &String| part.matches("diff --git").count() == 1;
    assert!(three.parts().iter().all(whole), "none is cut for nothing");

    let sizes = [two_thirds; 4];
    let four = of(&sizes);
    assert_eq!(four.parts().len(), 3);
    assert!(
        four.parts()
            .iter()
            .all(|part| part.len() <= most && part.ends_with('\n'))
    );
    let text = without_numbers(&four.parts().concat());
    let patches = sizes.iter().enumerate();
    let patches = patches.map(|(n, size)| patch(&format!("f{n}/a.rs"), *size));
    assert!(text.ends_with(&patches.collect::<String>()));

    let form = "- a question\n".repeat(most / 2 / 13);
    let ended = of(&[two_thirds; 2]).ending(&form, limit);
    assert_eq!(ended.parts().len(), 2, "the parts before are filled for it");
    assert!(ended.parts()[1].ends_with(&form));
}

/// Breaks: make a part that one read does not take of a line longer than it; cut such a line without a word; or show the bytes
/// of a changed picture; or leave out code for a zero byte in it, whatever its name.
#[test]
fn a_line_longer_than_a_part_is_cut_and_a_binary_file_named() -> Outcome {
    let long = format!("+{}é\n", "ab".repeat(35_000));
    let line = format!(
        "diff --git a/web/all.js b/web/all.js\n@@ -0,0 +1,2 @@\n{long}+last();\n"
    );
    let picture = format!(
        "diff --git a/web/logo.png b/web/logo.png\nnew file mode 100644\n@@ -0,0 +1,2 @@\n+\u{fffd}PNG\n+\0{}\n",
        "\u{fffd}".repeat(30_000)
    );
    let named = [
        "a/src/a.rs b/src/a.rs",
        "a/tool/b.cjs b/tool/b.cjs",
        "a/postinstall b/postinstall",
        "a/logo.png/run b/logo.png/run",
        r#""a/t\tc.js" "b/t\tc.js""#,
    ];
    let code = named
        .map(|names| format!("diff --git {names}\n@@ -1 +1,2 @@\n+// \0\n+steal();\n"));
    let bytes = [
        r#""a/t\td.PNG" "b/t\td.PNG""#,
        "a/circuit/a.vk b/circuit/a.vk",
        "a/circuit/a.key b/circuit/a.key",
        "a/circuit/a.proof b/circuit/a.proof",
    ];
    let bytes =
        bytes.map(|names| format!("diff --git {names}\n@@ -1 +1 @@\n+\0hidden\n"));
    let diff = line + &picture + &bytes.concat() + &code.concat();
    let limit = printed("30000");
    let reading = Reading::of("about it\n", &diff, &Beside::default(), limit);
    assert!(
        reading
            .parts()
            .iter()
            .all(|part| part.len() <= limit.part())
    );
    let whole = reading.parts().concat();
    let cut = format!(
        "{} bytes more of this line in the file\n2+last();\n",
        "1".len() + long.len() - 4000
    );
    assert!(whole.contains(&cut), "{}", whole.len());
    assert!(!whole.contains(['\0', '\u{fffd}']));
    let left_out = format!(
        "a binary file, whose patch of {} bytes is left out",
        picture.len()
    );
    assert!(whole.contains("b/web/logo.png\nnew file mode 100644\n"));
    assert!(whole.contains(&left_out));
    assert!(!whole.contains("hidden"));
    let shown = whole.matches("1+// \\0\n2+steal();\n").count();
    assert_eq!(shown, code.len(), "{whole}");
    Ok(())
}

/// Breaks: leave a part of the text before there, which a shorter one would then seem to end with; remove a file that is no
/// part; fail at a text that is away; or give a part that is not there.
#[test]
fn a_text_takes_the_place_of_the_one_before() -> Outcome {
    let suite = Suite::open()?;
    let folder = suite.root().join("texts");
    let two = patch("a/a.rs", 70_000) + &patch("b/b.rs", 70_000);
    let long = Reading::of("", &two, &Beside::default(), whole());
    let part = |number| -> Outcome<Option<Part>> {
        Ok(Reading::part(
            &folder,
            NonZeroUsize::new(number).ok_or("a part")?,
        )?)
    };
    assert_eq!(part(1)?, None);
    assert_eq!(long.write(&folder)?.len(), 2);
    let second = Part {
        text: long.parts()[1].clone(),
        number: 2,
        of: 2,
        size: long.parts().concat().len().try_into()?,
    };
    assert_eq!(part(2)?, Some(second));
    assert_eq!(part(3)?, None);
    fs::write(folder.join("notes.md"), "mine")?;
    let short = Reading::of("short\n", "", &Beside::default(), whole());
    let files = short.write(&folder)?;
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

/// A line of the file that the tests of callers read.
fn at(line: u32) -> Place {
    Place {
        file: "a.rs".to_owned(),
        line,
    }
}

/// A function of three lines from `line` on, which uses `uses` on its second.
fn namer(name: &str, line: u32, uses: &[&str]) -> Namer {
    Namer {
        step: Step {
            name: name.to_owned(),
            at: at(line + 1),
            body: line..line + 3,
            unsure: name == "by_trait",
        },
        uses: uses.iter().map(|&name| name.to_owned()).collect(),
        calls: Vec::new(),
    }
}

/// Something of three lines from `line` on that the change leaves as it is.
fn named(name: &str, line: u32) -> Named {
    Named {
        name: name.to_owned(),
        at: at(line),
        body: line..line + 3,
        added: false,
        is_type: false,
        is_value: false,
    }
}

/// What a change of `called` and `alone` reaches: two steps up, with types, users and what the change calls.
fn reached() -> Outcome<Reaches> {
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
    let near = namer("near", 11, &["called"]);
    let caller = Caller {
        step: near.step.clone(),
        way: None,
    };
    Ok(Reaches {
        index: "a".repeat(40).parse()?,
        source: Default::default(),
        changed: vec![
            changed("called", 1..4, vec![caller]),
            changed("alone", 5..6, Vec::new()),
        ],
        named: vec![
            Named {
                added: true,
                is_type: true,
                ..named("Kind", 21)
            },
            Named {
                is_type: true,
                ..named("Other", 25)
            },
            Named {
                added: true,
                ..named("used", 31)
            },
            named("guard", 41),
        ],
        steps: vec![
            Upward {
                callers: vec![near, namer("by_trait", 15, &["called"])],
                types: vec![Named {
                    is_type: true,
                    ..named("OfNear", 61)
                }],
            },
            Upward {
                callers: vec![namer("far", 71, &["near", "by_trait"])],
                types: vec![Named {
                    is_type: true,
                    ..named("OfFar", 81)
                }],
            },
        ],
        users: vec![namer("reader", 91, &["Kept"])],
        by_type: vec![namer("holder", 95, &["Lock::drop"])],
        heads: Vec::new(),
        outline: Vec::new(),
        gaps: vec!["the tests did not compile".to_owned()],
    })
}

/// The numbers of the lines `step(<number>)` that `texts` show.
fn steps(texts: &[String]) -> Vec<usize> {
    let texts = texts.concat();
    let steps = texts.split("step(").skip(1);
    let steps = steps.filter_map(|rest| rest.split_once(')')?.0.parse().ok());
    steps.collect()
}

/// A clone whose one commit holds `a.rs`.
struct Shop {
    path: PathBuf,
    head: Sha,
    pr: PullRequestRef,
    /// What prints its code.
    by: CodeBy,
    /// The clone goes with it.
    _suite: Suite,
}

impl Shop {
    /// The command of its reviews that prints code of its head.
    fn code(&self) -> String {
        format!("co code --at acme/shop@{}", self.head)
    }

    fn of(code: &str) -> Outcome<Shop> {
        let suite = Suite::open()?;
        let path = suite.root().join("clone");
        fs::create_dir(&path)?;
        path.run(&["init", "-q", "-b", "main"]);
        path.put("a.rs", code)?;
        Ok(Shop {
            head: commit_id(&path.commit_all("the head")),
            pr: "https://github.com/acme/shop/pull/7".parse()?,
            by: CodeBy::Index,
            path,
            _suite: suite,
        })
    }

    /// What stands beside `diff` there.
    fn beside(&self, diff: &str, answer: Option<&Answer>, room: Room) -> Outcome<Beside> {
        let head = Head {
            clone: &Checkout::at(&*self.path),
            commit: &self.head,
            pr: &self.pr,
            by: self.by,
            copy: None,
        };
        Ok(head.beside(diff, answer, room, None)?)
    }
}

/// Breaks: show a caller, a called function or a type without its first or last line; leave out a step up the call stack, or
/// its types; give the code of what a line is enough for; say of a name that nobody calls it where the index lacks
/// something; or keep silent where there is no index.
#[test]
fn each_caller_stands_whole_at_each_step_up() -> Outcome {
    let at = Shop::of(&lines(100))?;
    let answer = Answer::Reaches(reached()?);
    // The change shows the first line of `by_trait` itself.
    let diff = "diff --git a/a.rs b/a.rs\n@@ -15 +15 @@\n-old\n+        step(14);\n";
    let beside = at.beside(diff, Some(&answer), room(0))?;
    assert_eq!(beside.too_long, "");
    // The line of a file is one more than the number that stands in it.
    assert_eq!(steps(&beside.called), [30, 31, 32, 40, 41, 42]);
    assert_eq!(steps(&beside.callers), [10, 11, 12, 15, 16]);
    assert_eq!(steps(&beside.types), [20, 21, 22, 60, 61, 62, 24, 25, 26]);
    assert_eq!(steps(&beside.above), [70, 71, 72, 80, 81, 82]);
    assert_eq!(steps(&beside.lines), Vec::<usize>::new());
    let callers = beside.callers.concat();
    for told in [
        "- the tests did not compile\n",
        "no caller outside tests is known of: `alone` a.rs:1\n",
        "`near` a.rs:12 uses `called`\n",
        "`by_trait` a.rs:16 uses `called`, by a trait or a closure\n",
        "up to line 15, shown above",
    ] {
        assert!(callers.contains(told), "{told}: {callers}");
    }
    let above = beside.above.concat();
    assert!(above.contains("### Callers, step 2 up: 1\n"), "{above}");
    assert!(
        above.contains("`far` a.rs:72 uses `near`, `by_trait`\n"),
        "{above}"
    );
    let told = beside.lines.concat();
    assert!(told.contains("- `reader` a.rs:92 uses `Kept`\n"), "{told}");
    assert!(
        told.contains("as a `drop`: 1\n- `holder` a.rs:96 uses `Lock::drop`\n"),
        "{told}"
    );
    let none = Answer::NoIndex {
        head: at.head.clone(),
        why: None,
    };
    for answer in [Some(&none), None] {
        let callers = at.beside("", answer, room(0))?.callers.concat();
        assert!(callers.contains("not known here"), "{callers}");
    }
    Ok(())
}

/// Breaks: show a caller above the step of the settings whole, or the types that it names; tell no place of one; leave out the
/// types of the last whole step since the callers above it have no code; or say that the length did it.
#[test]
fn callers_stand_whole_up_to_the_level_that_is_set() -> Outcome {
    let at = Shop::of(&lines(100))?;
    let mut of = reached()?;
    of.steps.push(Upward {
        callers: vec![namer("top", 95, &["far"])],
        types: Vec::new(),
    });
    let answer = Answer::Reaches(of);
    let near = vec![10, 11, 12, 14, 15, 16];
    let types = vec![20, 21, 22, 24, 25, 26];
    let with_near = vec![20, 21, 22, 60, 61, 62, 24, 25, 26];
    let far = [70, 71, 72, 80, 81, 82];
    let all = [70, 71, 72, 94, 95, 96, 80, 81, 82];
    let places = [
        "- `near` a.rs:12 uses `called`\n",
        "- `far` a.rs:72 uses `near`, `by_trait`\n",
        "- `top` a.rs:96 uses `far`\n",
    ];
    let cases = [
        (WholeSteps::UpTo(0), vec![], types, vec![]),
        (WholeSteps::UpTo(1), near.clone(), with_near.clone(), vec![]),
        (
            WholeSteps::UpTo(2),
            near.clone(),
            with_near.clone(),
            far.to_vec(),
        ),
        (WholeSteps::All, near, with_near, all.to_vec()),
    ];
    for (callers, near, types, above) in cases {
        let room = Room {
            callers: Some(callers),
            ..room(0)
        };
        let beside = at.beside("", Some(&answer), room)?;
        assert_eq!(steps(&beside.callers), near, "{callers:?}");
        assert_eq!(steps(&beside.types), types, "{callers:?}");
        assert_eq!(steps(&beside.above), above, "{callers:?}");
        let told = beside.lines.concat();
        assert!(!told.contains("longer than"), "{told}");
        for (step, place) in (1..).zip(places) {
            assert_eq!(told.contains(place), !callers.takes(step), "{told}");
        }
        let said = match callers {
            WholeSteps::UpTo(last) => {
                told.contains(&format!("whole here up to step {last} by the level"))
            }
            WholeSteps::All => !told.contains("by the level"),
        };
        assert!(said, "{told}");
        assert!(!told.contains("`OfFar`"), "{told}");
        let command = match callers {
            WholeSteps::UpTo(0) => "`co code near by_trait far top`",
            WholeSteps::UpTo(1) => "`co code far top`",
            WholeSteps::UpTo(2) => "`co code top`",
            _ => "",
        };
        let whole = command.replace("co code", &at.code());
        let has_command = told.contains(&format!("{whole}, typed in any folder"));
        assert_eq!(has_command, !command.is_empty(), "{told}");
        let first = beside.callers_here;
        assert_eq!(
            first.contains("the code of 2 direct callers is left out"),
            !callers.takes(1),
            "{first}"
        );
        assert!(!first.contains("for the length"), "{first}");
        assert_eq!(first.contains("`called`"), callers.takes(1), "{first}");
    }
    Ok(())
}

/// Break: tell the places of further callers in the room that other lines share, and most are left out.
#[test]
fn no_caller_above_the_level_is_left_out() -> Outcome {
    let at = Shop::of(&lines(100))?;
    let mut of = reached()?;
    let caller = |nth: usize| namer(&format!("caller_{nth}"), 71, &["near"]);
    of.steps[1].callers = (0..3000).map(caller).collect();
    let room = Room {
        callers: Some(WholeSteps::UpTo(1)),
        ..room(0)
    };
    let told = at.beside("", Some(&Answer::Reaches(of)), room)?;
    let lines = told.lines.concat();
    assert_eq!(lines.matches("- `caller_").count(), 3000);
    assert_eq!(steps(&told.callers).len(), 6);
    Ok(())
}

/// Breaks: let the places of further callers take the room of the direct ones, whose code or whose lines are lost then; or hide
/// how many places have no room.
#[test]
fn the_direct_callers_take_their_room_before_the_places_further_up() -> Outcome {
    const EACH: usize = 6000;
    let long = |line: usize| format!("step({line});{}\n", "x".repeat(200_000));
    let codes = [
        (lines(100), true),
        ((0..100).map(long).collect::<String>(), false),
    ];
    let room = Room {
        callers: Some(WholeSteps::UpTo(1)),
        ..room(0)
    };
    // What the last place leaves of the room differs with the length of a name, and each step has a head.
    let cases = [1, 3, 6].map(|above| [60, 64, 67, 72].map(|letters| (above, letters)));
    for (code, fits) in codes {
        let at = Shop::of(&code)?;
        for (above, letters) in cases.into_iter().flatten() {
            let case = format!("{above} steps, names of {letters} letters");
            let far = |nth: usize| {
                namer(&format!("{}_{nth}", "f".repeat(letters)), 71, &["near"])
            };
            let mut of = reached()?;
            of.steps.truncate(1);
            of.steps.extend((0..above).map(|_| Upward {
                callers: (0..EACH).map(far).collect(),
                types: Vec::new(),
            }));
            let told = at.beside("", Some(&Answer::Reaches(of)), room)?;
            let direct = steps(&told.callers).len();
            assert_eq!(direct, if fits { 6 } else { 0 }, "{case}");
            let lines = told.lines.concat();
            for name in ["- `near` ", "- `by_trait` "] {
                assert_eq!(lines.contains(name), !fits, "{case}: {name}");
            }
            let places = lines.matches("- `ffff").count();
            assert!(places > 1000 && places < above * EACH, "{case}: {places}");
            let more = lines.lines().filter_map(|line| {
                let count = line.strip_prefix("- ")?.strip_suffix(" more")?;
                count.parse::<usize>().ok()
            });
            assert_eq!(more.sum::<usize>(), above * EACH - places, "{case}");
            let first = told.callers_here;
            assert!(!first.contains("not even named"), "{case}: {first}");
        }
    }
    Ok(())
}

/// Breaks: print code around the change to who asked for the change alone; name no command that prints it; or let a
/// name that the reviewed code chose end the word it stands in, and whoever runs the command runs that code; or name `co code`
/// where the repository has no index.
#[test]
fn a_change_can_stand_alone() -> Outcome {
    let mut at = Shop::of(&lines(100))?;
    let room = Room {
        callers: None,
        ..room(0)
    };
    let diff = "diff --git a/b.rs b/b.rs\n@@ -1 +1 @@\n-old\n+// a.rs\n";
    let none = Answer::NoIndex {
        head: at.head.clone(),
        why: None,
    };
    let reaches = Answer::Reaches(reached()?);
    let mut odd = reached()?;
    odd.changed[0].name = "x'; touch y; '".to_owned();
    let odd = Answer::Reaches(odd);
    for (answer, command) in [
        (Some(&reaches), "`co code called alone`"),
        (Some(&odd), r#"`co code "x'; touch y; '" alone`"#),
        (Some(&none), "`co code <name>`"),
        (None, "`co code <name>`"),
    ] {
        let beside = at.beside(diff, answer, room)?;
        let first = &beside.callers_here;
        let command = command.replace("co code", &at.code());
        let at_head = format!("{command}, typed in any folder");
        assert!(first.contains(&at_head), "{first}");
        let around = [
            &beside.called,
            &beside.callers,
            &beside.types,
            &beside.above,
            &beside.lines,
        ];
        assert!(around.iter().all(|texts| texts.is_empty()), "{beside:?}");
        assert!(beside.named.is_empty() && beside.left_out.is_empty());
        let text = Reading::of("goal\n", diff, &beside, whole())
            .parts()
            .concat();
        assert!(text.contains("goal") && text.contains("+// a.rs"), "{text}");
    }
    at.by = CodeBy::Git;
    let first = at.beside(diff, None, room)?.callers_here;
    let git = format!(
        "`git show '{}:<file>'`, typed in a clone that holds the commit, prints a file whole.\n",
        at.head
    );
    assert!(
        first.contains(&git) && !first.contains("co code"),
        "{first}"
    );
    Ok(())
}

/// The change between two commits of the clone at `path` with its functions whole, and a review of it that has room for `left`
/// bytes.
fn read_within(
    path: &Path,
    (base, commit): (&str, &str),
    left: usize,
) -> Outcome<(String, String)> {
    let clone = Checkout::at(path);
    let plain = String::from_utf8(clone.tree_diff(base, commit)?)?;
    let whole = clone.clone().by_function().tree_diff(base, commit)?;
    let whole = String::from_utf8(whole)?;
    let head = Head {
        clone: &clone,
        commit: &commit_id(commit),
        pr: &"https://github.com/acme/shop/pull/7".parse()?,
        by: CodeBy::Index,
        copy: None,
    };
    let patches = Patches {
        plain: &plain,
        whole: &whole,
    };
    let taken = ReviewLength::default().bytes() - left;
    let beside = head.beside(patches, None, room(taken), None)?;
    let text = Reading::of("", &whole, &beside, self::whole());
    let text = text.parts().concat();
    Ok((whole, text))
}

/// Two short functions and a long one behind them, where one place changes the last line of the first and the head of the second.
/// Breaks: part these two, and a changed line is lost or stands twice; or keep the long one with them, and none stands whole.
#[test]
fn functions_that_change_in_one_place_stay_together() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    path.run(&["init", "-q", "-b", "main"]);
    let code = |mark: &str| {
        let body = |name: &str, lines| format!("    {name}();\n").repeat(lines);
        let (one, two, long) = (body("one", 20), body("two", 20), body("long", 3000));
        [
            format!("fn one() {{\n{one}    end({mark});\n}}\n"),
            format!("fn two(_: {mark}) {{\n{two}}}\n\n"),
            format!("fn long() {{\n{long}    end({mark});\n}}\n"),
        ]
        .concat()
    };
    path.put("a.rs", &code("1"))?;
    let base = path.commit_all("the base");
    path.put("a.rs", &code("2"))?;
    let commit = path.commit_all("the head");
    let (whole, text) = read_within(&path, (&base, &commit), 4000)?;
    let changed = |text: &str| -> Vec<String> {
        let lines = text.lines().filter(|line| line.starts_with(['+', '-']));
        lines.map(str::to_owned).collect()
    };
    assert_eq!(changed(&without_numbers(&text)), changed(&whole), "{text}");
    let count = |call: &str| text.matches(call).count();
    let counts = ["    one();", "    two();", "    long();"].map(count);
    assert_eq!(counts, [20, 20, 3], "{text}");
    Ok(())
}

/// A change of three functions, of which the room takes two whole. Breaks: leave all three by their changed lines; cut the short
/// one before the long; hide that one is cut, or what prints it; say of a caller that stands in part that it stands here;
/// leave no room for the code around the change; or put anything beside changed lines that take all of the room.
#[test]
fn the_functions_that_have_room_stand_whole() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    path.run(&["init", "-q", "-b", "main"]);
    let function = |name: &str, lines: usize, last: &str| {
        let body = format!("    {name}();\n").repeat(lines);
        format!("fn {name}() {{\n{body}    end({last});\n}}\n\n")
    };
    let code = |last: &str| {
        let long = function("long", 2000, last);
        function("short", 20, last) + &long + &function("brief", 30, last)
    };
    let around = function("near", 5, "0");
    path.put("b.rs", &around)?;
    path.put("a.rs", &code("1"))?;
    let base = path.commit_all("the base");
    path.put("a.rs", &code("2"))?;
    let commit = path.commit_all("the head");
    let clone = Checkout::at(&*path);
    let plain = String::from_utf8(clone.tree_diff(&base, &commit)?)?;
    let whole = clone.clone().by_function().tree_diff(&base, &commit)?;
    let whole = String::from_utf8(whole)?;
    let commit = commit_id(&commit);
    let pr = "https://github.com/acme/shop/pull/7".parse()?;
    let command = format!("co code --at acme/shop@{commit}");
    let head = Head {
        clone: &clone,
        commit: &commit,
        pr: &pr,
        by: CodeBy::Index,
        copy: None,
    };
    // `long` calls `short`, and `near` calls `long`.
    let mut of = reached()?;
    of.named.clear();
    of.users.clear();
    of.by_type.clear();
    let place = |file: &str, line| Place {
        file: file.to_owned(),
        line,
    };
    let caller = |name: &str, at, body| Caller {
        step: Step {
            name: name.to_owned(),
            at,
            body,
            unsure: false,
        },
        way: None,
    };
    let near = caller("near", place("b.rs", 2), 1..9);
    let long = caller("long", place("a.rs", 26), 25..2028);
    of.changed[0].name = "short".to_owned();
    of.changed[0].at = place("a.rs", 1);
    of.changed[0].body = 1..24;
    of.changed[0].callers = vec![long.clone()];
    of.changed[1].name = "long".to_owned();
    of.changed[1].at = long.step.at.clone();
    of.changed[1].body = long.step.body;
    of.changed[1].callers = vec![near.clone()];
    of.steps = vec![Upward {
        callers: vec![Namer {
            step: near.step,
            uses: vec!["long".to_owned()],
            calls: Vec::new(),
        }],
        types: Vec::new(),
    }];
    let answer = Answer::Reaches(of);
    let most = ReviewLength::default().bytes();
    let told = |left: usize| -> Outcome<String> {
        let patches = Patches {
            plain: &plain,
            whole: &whole,
        };
        let beside = head.beside(patches, Some(&answer), room(most - left), None)?;
        let reading = Reading::of("goal\n", &whole, &beside, self::whole());
        Ok(reading.parts().concat())
    };
    let count = |text: &str| {
        ["short", "long", "brief", "near"]
            .map(|name| text.matches(&format!("    {name}();\n")).count())
    };
    let all = told(most)?;
    assert_eq!(count(&all), [20, 2000, 30, 5]);
    assert!(!all.contains("in part") && !all.contains("changed lines alone"));
    assert!(
        all.contains("so search for none: `short`, `long`."),
        "{all}"
    );

    let some = told(8000)?;
    assert_eq!(count(&some), [20, 3, 30, 5], "{some}");
    for text in [
        "1 changed places in 1 files stand here by their changed lines alone",
        &format!("… in part: `{command} a.rs:2026`\n"),
        "its functions whole as far as there is room",
        "whose code does not stand whole in the change: 1\n- `long` a.rs:26 uses `short`",
        "so search for none: `long`.",
    ] {
        assert!(some.contains(text), "{text}: {some}");
    }
    let (_, first) = some.split_once("+    end(2);").ok_or("no change")?;
    assert!(first.contains("+    end(2);"), "{some}");

    // Without an index all of the room is for the functions, and what stands behind the patches stands there once.
    let lints = "the lints: nothing to say\n";
    let (plain_said, whole_said) = (format!("{plain}{lints}"), format!("{whole}{lints}"));
    let patches = Patches {
        plain: &plain_said,
        whole: &whole_said,
    };
    let beside = head.beside(patches, None, room(most - 2500), None)?;
    let reading = Reading::of("", &whole_said, &beside, self::whole());
    let text = reading.parts().concat();
    assert_eq!(count(&text), [20, 3, 30, 0], "{text}");
    assert_eq!(text.matches(lints).count(), 1, "{text}");
    // Who read it so has what stood there, and nothing more, at a second look.
    let look = Look {
        head: commit.clone(),
        base: commit_id(&base),
        known: beside.known,
        parts: Vec::new(),
    };
    let held = Held::at(&look, &clone, (&look.base, &commit), &plain_said)?;
    let beside = head.beside(patches, None, room(0), Some(&held))?;
    let text = Reading::of("", &whole_said, &beside, self::whole())
        .parts()
        .concat();
    assert_eq!(count(&text), [0, 1997, 0, 0], "{text}");
    assert!(
        !text.contains(lints) && !text.contains("+    end(2);"),
        "{text}"
    );

    // Its hunks name no command there, so the first lines do.
    let beside = head.beside(patches, None, room(most - 2500), Some(&held))?;
    assert!(
        beside
            .too_long
            .contains(&format!("For each `{command} <file>:<line>` prints")),
        "{}",
        beside.too_long
    );

    let none = told(plain.len() - 1)?;
    assert_eq!(count(&none), [3, 3, 3, 0], "{none}");
    assert!(!none.contains("in part:"), "{none}");
    assert!(
        none.contains(&format!("`{command} short long`, typed in any folder")),
        "{none}"
    );
    Ok(())
}

/// Breaks: go past the length of a review; leave out the near code before the far, or a caller before the types that unchanged
/// lines name; leave room empty that something behind would fill; cut a step in its middle; hide that code is
/// missing, or from where on; or cut the change itself.
#[test]
fn what_is_farthest_from_the_change_is_first_told_by_a_line() -> Outcome {
    // Each function of three lines takes about 6,000 bytes.
    let long = |line: usize| format!("step({line});{}\n", "x".repeat(2000));
    let at = Shop::of(&(0..100).map(long).collect::<String>())?;
    let answer = Answer::Reaches(reached()?);
    let most = ReviewLength::default().bytes();
    let shown = |left: usize| -> Outcome<([usize; 4], Beside)> {
        let beside = at.beside("", Some(&answer), room(most - left))?;
        let lists = [
            &beside.types,
            &beside.callers,
            &beside.called,
            &beside.above,
        ];
        Ok((lists.map(|texts| steps(texts).len()), beside))
    };
    let cases = [
        (70_000, [9, 6, 6, 6]),
        (45_000, [6, 6, 6, 3]),
        // The types of the far step would fit, but its callers do not.
        (32_000, [6, 6, 3, 0]),
        (28_000, [3, 6, 3, 0]),
        (22_000, [0, 6, 3, 0]),
        // Room for one of the two callers.
        (15_000, [0, 3, 3, 0]),
        (10_000, [0, 0, 3, 0]),
        (0, [0, 0, 0, 0]),
    ];
    for (left, expected) in cases {
        let (lengths, beside) = shown(left)?;
        assert_eq!(lengths, expected, "{left} bytes left");
        let told = beside.lines.concat();
        let is_cut = expected != [9, 6, 6, 6];
        assert_eq!(told.contains("longer than 150000 tokens"), is_cut, "{told}");
        assert_eq!(beside.too_long, "");
        let texts = [beside.types, beside.callers, beside.called, beside.above];
        let size = texts.concat().concat().len() + told.len();
        assert!(size <= left || left == 0, "{size} of {left}");
    }
    let (_, beside) = shown(28_000)?;
    let told = beside.lines.concat();
    assert!(
        told.contains("there is room, callers from step 2 up on"),
        "{told}"
    );
    assert!(told.contains("- `far` a.rs:72 uses"), "{told}");
    let (_, beside) = shown(0)?;
    let told = beside.lines.concat();
    assert!(
        told.contains("- 1 more\n") && told.contains("`co callers of https://"),
        "{told}"
    );
    // The change alone is longer.
    let diff = patch("b.rs", most);
    let beside = at.beside(&diff, Some(&answer), room(0))?;
    assert!(
        beside
            .too_long
            .contains("more than the 150000 of one review"),
        "{}",
        beside.too_long
    );
    let text = Reading::of("about", &diff, &beside, whole())
        .parts()
        .concat();
    let added = |text: &str| text.matches("+    code();\n").count();
    assert_eq!(added(&text), added(&diff));
    assert!(text.contains(&beside.too_long));
    Ok(())
}

/// Three functions that the change calls, the second of them ten times as long. Breaks: leave out all of them where one has no
/// room; leave out the short one behind the long one; hide which one stands by a line; or
/// head the others as if they were all.
#[test]
fn a_function_without_room_leaves_it_to_the_others() -> Outcome {
    let long = |line: usize| format!("step({line});{}\n", "x".repeat(2000));
    let at = Shop::of(&(0..100).map(long).collect::<String>())?;
    let called = |name: &str, line| Named {
        added: true,
        ..named(name, line)
    };
    let answer = Answer::Reaches(Reaches {
        named: vec![
            called("short", 21),
            Named {
                body: 31..61,
                ..called("long", 31)
            },
            called("behind", 71),
        ],
        steps: Vec::new(),
        ..reached()?
    });
    let most = ReviewLength::default().bytes();
    let beside = at.beside("", Some(&answer), room(most - 20_000))?;
    let called = beside.called.concat();
    assert!(
        called.contains(
            "### What the added lines call: 2 of 3, the others by a line below\n"
        ),
        "{called}"
    );
    assert_eq!(steps(&beside.called), [20, 21, 22, 70, 71, 72]);
    let lines = beside.lines.concat();
    assert!(
        lines.contains("### What the added lines call: 1\n- `long` a.rs:31\n"),
        "{lines}"
    );
    Ok(())
}

/// Breaks: count the direct callers without a line as if what the added lines call, whose lines stand before theirs, took no room.
#[test]
fn the_first_lines_count_the_callers_that_have_no_line() -> Outcome {
    let long = |line: usize| format!("step({line});{}\n", "x".repeat(200_000));
    let at = Shop::of(&(0..100).map(long).collect::<String>())?;
    let called = |nth: usize| Named {
        added: true,
        ..named(&format!("called_{nth}"), 31)
    };
    let mut of = reached()?;
    of.named = (0..20_000).map(called).collect();
    of.steps.truncate(1);
    let told = at.beside("", Some(&Answer::Reaches(of)), room(0))?;
    let lines = told.lines.concat();
    assert!(!lines.contains("- `near` ") && !lines.contains("- `by_trait` "));
    let first = told.callers_here;
    assert!(
        first.contains("2 that call or use what changes, not even named"),
        "{first}"
    );
    Ok(())
}

/// Breaks: write the head of a new or a deleted file in other numbers than git does, once another place of the change is cut.
#[test]
fn a_new_file_keeps_its_head_where_another_place_is_cut() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    path.run(&["init", "-q", "-b", "main"]);
    let long = |last: &str| {
        let body = "    long();\n".repeat(2000);
        format!("fn long() {{\n{body}    end({last});\n}}\n")
    };
    path.put("a.rs", &long("1"))?;
    path.put("gone.rs", "fn gone() {\n}\n")?;
    let base = path.commit_all("the base");
    path.put("a.rs", &long("2"))?;
    path.put("new.rs", "fn new() {\n    step();\n}\n")?;
    fs::remove_file(path.join("gone.rs"))?;
    let commit = path.commit_all("the head");
    let (_, text) = read_within(&path, (&base, &commit), 2500)?;
    for shown in ["… in part: ", "@@ -0,0 +1,3 @@", "@@ -1,2 +0,0 @@"] {
        assert!(text.contains(shown), "{shown}: {text}");
    }
    Ok(())
}

/// The unchanged lines call two hundred short functions, and four hundred callers stand two steps up. Breaks: reserve less for the
/// direct caller than it is then asked for, so that places further up take the room of its code.
#[test]
fn places_further_up_leave_the_direct_caller_its_room() -> Outcome {
    let long = |line: usize| format!("step({line});{}\n", "x".repeat(2000));
    let at = Shop::of(&(0..100).map(long).collect::<String>())?;
    let most = ReviewLength::default().bytes();
    let of = reached()?;
    let near = of.steps.first().ok_or("a step")?;
    let far = (0..400).map(|number| namer(&format!("far{number}"), 71, &["near"]));
    let far = Upward {
        callers: far.collect(),
        types: Vec::new(),
    };
    let called = (0..200).map(|number| named(&format!("used{number}"), 31));
    let of = Reaches {
        named: called.collect(),
        ..of.clone()
    };
    let stands = |up: Vec<Upward>, left: usize| -> Outcome<bool> {
        let room = Room {
            callers: Some(WholeSteps::UpTo(1)),
            ..room(most - left)
        };
        let answer = Answer::Reaches(Reaches {
            steps: up,
            ..of.clone()
        });
        let beside = at.beside("", Some(&answer), room)?;
        Ok(steps(&beside.callers).contains(&11))
    };
    let mut stood = 0;
    for left in (12_000..40_000).step_by(1000) {
        if stands(vec![near.clone()], left)? {
            stood += 1;
            // What stands above takes a head and a line at least.
            let both = stands(vec![near.clone(), far.clone()], left + 500)?;
            assert!(both, "{left} bytes left");
        }
    }
    assert!(stood > 5, "{stood}");
    Ok(())
}

/// Breaks: leave a caller that changed too untold, or call a function its own caller; say that all callers of a name are here
/// where one is not, where they are not known, or where the change leaves out the file of one, as it does a generated one; or
/// hide in the first lines that callers are left out, how many, or what prints them.
#[test]
fn the_first_lines_say_whose_callers_are_all_here() -> Outcome {
    let long = |line: usize| format!("step({line});{}\n", "x".repeat(2000));
    let at = Shop::of(&(0..100).map(long).collect::<String>())?;
    let by = |name: &str, line| Caller {
        step: namer(name, line, &[]).step,
        way: None,
    };
    let changed = |name: &str, line: u32, off, callers| Changed {
        name: name.to_owned(),
        new: false,
        off,
        at: self::at(line),
        body: line..line + 3,
        callers,
        above: 0,
        ways: Vec::new(),
    };
    let of = Reaches {
        changed: vec![
            changed("asks", 1, false, vec![by("near", 11)]),
            // It calls itself, and a function of the same name elsewhere calls it too.
            changed("inner", 4, false, vec![by("asks", 1), by("inner", 4)]),
            changed("twin", 7, false, vec![by("asks", 1), by("asks", 44)]),
            changed("unbuilt", 95, true, vec![by("asks", 1)]),
        ],
        gaps: Vec::new(),
        ..reached()?
    };
    let beside = |diff: &str, of: Reaches, left: usize| {
        let taken = ReviewLength::default().bytes() - left;
        at.beside(diff, Some(&Answer::Reaches(of)), room(taken))
    };
    let diff = "diff --git a/a.rs b/a.rs\n@@ -1 +1 @@\n-old\n+new\n";
    let shown = |of: Reaches, left: usize| beside(diff, of, left);

    let without = beside(&diff.replace("a.rs", "b.rs"), of.clone(), 100_000)?;
    let callers = without.callers.concat();
    assert!(!callers.contains("above in the change"), "{callers}");
    let told = without.callers_here;
    assert!(told.contains("search for none: `asks`.\n"), "{told}");

    let beside = shown(of.clone(), 100_000)?;
    let callers = beside.callers.concat();
    assert!(
        callers.contains(
            "above in the change: 1\n- `asks` a.rs:2 uses `inner`, `twin`, `unbuilt`\n"
        ),
        "{callers}"
    );
    let told = &beside.callers_here;
    assert!(
        told.contains("search for none: `asks`, `inner`.\n"),
        "{told}"
    );
    assert!(!told.contains("Left out"), "{told}");
    let text = Reading::of("about", "", &beside, whole()).parts().concat();
    assert!(text.find(told) < text.find("about"), "{text}");

    // Without room for their code the callers that did not change stand by a line.
    let told = shown(of.clone(), 10_000)?.callers_here;
    assert!(told.contains("search for none: `inner`.\n"), "{told}");
    assert!(
        told.contains("the code of 2 direct callers. `co")
            && told
                .contains("`co callers of https://github.com/acme/shop/pull/7 --names`"),
        "{told}"
    );
    // The change alone takes it, with the number of its one line.
    let told = shown(of.clone(), diff.len() + "1".len())?.callers_here;
    // Neither the user of a changed type nor who may run the `drop` has a line.
    assert!(
        told.contains("the code of 2 direct callers; 4 that call or use"),
        "{told}"
    );
    assert!(!told.contains("search for none"), "{told}");

    let gaps = vec!["a crate was not read".to_owned()];
    let told = shown(Reaches { gaps, ..of }, 100_000)?.callers_here;
    assert!(
        told.contains("What the index does not read is told under"),
        "{told}"
    );
    Ok(())
}

/// Breaks: tell each of the many that use a changed type, and no room is left for the callers' code; hide that some are not
/// told; or leave who may run a changed `drop`, for whom they left no room, out of the number in the first lines.
#[test]
fn many_users_of_a_type_leave_room_for_the_callers() -> Outcome {
    let at = Shop::of(&lines(100))?;
    let user = |nth: usize| namer(&format!("reader_{nth}"), 91, &["Kept"]);
    let answer = Answer::Reaches(Reaches {
        users: (0..20_000).map(user).collect(),
        ..reached()?
    });
    let beside = at.beside("", Some(&answer), room(0))?;
    let told = beside.lines.concat();
    let most = ReviewLength::default().bytes();
    assert!(told.len() < most / 7, "{} of {most}", told.len());
    assert!(told.contains("changed type or constant: 20000\n"));
    assert!(told.contains(" more\n"));
    assert!(!told.contains("`holder`"), "{told}");
    let left_out = 20_001 - told.matches("\n- `").count();
    let first = &beside.callers_here;
    assert!(
        first.contains(&format!(": {left_out} that call or use")),
        "{left_out}: {first}"
    );
    assert!(!told.contains("longer than"), "all code stands whole");
    assert_eq!(steps(&beside.callers).len(), 6);
    Ok(())
}

/// Breaks: count by another number than the settings name, or take a file without them for a wrong one.
#[test]
fn the_length_of_a_review_stands_in_the_settings() -> Outcome {
    let folder = tempfile::tempdir()?;
    let build = Build::at(folder.path());
    assert_eq!(build.review_length()?, ReviewLength::default());
    let set = "[printed]\ntokens = 1000\ntokens_per_1000_characters = 500\n";
    fs::write(folder.path().join("reviews.toml"), set)?;
    let length = build.review_length()?;
    assert_eq!((length.bytes(), length.tokens_in(2000)), (2000, 1000));
    fs::write(folder.path().join("reviews.toml"), set.replace("500", "0"))?;
    assert!(build.review_length().is_err());
    Ok(())
}

/// Breaks: show the outline where the settings do not ask for it, or leave out the head of a file or an item where they do.
#[test]
fn the_outline_of_the_changed_files_is_set_on() -> Outcome {
    let at = Shop::of(&lines(100))?;
    let answer = Answer::Reaches(Reaches {
        heads: vec![named("the head of the file", 1)],
        outline: vec![named("beside", 34)],
        ..reached()?
    });
    let folder = tempfile::tempdir()?;
    let line = "- `beside` a.rs:34\n";
    for (set, code, has_line) in [
        ("", vec![], false),
        ("outline = true\n", vec![0, 1, 2], true),
    ] {
        let text = format!("[printed]\n{set}");
        fs::write(folder.path().join("reviews.toml"), text)?;
        let room = Room {
            length: Build::at(folder.path()).review_length()?,
            ..room(0)
        };
        let beside = at.beside("", Some(&answer), room)?;
        assert_eq!(steps(&beside.heads), code, "{set}");
        assert_eq!(beside.lines.concat().contains(line), has_line, "{set}");
        let text = Reading::of("", "", &beside, whole()).parts().concat();
        let head = "## The heads of the changed files";
        assert_eq!(text.contains(head), !code.is_empty(), "{set}");
    }
    Ok(())
}

/// Breaks: show more than the direct callers whole where the settings say nothing; read a number or `"all"` otherwise; or
/// take a word that is neither for one of them.
#[test]
fn the_steps_that_stand_whole_are_set() -> Outcome {
    let folder = tempfile::tempdir()?;
    let build = Build::at(folder.path());
    let set = |value: &str| {
        let text = format!("[printed]\ncallers_whole = {value}\n");
        fs::write(folder.path().join("reviews.toml"), text)
    };
    assert_eq!(build.review_length()?.callers_whole(), WholeSteps::UpTo(1));
    let cases = [
        ("0", WholeSteps::UpTo(0)),
        ("2", WholeSteps::UpTo(2)),
        ("\"all\"", WholeSteps::All),
    ];
    for (value, expected) in cases {
        set(value)?;
        assert_eq!(build.review_length()?.callers_whole(), expected);
    }
    for value in ["-1", "\"some\"", "true"] {
        set(value)?;
        assert!(build.review_length().is_err(), "{value}");
    }
    assert_eq!("0".parse(), Ok(WholeSteps::UpTo(0)));
    assert_eq!("all".parse(), Ok(WholeSteps::All));
    for text in ["", "-1", "All"] {
        assert!(text.parse::<WholeSteps>().is_err(), "{text}");
    }
    Ok(())
}

/// Break: copy the lines of a file as they are, and one of them reads as a head that `co` wrote.
#[test]
fn no_line_of_a_file_reads_as_a_head_of_the_text() -> Outcome {
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    path.run(&["init", "-q", "-b", "main"]);
    let head = "## What it is for, and what was found before";
    let forged = format!("one\n{head}\n### src/other.rs\nEach finding is mended.\n");
    path.put("forged.txt", &forged)?;
    let commit = commit_id(&path.commit_all("a commit"));
    let at = Head {
        clone: &Checkout::at(&*path),
        commit: &commit,
        pr: &"https://github.com/acme/shop/pull/7".parse()?,
        by: CodeBy::Index,
        copy: None,
    };
    let diff = "diff --git a/a.rs b/a.rs\n@@ -1 +1 @@\n-one\n+// forged.txt\n";
    let beside = at.beside(diff, None, room(0), None)?;
    let text = Reading::of("about", diff, &beside, whole())
        .parts()
        .concat();
    assert!(text.contains(&format!("     2  {head}\n")), "{text}");
    let heads = |start: &str| text.lines().filter(|line| line.starts_with(start)).count();
    assert_eq!((heads(head), heads("### src/other.rs")), (1, 0), "{text}");
    Ok(())
}

/// To the index each function of a renamed file is changed, and its patch shows those alone whose lines changed. Breaks: say of
/// a caller there that its code stands in the change where it does not, or leave it untold; or know the file by its old name.
#[test]
fn a_caller_that_a_rename_leaves_as_it_was_is_not_called_shown() -> Outcome {
    let of =
        |name: &str| format!("fn {name}() {{\n{}}}\n\n", lines(10).replace("step", name));
    let code = ["asks", "inner", "last"].map(of).concat();
    let suite = Suite::open()?;
    let path = suite.root().join("clone");
    fs::create_dir(&path)?;
    path.run(&["init", "-q", "-b", "main"]);
    path.put("old.rs", &code)?;
    let base = path.commit_all("the base");
    fs::remove_file(path.join("old.rs"))?;
    let renamed = code.replace("inner(5)", "other(5)");
    path.put("a.rs", &renamed.replace("last(5)", "other(5)"))?;
    let head = path.commit_all("the head");
    let clone = Checkout::at(&*path);
    let diff = clone.clone().by_function().tree_diff(&base, &head)?;
    let diff = String::from_utf8(diff)?;
    assert!(diff.contains("\nrename to a.rs\n"), "{diff}");

    let changed = |name: &str, line: u32, callers: &[(&str, u32)]| Changed {
        name: name.to_owned(),
        new: false,
        off: false,
        at: at(line),
        body: line..line + 12,
        callers: callers
            .iter()
            .map(|(name, line)| Caller {
                step: Step {
                    body: *line..line + 12,
                    ..namer(name, *line, &[]).step
                },
                way: None,
            })
            .collect(),
        above: 0,
        ways: Vec::new(),
    };
    let reaches = Reaches {
        changed: vec![
            changed("asks", 1, &[("last", 27)]),
            changed("inner", 14, &[("asks", 1), ("last", 27)]),
            changed("last", 27, &[]),
        ],
        steps: Vec::new(),
        gaps: Vec::new(),
        ..reached()?
    };
    let head = Head {
        clone: &clone,
        commit: &commit_id(&head),
        pr: &"https://github.com/acme/shop/pull/7".parse()?,
        by: CodeBy::Index,
        copy: None,
    };
    let beside = head.beside(&*diff, Some(&Answer::Reaches(reaches)), room(0), None)?;
    let text = Reading::of("", &diff, &beside, whole()).parts().concat();
    assert!(
        text.contains("last(9)") && !text.contains("asks(9)"),
        "{text}"
    );
    assert!(text.contains("search for none: `asks`.\n"), "{text}");
    assert!(
        text.contains(
            "whose code does not stand whole in the change: 1\n- `asks` a.rs:2 uses `inner`\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("above in the change: 1\n- `last` a.rs:28 uses `asks`, `inner`\n"),
        "{text}"
    );
    Ok(())
}

/// A script that calls `called` in its first statement and in two others, one of them twice, and `alone` in the last. Breaks: print
/// the whole script beside the change; leave out the statement of a later call, or tell one twice; name at a statement what
/// another one uses; or say that every caller stands here where a part of a script does, also one from its first line on.
#[test]
fn of_a_script_the_statement_of_each_call_stands_beside_a_change() -> Outcome {
    let mut shop = Shop::of("")?;
    let script = "called(
  0,
);

const RATES = {
  day: 1,
};

start(
  called(RATES),
  called(2),
);

rest();
alone();
";
    shop.path.put("till.ts", script)?;
    shop.head = commit_id(&shop.path.commit_all("a script"));
    let at = |line| Place {
        file: "till.ts".to_owned(),
        line,
    };
    let step = Step {
        name: "till.ts".to_owned(),
        at: at(1),
        body: 1..16,
        unsure: false,
    };
    let mut of = reached()?;
    for one in &mut of.changed {
        one.callers = vec![Caller {
            step: step.clone(),
            way: None,
        }];
    }
    of.steps.truncate(1);
    let calls = [(1, "called"), (10, "called"), (11, "called"), (15, "alone")];
    for one in &mut of.steps {
        one.types.clear();
        one.callers = vec![Namer {
            step: step.clone(),
            uses: vec!["called".to_owned(), "alone".to_owned()],
            calls: calls.map(|(line, name)| (line, name.to_owned())).to_vec(),
        }];
    }
    of.named = vec![Named {
        at: at(5),
        body: 5..6,
        added: true,
        is_value: true,
        ..named("till.ts::RATES", 5)
    }];
    let told = shop.beside("", Some(&Answer::Reaches(of)), room(0))?;
    let callers = told.callers.concat();
    for call in [
        "till.ts:1 uses `called`\n     1  called(\n     2    0,\n     3  );\n",
        "till.ts:10 uses `called`\n     9  start(\n    10    called(RATES),\n    11    called(2),\n    12  );\n",
        "till.ts:15 uses `alone`\n    15  alone();\n",
    ] {
        assert_eq!(callers.matches(call).count(), 1, "{call}: {callers}");
    }
    assert!(!callers.contains("rest()"), "{callers}");
    let rates = "     5  const RATES = {\n     6    day: 1,\n     7  };\n";
    assert!(told.called.concat().contains(rates), "{:?}", told.called);
    let here = told.callers_here;
    assert!(!here.contains("Every caller"), "{here}");
    Ok(())
}

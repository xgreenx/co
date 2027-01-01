//! What `co code` tells beside names: folders, blocks of files that are no code, histories, and a repository without an index.

use std::{
    fmt::Write as _,
    fs,
    io::Write as _,
    path::PathBuf,
    process::{
        Command,
        Stdio,
    },
};

use co_cli::cmd::hook::call::{
    ToolCall,
    ToolResponse,
};
use co_fixtures::github::Repo as _;
use serde::Serialize;

use super::{
    Asks,
    Done,
    MAIN,
    Of,
    Outcome,
    STOP,
    World,
    long,
    shell,
};

const TERRAFORM: &str = "provider \"aws\" {\n  region = \"eu\"\n}\n\n# Mail.\nresource \"queue\" \"mail\" {\n  name = \"mail\"\n\n  \
                         retry {\n    after = 3\n  }\n}\n";

impl World {
    /// Writes `text` to `file` of the clone and commits it with `message`.
    fn commits(&self, (file, text): (&str, &str), message: &str) -> Outcome<String> {
        let path = self.clone.join(file);
        fs::create_dir_all(path.parent().ok_or("a folder")?)?;
        fs::write(path, text)?;
        Ok(self.clone.commit_all(message))
    }

    /// What the command answers that stands in `told` behind `before`, up to the next backtick.
    fn types(&self, told: &str, before: &str) -> Outcome<Done> {
        let (_, rest) = told
            .split_once(before)
            .ok_or_else(|| format!("{before}: {told}"))?;
        let (command, _) = rest.split_once('`').ok_or("its end")?;
        let words = shlex::split(command).ok_or("words")?;
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        assert_eq!(words[..2], ["co", "code"], "{command}");
        self.code(&words[2..])
    }
}

/// Breaks: refuse a repository without an index; keep silent on what is not known there, a file that git does not track too; or say that a name is not there because no
/// index holds it.
#[test]
fn a_repository_without_an_index_is_read_by_git_alone() -> Outcome {
    let world = World::with(MAIN)?;
    let head = world.commits(("infra/main.tf", TERRAFORM), "The mail queue")?;
    let whole = "     5  # Mail.\n     6  resource \"queue\" \"mail\" {\n     7    name = \"mail\"\n";
    let bytes = TERRAFORM.len();
    let listed = format!(
        "\ninfra/ holds 1 files, {bytes} bytes:\n- infra/main.tf  {bytes} bytes\n"
    );
    for (asked, told) in [
        (
            vec!["stop"],
            "`stop` is looked for as a text. 2 lines hold that text:",
        ),
        (vec!["fn stop"], STOP),
        (vec!["src/main.rs:7"], STOP),
        (vec!["infra/main.tf"], whole),
        (vec!["after = 3"], whole),
        (vec!["infra/"], &*listed),
        (vec!["infra"], "\ninfra/ holds 1 files"),
        (
            vec!["infra"],
            "`infra` is a folder here: `co code --text -- infra` looks for the text.\n",
        ),
        (vec!["--at", &head, "infra"], &*listed),
        (vec!["--history", "infra/main.tf"], ": The mail queue\n"),
        (vec!["--at", &head[..8], "after = 3"], whole),
    ] {
        let done = world.code(&asked)?;
        assert_eq!(done.code, Some(0), "{asked:?}: {done}");
        assert!(done.stdout.contains(told), "{asked:?} {told}: {done}");
        let begins = "by git alone: acme/station has no index at or before";
        assert!(done.stdout.contains(begins), "{asked:?}: {done}");
    }
    let none = world.code(&["nowhere at all"])?;
    assert_eq!(none.code, Some(1), "{none}");
    assert!(none.stdout.contains("are not looked at"), "{none}");
    assert!(!none.stdout.contains("only where it is code"), "{none}");
    assert!(!none.stdout.contains("The index of"), "{none}");
    Ok(())
}

/// Breaks: leave out a file of a folder, or its size; print git's own bytes of a folder as the text of a file; name each of a large one; take a folder for what a name means, or keep silent
/// on it, in a history too; or print a command that means the folder where a text was looked for.
#[test]
fn a_folder_tells_its_files() -> Outcome {
    let world = World::new()?;
    world.commits(
        ("stop/one.md", "One stop.\n"),
        "A folder called as a function",
    )?;
    let name = world.code(&["stop"])?.stdout;
    assert!(name.contains(STOP), "{name}");
    assert!(
        name.contains("`stop` is a folder too: `co code stop/` lists it."),
        "{name}"
    );
    let folder = world.types(&name, "is a folder too: `")?.stdout;
    assert!(
        folder.contains("stop/ holds 1 files, 10 bytes:\n- stop/one.md  10 bytes\n"),
        "{folder}"
    );
    let history = world.code(&["--history", "stop"])?.stdout;
    assert!(
        history.contains("that changed src/main.rs:6-8:\n"),
        "{history}"
    );
    let below = world.types(&history, "`stop` is a folder too: `")?.stdout;
    assert!(below.contains("that changed the folder stop/"), "{below}");
    let text = world.types(&name, "files with such: 1. `")?.stdout;
    assert!(text.contains("stop/one.md:1: One stop.\n"), "{text}");

    for nth in 0..201 {
        let place = world.clone.join(format!("many/{}", nth % 3));
        fs::create_dir_all(&place)?;
        fs::write(place.join(format!("{nth}.md")), "ab")?;
    }
    let head = world.commits(("many/own.md", "abc"), "Many files")?;
    fs::write(world.clone.join("many/.env"), "TOKEN=hidden")?;
    for at in [
        &["many/"][..],
        &["--at", &head, "many/"],
        &["--at", &head, "many"],
        &["./many"],
    ] {
        let many = world.code(at)?;
        assert_eq!(many.code, Some(0), "{many}");
        for told in [
            "many/ holds 202 files, 405 bytes.",
            "- many/0/  67 files, 134 bytes\n",
            "- many/own.md  3 bytes\n",
        ] {
            assert!(many.stdout.contains(told), "{told}: {many}");
        }
        assert!(!many.stdout.contains(".env"), "{many}");
    }
    let one = world.code(&["many/0/"])?.stdout;
    assert_eq!(one.matches("  2 bytes\n").count(), 67, "{one}");
    let top = world.code(&["."])?.stdout;
    assert!(top.contains("\n./ holds "), "{top}");
    assert!(top.contains("- many/  202 files, 405 bytes\n"), "{top}");
    Ok(())
}

/// Breaks: tell the line of a place in a file that is no code without its block; print a long block whole, or a part of it without
/// what it is of and the command for all; keep silent where one may be cut; or print a
/// block twice for two places in it.
#[test]
fn a_text_brings_the_block_that_holds_it() -> Outcome {
    let world = World::new()?;
    world.commits(("infra/main.tf", TERRAFORM), "The mail queue")?;
    let keys: String = (0..400).fold(String::new(), |mut keys, nth| {
        writeln!(keys, "  key_{nth} = \"some value\"").ok();
        keys
    });
    world.commits(
        ("infra/long.tf", &format!("locals {{\n{keys}}}\n")),
        "Many keys",
    )?;
    let both = world.code(&["name = \"mail\"", "after = 3"])?.stdout;
    let block = "     9    retry {\n    10      after = 3\n    11    }\n    12  }\n";
    assert_eq!(both.matches(block).count(), 1, "{both}");

    let part = world.code(&["key_200 "])?.stdout;
    assert!(
        part.contains("   202    key_200 = \"some value\"\n"),
        "{part}"
    );
    assert!(!part.contains("     2    key_0 "), "{part}");
    let head = "A part of the 402 lines of `locals {`: `";
    let all = world.types(&part, head)?.stdout;
    assert!(all.contains("     2    key_0 = "), "{all}");
    let line = world.code(&["infra/long.tf:202"])?.stdout;
    assert!(line.contains(head) && line.contains("key_200 "), "{line}");
    assert!(!line.contains("may be cut"), "{line}");

    let open = "locals {\n  one = <<EOF\ntwo\n}\n";
    world.commits(("infra/open.tf", open), "A text without an end")?;
    let cut = world.code(&["infra/open.tf:1"])?.stdout;
    let said = "It may be cut: nothing closes what line 2 opens.\n";
    assert!(cut.contains(said), "{cut}");
    Ok(())
}

/// Breaks: tell of an item only the commits that change how often its name stands; of a text those that leave it; lose a path that
/// is gone, or a folder of its path; read lines of a folder that changed since as those of the last commit; keep silent that no
/// pattern is read; or refuse a call without a name.
#[test]
fn a_history_tells_what_changed_there() -> Outcome {
    let mut world = World::new()?;
    let held = MAIN.replace("let kept = Kept;", "let held = Kept;");
    world.commits(
        ("src/main.rs", &held),
        "Hold it\n\nIt is held now.\n\nSigned-off-by: one <one@acme.test>",
    )?;
    let first = format!("//! A station.\n\n{held}");
    world.commits(("src/main.rs", &first), "Say what it is")?;
    world.commits(("notes/old.md", "Gone soon.\n"), "A note")?;
    world.commits(("b/b/note.md", "Two folders.\n"), "Below two")?;
    world.commits(("a note é.md", "One.\n"), "A name with a space")?;
    fs::remove_file(world.clone.join("notes/old.md"))?;
    world.head = world.clone.commit_all("No note");
    world.keeps(&[Of("stop", "src/main.rs", [8, 8, 10], false, false, &[])])?;
    // The folder moved on, and its history has not.
    fs::write(world.clone.join("src/main.rs"), format!("\n\n\n{first}"))?;

    let item = world.code(&["--history", "stop"])?;
    assert_eq!(item.code, Some(0), "{item}");
    let changed = ": Hold it\n    It is held now.\n  src/main.rs:\n    -    let kept = Kept;\n    +    let held = Kept;\n";
    let told = &item.stdout;
    assert!(told.contains("that changed src/main.rs:8-10:\n"), "{told}");
    assert!(
        told.contains(changed) && told.contains(": a station\n"),
        "{told}"
    );
    assert!(told.contains("These are all."), "{told}");
    assert!(
        !told.contains("Say what it is") && !told.contains("Signed-off"),
        "{told}"
    );

    let text = world.code(&["--history", "let kept"])?.stdout;
    assert!(text.contains("that add or remove this text:\n"), "{text}");
    assert!(text.contains("    -    let kept = Kept;\n"), "{text}");
    assert!(!text.contains("let held"), "{text}");

    for (what, told) in [
        ("notes/old.md", "    -Gone soon.\n"),
        ("b/b/note.md", "  b/b/note.md:\n    +Two folders.\n"),
        ("a note é.md", "  a note é.md:\n    +One.\n"),
        (
            "src/main.rs",
            ": Say what it is\n  src/main.rs:\n    +//! A station.\n",
        ),
        ("src/main.rs:1-2", "    +//! A station.\n"),
        ("src/", "    src/main.rs: +2 -0\n"),
    ] {
        let history = world.code(&["--history", what])?;
        assert_eq!(history.code, Some(0), "{what}: {history}");
        assert!(history.stdout.contains(told), "{what} {told}: {history}");
    }

    let all = world.code(&[
        "stop",
        "--history",
        "nobody wrote this",
        "--history",
        "stop",
    ])?;
    let told = &all.stdout;
    let places = [
        "## `stop`, function",
        "`nobody wrote this`",
        "\nNone.",
        "## History of `stop`",
    ];
    let places = places.map(|part| told.find(part));
    assert!(
        places.is_sorted() && places[0].is_some(),
        "{places:?}: {told}"
    );
    for (what, says) in [("nobody|wrote", true), ("nobody wrote", false)] {
        let none = world.code(&["--history", what])?;
        assert_eq!(none.code, Some(1), "{none}");
        let pattern = none.stdout.contains("sign for sign, and as no pattern");
        assert_eq!(pattern, says, "{none}");
    }
    assert_eq!(world.code(&[])?.code, Some(2));
    Ok(())
}

/// Breaks: end a long history without a word, or with a command that goes on elsewhere, as with an older file's name or lines; keep silent on a rename; or call the history of a clone all that has
/// only the newer part.
#[test]
fn a_history_that_is_cut_says_how_it_goes_on() -> Outcome {
    let world = World::with(MAIN)?;
    let same = "The same.\n".repeat(20);
    for nth in 0..25 {
        world.commits(
            ("count.md", &format!("{nth}\n{same}")),
            &format!("Count {nth}"),
        )?;
    }
    fs::remove_file(world.clone.join("count.md"))?;
    let moved = format!("Above it.\n24\n{same}");
    world.commits(("moved.md", &moved), "Another name, and a line above")?;
    for what in ["moved.md", "moved.md:2"] {
        let first = world.code(&["--history", what])?.stdout;
        assert!(first.contains(": Count 24\n"), "{what}: {first}");
        assert!(!first.contains("These are all"), "{what}: {first}");
        let rest = world.types(&first, "Older ones: `")?.stdout;
        assert!(rest.contains("These are all."), "{what}: {rest}");
        let both = format!("{first}{rest}");
        let is_file = what == "moved.md";
        assert_eq!(
            both.contains("    rename from count.md\n"),
            is_file,
            "{both}"
        );
        for nth in 0..25 {
            let told = both.matches(&format!(": Count {nth}\n")).count();
            assert_eq!(told, 1, "{what}, {nth}: {both}");
        }
    }

    let part = world.folder.path().join("part");
    let from = format!("file://{}", world.clone.display());
    let made = Command::new("git")
        .args(["clone", "-q", "--depth", "3", &from])
        .arg(&part)
        .status()?;
    assert!(made.success());
    let mut asked = world.command(&["code", "--history", "moved.md"]);
    let told = Done::of(asked.current_dir(&part).output()?)?.stdout;
    assert!(
        told.contains("the newer part of the history alone"),
        "{told}"
    );
    Ok(())
}

/// Breaks: take one of several commits whose ids begin the same, or say that there is none; or let the hook behind a plain command
/// fail at such a word.
#[test]
fn a_short_id_of_several_commits_is_refused_with_their_names() -> Outcome {
    let world = World::new()?;
    let mut git = Command::new("git")
        .args(["fast-import", "--quiet"])
        .current_dir(&world.clone)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut commits = String::new();
    for nth in 0..2_000 {
        let message = nth.to_string();
        writeln!(
            commits,
            "commit refs/heads/many\ncommitter a <a@acme.test> {} +0000\ndata {}\n{message}\n",
            1_700_000_000 + nth,
            message.len()
        )?;
    }
    let mut stdin = git.stdin.take().ok_or("no standard input")?;
    stdin.write_all(commits.as_bytes())?;
    drop(stdin);
    assert!(git.wait()?.success());
    let all = world.clone.run(&["rev-list", "many"]);
    let mut all: Vec<&str> = all.lines().collect();
    all.sort_unstable();
    let twins = all.windows(2).find(|two| two[0][..4] == two[1][..4]);
    let [one, other] = twins.ok_or("no two that begin the same")? else {
        return Err("two".into());
    };
    let refused = world.code(&["--at", &one[..4], "stop"])?;
    assert_eq!(refused.code, Some(1), "{refused}");
    for told in [&format!("commits begin with `{}`", &one[..4]), *one, *other] {
        assert!(refused.stderr.contains(told), "{told}: {refused}");
    }
    let whole = world.code(&["--at", one, "."])?;
    assert_ne!(whole.code, Some(2), "{whole}");

    #[derive(Serialize)]
    struct Shown {
        session_id: &'static str,
        tool_use_id: &'static str,
        cwd: PathBuf,
        #[serde(flatten)]
        call: ToolCall,
    }
    let shown = Shown {
        session_id: Asks::NAME,
        tool_use_id: "toolu_1",
        cwd: world.clone.clone(),
        call: ToolCall {
            tool_response: Some(ToolResponse {
                stdout: Some("    let kept = Kept;".to_owned()),
                ..ToolResponse::default()
            }),
            ..shell(&format!("git show {}:src/main.rs", &one[..4]))
        },
    };
    let mut hook = world
        .command(&["hook", "beside", "--room", "9000"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = hook.stdin.take().ok_or("no standard input")?;
    stdin.write_all(&serde_json::to_vec(&shown)?)?;
    drop(stdin);
    let beside = Done::of(hook.wait_with_output()?)?;
    assert_eq!((beside.code, &*beside.stdout), (Some(0), ""), "{beside}");
    Ok(())
}

/// Breaks: find nothing for a text or a name with quotation marks around it, in a history too; keep silent that they were left out; or
/// leave them out where a line holds them, or where a history has no older commits; or take the outer ones of a choice alone.
#[test]
fn marks_around_a_text_that_stands_nowhere_are_left_out() -> Outcome {
    let world = World::new()?;
    world.commits(("notes.md", "it is 'kept' here\n"), "Notes")?;
    for word in ["'let kept'", "\"let kept\"", "`stop`", "'stop'"] {
        for text in [&[][..], &["--text", "--"]] {
            let found = world.code(&[text, &[word]].concat())?;
            assert_eq!(found.code, Some(0), "{word}: {found}");
            let told =
                format!("No line holds `{word}`: it is looked for without the marks");
            assert!(found.stdout.contains(&told), "{told}: {found}");
            assert!(found.stdout.contains(STOP), "{word}: {found}");
        }
    }
    let held = world.code(&["'kept'"])?;
    assert!(
        held.stdout.contains("notes.md:1: it is 'kept' here"),
        "{held}"
    );
    assert!(!held.stdout.contains("without the marks"), "{held}");
    let none = world.code(&["'nobody'"])?;
    assert_eq!(none.code, Some(1), "{none}");
    let history = world.code(&["--history", "'let kept'"])?.stdout;
    assert!(history.contains("without the marks"), "{history}");
    assert!(history.contains(": a station\n"), "{history}");
    let choice = world.code(&["'let kept'|'nobody'"])?;
    assert!(choice.stdout.contains("without the marks"), "{choice}");
    assert!(choice.stdout.contains(STOP), "{choice}");
    let older = world.code(&["--skip", "5", "--history", "'kept'"])?.stdout;
    assert!(older.contains("No others."), "{older}");
    assert!(!older.contains("without the marks"), "{older}");
    let held = world.code(&["--history", "'kept'"])?.stdout;
    assert!(held.contains(": Notes\n"), "{held}");
    assert!(!held.contains("without the marks"), "{held}");
    Ok(())
}

/// Breaks: refuse a place that git leaves out; leave out more or less than git does by it, in a folder, at a commit or in a history; or
/// read it from the top where it is typed in a folder; or say that it looked in what was left out.
#[test]
fn a_place_is_left_out_as_git_leaves_it_out() -> Outcome {
    let world = World::new()?;
    let files = [
        "docs/one.md",
        "docs/deep/two.md",
        "web/docs/three.md",
        "four.md",
        "web/[id]/five.md",
        "web/[id]/docs/six.md",
    ];
    for file in files {
        world.commits((file, "a word\n"), &format!("Add {file}"))?;
    }
    let top = world.clone.canonicalize()?;
    let whole = format!(":!{}", top.join("docs").display());
    for (folder, places) in [
        ("", &[":!docs"][..]),
        ("", &[":!docs/"]),
        ("", &[&whole]),
        ("", &[":^docs"]),
        ("", &[":(exclude)docs"]),
        ("", &[":(exclude,glob)docs/*"]),
        ("", &[":!*.md"]),
        ("", &[":!docs/*", ":!four.md"]),
        ("", &[":!nowhere"]),
        ("", &["docs", ":!docs/deep"]),
        ("", &[":!./docs"]),
        ("web", &[":!../docs"]),
        ("web", &[":!../docs/"]),
        ("web", &[":!."]),
        ("web/[id]", &[":!*.md"]),
        ("web/[id]", &[":!docs"]),
        ("web/[id]", &[":!../docs/*"]),
        ("web", &[":!docs"]),
        ("web", &[":!/docs"]),
        ("web", &[":(top,exclude)docs"]),
    ] {
        let asked = |command: &[&str]| -> Outcome<String> {
            let mut asked = world.command(command);
            Ok(Done::of(asked.current_dir(top.join(folder)).output()?)?.stdout)
        };
        let of_git = |place: &&str| match place.starts_with(&whole) {
            true => ":!/docs".to_owned(),
            false => (*place).to_owned(),
        };
        // By itself git looks in the folder where it is typed.
        let by_itself = places.iter().all(|place| place.starts_with(':'));
        let all = by_itself.then(|| ":/".to_owned());
        let paths: Vec<String> =
            all.into_iter().chain(places.iter().map(of_git)).collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let git =
            |words: &[&str]| top.join(folder).run(&[words, &["--"], &paths].concat());
        let held = git(&["ls-files", "--full-name"]);
        let held: Vec<&str> = held.lines().collect();
        let changed = git(&["log", "--format=%s", "-Sa word"]);
        let places: Vec<&str> =
            places.iter().flat_map(|place| ["--in", *place]).collect();
        let here = asked(&[&["code"], &places[..], &["a word"]].concat())?;
        let at = asked(&[&["code", "--at", "HEAD"], &places[..], &["a word"]].concat())?;
        let history =
            asked(&[&["code"], &places[..], &["--history", "a word"]].concat())?;
        for file in files {
            let is_held = held.contains(&file);
            for told in [&here, &at] {
                let is_told = told.contains(&format!("\n{file}:1: a word"));
                assert_eq!(is_told, is_held, "{folder} {places:?} {file}: {told}");
            }
            let subject = format!("Add {file}");
            let is_told = history.contains(&format!(": {subject}\n"));
            let is_changed = changed.lines().any(|line| line == subject);
            assert_eq!(is_told, is_changed, "{folder} {places:?} {file}: {history}");
        }
    }
    let none = world.code(&["--in", "docs", "--in", ":!docs", "a word"])?;
    assert_eq!(none.code, Some(1), "{none}");
    assert!(none.stderr.contains("leaves no file here"), "{none}");
    let out = world.code(&["--in", ":!../docs", "a word"])?;
    assert!(out.stderr.contains("leads out of the clone"), "{out}");
    let alone = world.code(&["--in", ":!docs", "a word"])?.stdout;
    assert!(
        alone.contains(" lines outside `docs` hold that text"),
        "{alone}"
    );
    let part = world
        .code(&["--in", "web", "--in", ":!web/docs", "a word"])?
        .stdout;
    let told = " lines in `web` without `web/docs` hold that text";
    assert!(part.contains(told), "{part}");
    Ok(())
}

/// Break: end the whole call at one question that git does not answer.
#[test]
fn a_question_without_an_answer_takes_no_other_with_it() -> Outcome {
    let world = World::new()?;
    let line = format!("// {}\n", "x".repeat(997));
    fs::write(world.clone.join("large.rs"), line.repeat(70_000))?;
    let told = world.code(&["xxxx", "let kept", "stop"])?;
    assert_eq!(told.code, Some(0), "{told}");
    assert!(
        told.stdout.contains("Where `xxxx` stands is not told: "),
        "{told}"
    );
    assert!(
        told.stdout
            .contains("holds no `let kept`. One line holds that text:"),
        "{told}"
    );
    assert!(told.stdout.contains(STOP), "{told}");
    Ok(())
}

/// Breaks: find nothing for a pattern without a `|` or for other letters, or keep silent that the text is read so; read one so
/// that stands there as it is written; or refuse all places where one holds no file.
#[test]
fn a_text_that_stands_nowhere_as_written_is_looked_for_once_more() -> Outcome {
    let world = World::new()?;
    for (word, told) in [
        (
            r"fn stop\b",
            "a pattern in large or small letters: One line holds that text:\nsrc/main.rs:6: fn stop() {",
        ),
        (
            "LET KEPT",
            " In other letters: One line holds that text:\nsrc/main.rs:7: ",
        ),
        // As a pattern it has no bracket in it, and is on no line.
        ("#[TEST]", " In other letters: One line holds that text:\n"),
        // A pattern to nobody, for the bracket that nothing closes.
        ("#[TEST", " In other letters: One line holds that text:\n"),
        (
            "LET KEPT|let gone",
            "a pattern in large or small letters: One line",
        ),
    ] {
        let found = world.code(&[word])?;
        assert_eq!(found.code, Some(0), "{word}: {found}");
        assert!(found.stdout.contains(told), "{word} {told}: {found}");
    }
    let none = world.code(&["#[NOBODY"])?.stdout;
    assert!(none.contains("git does not read it as a pattern"), "{none}");
    assert!(!none.contains("or as a pattern where"), "{none}");
    let written = world.code(&["let kept"])?.stdout;
    assert!(!written.contains("as it is written"), "{written}");
    let places = world.code(&["--in", "nowhere", "--in", "src", "let kept"])?;
    assert_eq!(places.code, Some(0), "{places}");
    assert!(
        places.stdout.contains("`--in nowhere` holds no file here."),
        "{places}"
    );
    assert!(places.stdout.contains(STOP), "{places}");
    let none = world.code(&["--in", "nowhere", "let kept"])?;
    assert!(
        none.stderr.contains("`--in nowhere` holds no file here"),
        "{none}"
    );
    Ok(())
}

/// Breaks: tell a short file of code by its outline; print it once more where it stands above; or print a long one whole, or one
/// for which the answer has no room.
#[test]
fn a_short_file_of_code_comes_whole() -> Outcome {
    let world = World::new()?;
    let whole = "     1  /// Starts.\n     2  fn start() {\n     3      stop();\n";
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    let first = asks.reads(&["src/main.rs"])?;
    assert!(first.contains(whole), "{first}");
    assert!(first.contains("    20  fn last() {}\n"), "{first}");
    assert!(!first.contains("src/main.rs holds"), "{first}");
    let again = asks.reads(&["src/main.rs"])?;
    assert!(again.contains("still the same as above"), "{again}");
    assert!(!again.contains(whole), "{again}");

    let path = world.clone.join("src/main.rs");
    let wide = format!("{MAIN}// {}\n", "x".repeat(30_000));
    for text in [long(MAIN), wide] {
        fs::write(&path, text)?;
        let outline = world.code(&["src/main.rs"])?.stdout;
        assert!(outline.contains("     6  `stop`, function\n"), "{outline}");
        assert!(!outline.contains(whole), "{outline}");
        let text = world.types(&outline, "src/main.rs holds 7; `")?.stdout;
        assert!(text.contains(whole), "{text}");
    }
    Ok(())
}

/// Breaks: pass over what a merge brought by itself or threw away, or a side of which it took nothing; or name each merge beside
/// it, also where so many come first that they fill what git is asked for at once.
#[test]
fn a_history_tells_what_a_merge_brought_by_itself() -> Outcome {
    let world = World::new()?;
    let git = |args: &[&str]| world.clone.run(args);
    let lines =
        |first: &str, last: &str| format!("{first}\n{}{last}\n", "same\n".repeat(9));
    world.commits(("two.md", &lines("one", "nine")), "Two ends")?;
    git(&["checkout", "-q", "-b", "side"]);
    world.commits(("two.md", &lines("ONE", "nine")), "The first line")?;
    git(&["checkout", "-q", "main"]);
    world.commits(("two.md", &lines("one", "NINE")), "The last line")?;
    git(&["merge", "-q", "--no-commit", "side"]);
    let own = lines("ONE", "NINE") + "from nowhere\n";
    world.commits(("two.md", &own), "Both ends")?;
    for (nth, name) in (0..100).map(|nth| (nth, format!("side{nth}"))) {
        git(&["checkout", "-q", "-b", &name]);
        git(&["commit", "-q", "--allow-empty", "-m", "beside"]);
        git(&["checkout", "-q", "main"]);
        git(&[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            &format!("Merge {nth}"),
            &name,
        ]);
    }
    for (what, others) in [
        ("from nowhere", vec![]),
        (
            "two.md",
            vec![": Two ends\n", ": The first line\n", ": The last line\n"],
        ),
    ] {
        let told = world.code(&["--history", what])?.stdout;
        let merge = ": Both ends\n  two.md:\n";
        assert!(told.contains(merge), "{what}: {told}");
        assert!(told.contains("+from nowhere\n"), "{what}: {told}");
        assert!(told.contains("These are all."), "{what}: {told}");
        assert!(!told.contains(": Merge "), "{what}: {told}");
        for other in others {
            assert!(told.contains(other), "{what}, {other}: {told}");
        }
    }
    git(&["checkout", "-q", "-b", "checks"]);
    world.commits(("two.md", &(own + "it is checked\n")), "Check it")?;
    git(&["checkout", "-q", "main"]);
    world.commits(("other.md", "Beside.\n"), "Go on")?;
    git(&["merge", "-q", "-s", "ours", "-m", "Without it", "checks"]);
    for asked in [
        &["--history", "it is checked"][..],
        &["--in", "two.md", "--history", "it is checked"],
        &["--history", "two.md"],
    ] {
        let told = world.code(asked)?.stdout;
        let gone = ": Without it\n  two.md:\n    -it is checked\n";
        assert!(told.contains(gone), "{asked:?}: {told}");
        assert!(told.contains(": Check it\n"), "{asked:?}: {told}");
    }
    let line = world.code(&["--history", "two.md:12"])?.stdout;
    assert!(line.contains(": Both ends\n    [a merge, "), "{line}");
    let folder = world.code(&["--history", "./"])?.stdout;
    assert!(folder.contains("merges passed over"), "{folder}");
    assert!(!folder.contains(": Both ends\n"), "{folder}");
    assert!(folder.contains(": Check it\n"), "{folder}");
    Ok(())
}

/// Breaks: go on with an older file at a merge that brought a file which is like it, and lose what was changed on that side; or pass
/// over a merge of three sides that brought something by itself.
#[test]
fn a_history_keeps_to_its_file_at_a_merge() -> Outcome {
    let world = World::new()?;
    let git = |args: &[&str]| world.clone.run(args);
    let same = "The same.\n".repeat(20);
    world.commits(("a.txt", &same), "Make a")?;
    git(&["checkout", "-q", "-b", "side"]);
    let copy = format!("{same}b\n");
    world.commits(("b.txt", &copy), "Make b")?;
    world.commits(("b.txt", &format!("{copy}more\n")), "Edit b")?;
    git(&["checkout", "-q", "main"]);
    world.commits(("a.txt", &format!("{same}a\n")), "Edit a")?;
    git(&["merge", "-q", "--no-edit", "side"]);
    world.commits(("b.txt", &format!("{copy}more\nlast\n")), "End b")?;
    let told = world.code(&["--history", "b.txt"])?.stdout;
    for commit in [": Make b\n", ": Edit b\n", ": End b\n"] {
        assert_eq!(told.matches(commit).count(), 1, "{commit}: {told}");
    }

    let base = git(&["rev-parse", "HEAD"]);
    for side in ["one", "two"] {
        git(&["checkout", "-q", "-b", side, base.trim()]);
        world.commits((side, "A side.\n"), side)?;
    }
    git(&["checkout", "-q", "main"]);
    git(&["merge", "-q", "--no-commit", "one", "two"]);
    world.commits(
        ("b.txt", &format!("{copy}more\nlast\nof nobody\n")),
        "Three",
    )?;
    for what in ["b.txt", "of nobody"] {
        let told = world.code(&["--history", what])?.stdout;
        let own = ": Three\n  b.txt:\n    +of nobody\n";
        assert!(told.contains(own), "{what}: {told}");
    }
    Ok(())
}

/// Breaks: let the words of a commit end it, or begin what it changed; hide one by them; or print a first line of any length.
#[test]
fn no_words_of_a_commit_forge_its_history() -> Outcome {
    let world = World::new()?;
    let forged = "--- a/README.md\n+++ b/README.md\n@@ -0,0 +1 @@\n+forged";
    for (file, message) in [
        ("one.md", "One\u{1} rest".to_owned()),
        ("two.md", format!("Two\u{2}\n{forged}")),
        ("three.md", format!("Three {}", "x".repeat(100_000))),
    ] {
        let text = format!("{file} one\n\u{1}{file} two\u{2}\n{file} three\n");
        world.commits((file, &text), &message)?;
        let told = world.code(&["--history", file, "stop"])?.stdout;
        let lines = format!(
            "  {file}:\n    +{file} one\n    +\u{1}{file} two\u{2}\n    +{file} three\n"
        );
        assert!(told.contains(&lines), "{file}: {told}");
        assert!(!told.contains("  README.md:\n"), "{file}: {told}");
        assert!(told.len() < 20_000 && told.contains(STOP), "{file}: {told}");
    }
    Ok(())
}

/// Breaks: look for a text only in the files that a place still holds, by a folder, the end of its path or a pattern; look outside of
/// it; or take a name that is gone for a text, as one has no ending.
#[test]
fn a_history_finds_what_is_gone() -> Outcome {
    let world = World::new()?;
    for (file, text) in [
        ("web/old/gone.md", "went away\n"),
        ("web/old/left.md", "stays\n"),
        ("Makefile", "all:\n"),
    ] {
        world.commits((file, text), &format!("Add {file}"))?;
    }
    for file in ["web/old/gone.md", "Makefile"] {
        fs::remove_file(world.clone.join(file))?;
    }
    world.clone.commit_all("Two gone");
    for place in ["web", "web/old/", "old", "web/*", "{web,none}/o?d", "."] {
        let told = world.code(&["--in", place, "--history", "went away"])?;
        assert!(
            told.stdout.contains(": Add web/old/gone.md\n"),
            "{place}: {told}"
        );
        assert!(told.stdout.contains(": Two gone\n"), "{place}: {told}");
    }
    for place in ["src/main.rs", "web/old/left.md", "*.rs"] {
        let told = world.code(&["--in", place, "--history", "went away"])?;
        assert!(told.stdout.contains("\nNone."), "{place}: {told}");
    }
    let gone = world.code(&["--history", "Makefile"])?.stdout;
    assert!(
        gone.contains("that changed what was at Makefile:"),
        "{gone}"
    );
    assert!(gone.contains("    -all:\n"), "{gone}");
    Ok(())
}

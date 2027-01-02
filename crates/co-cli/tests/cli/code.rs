//! `co code`: code by its name, as it stands in the folder, by the index of the last commit that has one.

use std::{
    env,
    error::Error,
    fs::{
        self,
        OpenOptions,
        Permissions,
    },
    io::Write as _,
    iter,
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Stdio,
    },
};

use co_callers::{
    Index,
    MOST_TEXT,
    Shelf,
};
use co_cli::cmd::hook::{
    call::{
        ToolCall,
        ToolInput,
        ToolResponse,
    },
    searched::Searches as _,
};
use co_core::{
    Build,
    Home,
    daemon::StoreId,
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
};
use serde::Serialize;
use tempfile::TempDir;

use crate::{
    done::Done,
    ran::short_home,
    settings::settings,
};

mod check;
mod followed;
mod looks;
mod typed;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const MAIN: &str = "/// Starts.
fn start() {
    stop();
}

fn stop() {
    let kept = Kept;
}

struct Kept;

trait Rings {
    fn ring();
}

impl Rings for Kept {
    fn ring() {}
}

fn last() {}
";
/// How many lines [`long`] gives a file.
const LONG: usize = 420;
const TESTS: &str = "#[test]
fn it_starts() {
    start();
}
";

/// `main` with so much behind it that the file is told by its outline.
fn long(main: &str) -> String {
    main.to_owned() + &"// More.\n".repeat(LONG - main.lines().count())
}

/// An item of an index: its name, its file, its first line, that of its name, its last one, whether it is a type, whether it
/// is a test, and who names it.
struct Of<'a>(
    &'a str,
    &'a str,
    [u32; 3],
    bool,
    bool,
    &'a [(u32, u32, &'a str)],
);

impl Of<'_> {
    fn written(&self) -> String {
        let Of(name, file, [first, line, last], is_type, test, callers) = self;
        let callers: Vec<String> = callers
            .iter()
            .map(|(by, line, how)| {
                format!(r#"{{"by":{by},"line":{line},"how":"{how}"}}"#)
            })
            .collect();
        let what = if *is_type { "type" } else { "function" };
        format!(
            r#"{{"name":"{name}","at":{{"file":"{file}","line":{line}}},"first":{first},"last":{last},"what":"{what}",
                "test":{test},"tested":false,"callers":[{}]}}"#,
            callers.join(",")
        )
    }
}

/// A clone of `acme/station` with an index of its one commit, beside a store.
struct World {
    folder: TempDir,
    clone: PathBuf,
    head: String,
    program: PathBuf,
}

impl World {
    fn new() -> Outcome<World> {
        const FILE: &str = "src/main.rs";
        let world = World::with(MAIN)?;
        world.keeps(&[
            Of(
                "start",
                FILE,
                [1, 2, 4],
                false,
                false,
                &[(7, 3, "Named"), (6, 20, "Named")],
            ),
            Of("stop", FILE, [6, 6, 8], false, false, &[(0, 3, "Named")]),
            Of("Kept", FILE, [10, 10, 10], true, false, &[(1, 7, "Type")]),
            Of("Rings", FILE, [12, 12, 14], true, false, &[]),
            Of(
                "Rings::ring",
                FILE,
                [13, 13, 13],
                false,
                false,
                &[(6, 20, "Named")],
            ),
            Of(
                "Kept::ring",
                FILE,
                [17, 17, 17],
                false,
                false,
                &[(4, 13, "Trait")],
            ),
            Of("last", FILE, [20, 20, 20], false, false, &[]),
            Of("it_starts", "tests/all.rs", [1, 2, 4], false, true, &[]),
        ])?;
        Ok(world)
    }

    fn with(main: &str) -> Outcome<World> {
        let folder = short_home();
        fs::create_dir(folder.path().join("tasks"))?;
        let clone = folder.path().join("station");
        for part in ["src", "tests"] {
            fs::create_dir_all(clone.join(part))?;
        }
        clone.init("main");
        clone.run(&[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/station.git",
        ]);
        fs::write(clone.join("src/main.rs"), main)?;
        fs::write(clone.join("tests/all.rs"), TESTS)?;
        let head = clone.commit_all("a station");
        Ok(World {
            folder,
            clone,
            head,
            program: env!("CARGO_BIN_EXE_co").into(),
        })
    }

    /// One beside a company, whose own copy of the program runs.
    fn with_a_company() -> Outcome<World> {
        let mut world = World::new()?;
        let company = world.folder.path().join("company");
        fs::create_dir_all(company.join("bin"))?;
        let copied = Command::new("cp")
            .arg("-R")
            .args([Build::compiled().path(), &company.join("build")])
            .status()?;
        assert!(copied.success());
        let program = company.join("bin/co-test");
        program.copy_of(&world.program)?;
        fs::write(company.join("bin/co-test.toml"), settings("company"))?;
        world.program = program;
        Ok(world)
    }

    /// One whose company still has the table of `triggers.toml` by which an older `co` added code behind plain commands.
    fn of_an_older_company() -> Outcome<World> {
        let world = World::with_a_company()?;
        fs::write(
            world.folder.path().join("company/build/triggers.toml"),
            "rule = []\n[plain_code]\nwithin = \"5s\"\ncallers = true\n",
        )?;
        Ok(world)
    }

    fn keeps(&self, items: &[Of<'_>]) -> Outcome {
        self.keeps_written(&items.iter().map(Of::written).collect::<Vec<_>>())
    }

    /// The same of items that are written already.
    fn keeps_written(&self, items: &[String]) -> Outcome {
        self.keeps_with_gap(items, "The code below `mac/` was not read.")
    }

    /// The same, by an index that says `gap` of what it did not read.
    fn keeps_with_gap(&self, items: &[String], gap: &str) -> Outcome {
        self.keeps_with(items, &format!(r#","gaps":["{gap}"]"#))
    }

    /// The same, by an index that holds `more` behind its items.
    fn keeps_with(&self, items: &[String], more: &str) -> Outcome {
        let index = format!(
            r#"{{"commit":"{}","items":[{}]{more}}}"#,
            self.head,
            items.join(",")
        );
        let id = StoreId::of(&self.folder.path().join("tasks"))?;
        let state = Home::at(self.folder.path()).state_dir(&id);
        Shelf::of(&state, &"acme/station".parse()?)
            .keep(&Index::read(index.as_bytes())?, None)?;
        Ok(())
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .env("CO_STORE", self.folder.path().join("tasks"))
            .env("HOME", self.folder.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_reader")
            .env_remove("CO_OUTPUT_SHOWN")
            .current_dir(&self.clone);
        let temporary = self.folder.path().join("tmp");
        fs::create_dir_all(&temporary).ok();
        command.env("TMPDIR", temporary);
        command
    }

    /// `co code <names>` in the clone.
    fn code(&self, names: &[&str]) -> Outcome<Done> {
        let args = [&["code"], names].concat();
        Done::of(self.command(&args).output()?)
    }

    /// What `hook` answers `call`.
    fn hook_by(
        &self,
        mut hook: Command,
        conversation: &str,
        call: ToolCall,
    ) -> Outcome<String> {
        #[derive(Serialize)]
        struct Input<'a> {
            session_id: &'a str,
            hook_event_name: &'a str,
            tool_use_id: &'a str,
            cwd: &'a str,
            #[serde(flatten)]
            call: ToolCall,
        }
        let input = Input {
            session_id: conversation,
            hook_event_name: "PostToolUse",
            tool_use_id: "toolu_1",
            cwd: self.clone.to_str().ok_or("a path of letters")?,
            call,
        };
        let mut child = hook
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or("no standard input")?
            .write_all(&serde_json::to_vec(&input)?)?;
        Ok(String::from_utf8(child.wait_with_output()?.stdout)?)
    }
}

/// A conversation that asks for code in a clone.
struct Asks<'w>(&'w World);

impl Asks<'_> {
    const NAME: &'static str = "7d0c1f9e-5b2a-4c3d-8e4f-00000000000a";

    fn transcript(&self) -> PathBuf {
        let projects = Home::at(self.0.folder.path()).claude_projects();
        projects
            .join("-reader")
            .join(format!("{}.jsonl", Asks::NAME))
    }

    fn goes_on(&self, line: &str) -> Outcome {
        let path = self.transcript();
        fs::create_dir_all(path.parent().ok_or("no project")?)?;
        let mut file = OpenOptions::new().append(true).create(true).open(path)?;
        Ok(writeln!(file, "{line}")?)
    }

    /// What `co code <args>` prints to it, before it has read that.
    fn told(&self, args: &[&str]) -> Outcome<String> {
        let args = [&["code"], args].concat();
        let mut command = self.0.command(&args);
        let done = Done::of(command.env("CLAUDE_CODE_SESSION_ID", Asks::NAME).output()?)?;
        assert_eq!(done.code, Some(0), "{done}");
        Ok(done.stdout)
    }

    /// The same, which stands whole in it then.
    fn reads(&self, args: &[&str]) -> Outcome<String> {
        #[derive(Serialize)]
        struct Response<'a> {
            stdout: &'a str,
        }
        #[derive(Serialize)]
        struct Input<'a> {
            session_id: &'a str,
            transcript_path: PathBuf,
            hook_event_name: &'a str,
            tool_name: &'a str,
            tool_use_id: &'a str,
            tool_input: ToolInput,
            tool_response: Response<'a>,
        }
        let told = self.told(args)?;
        let input = Input {
            session_id: Asks::NAME,
            transcript_path: self.transcript(),
            hook_event_name: "PostToolUse",
            tool_name: "Bash",
            tool_use_id: "toolu_1",
            tool_input: ToolInput {
                command: Some(format!("co code {}", args.join(" "))),
                ..ToolInput::default()
            },
            tool_response: Response {
                stdout: told.trim_end(),
            },
        };
        let mut hook = self
            .0
            .command(&["hook", "post"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = hook.stdin.take().ok_or("no standard input")?;
        stdin.write_all(&serde_json::to_vec(&input)?)?;
        drop(stdin);
        assert!(hook.wait()?.success());
        self.goes_on("{}")?;
        Ok(told)
    }
}

const STOP: &str = "     6  fn stop() {\n     7      let kept = Kept;\n     8  }\n";

/// Breaks: print whole what stands above, or say nothing of it; take an answer for read that never stood whole; print all of
/// what changed in part, or not what went; or hold back what a compaction took, or what `--whole` asks for.
#[test]
fn code_that_stands_in_the_conversation_is_only_named() -> Outcome {
    let world = World::new()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    asks.told(&["--around", "stop"])?;
    let first = asks.reads(&["--around", "stop"])?;
    assert!(first.contains(STOP), "{first}");
    let again = asks.reads(&["--around", "stop"])?;
    for told in [
        "#### `stop` src/main.rs:6: still the same as above\n",
        "#### `start` src/main.rs:3 uses `stop`: still the same as above\n",
        "`--whole` prints all",
    ] {
        assert!(again.contains(told), "{told}: {again}");
    }
    assert!(!again.contains("let kept"), "{again}");
    assert!(!again.contains("/// Starts."), "{again}");

    let main = world.clone.join("src/main.rs");
    let edited = MAIN.replace("    let kept = Kept;", "    let held = Kept;\n    held;");
    fs::write(&main, &edited)?;
    let since = asks.reads(&["--around", "stop"])?;
    let news =
        "     7 -    let kept = Kept;\n     7 +    let held = Kept;\n     8 +    held;\n";
    assert!(since.contains(news), "{since}");
    assert!(!since.contains("fn stop() {"), "{since}");
    let held = asks.reads(&["--around", "stop"])?;
    assert!(!held.contains("held"), "{held}");

    let whole = asks.told(&["--whole", "--around", "stop"])?;
    assert!(whole.contains("     6  fn stop() {\n"), "{whole}");
    asks.goes_on(r#"{"type":"system","subtype":"compact_boundary"}"#)?;
    let anew = asks.told(&["--around", "stop"])?;
    assert!(anew.contains("     6  fn stop() {\n"), "{anew}");
    assert!(!anew.contains("still the same"), "{anew}");
    Ok(())
}

/// Break: number the lines of two looks by one text, and a line is told twice or by nobody.
#[test]
fn looks_at_two_texts_of_a_file_count_together() -> Outcome {
    let world = World::new()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    asks.reads(&["--callers", "0", "stop"])?;
    let moved = format!("use std::fs;\n\n{MAIN}");
    fs::write(world.clone.join("src/main.rs"), moved)?;
    let start = asks.reads(&["--callers", "0", "start"])?;
    assert!(start.contains("     4  fn start() {\n"), "{start}");
    let both = asks.reads(&["--callers", "2", "start", "stop"])?;
    assert!(
        both.contains("`start` src/main.rs:4: still the same"),
        "{both}"
    );
    assert!(
        both.contains("`stop` src/main.rs:8: still the same"),
        "{both}"
    );
    assert!(!both.contains("fn start()"), "{both}");
    assert!(!both.contains("fn stop()"), "{both}");
    assert!(both.contains("fn last() {}"), "{both}");
    Ok(())
}

/// Break: count a line that an older look held, though a later one told that it went, and its return is told by nobody.
#[test]
fn an_edit_that_is_taken_back_is_told_as_it_came() -> Outcome {
    let world = World::new()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    let main = world.clone.join("src/main.rs");
    asks.reads(&["stop"])?;
    fs::write(&main, MAIN.replace("let kept = Kept;", "let held = Kept;"))?;
    asks.reads(&["stop"])?;
    fs::write(&main, MAIN)?;
    let back = asks.reads(&["stop"])?;
    let news = "     7 -    let held = Kept;\n     7 +    let kept = Kept;\n";
    assert!(back.contains(news), "{back}");
    let same = asks.reads(&["stop"])?;
    assert!(
        same.contains("`stop` src/main.rs:6: still the same"),
        "{same}"
    );
    Ok(())
}

/// Break: hold back what a look at a part of it told, and of the whole a line only went.
#[test]
fn what_came_in_a_part_is_told_with_what_went_of_the_whole() -> Outcome {
    let code = "trait Rings {\n    fn ring();\n    fn stop();\n}\n";
    let world = World::with(code)?;
    world.keeps(&[
        Of("Rings", "src/main.rs", [1, 1, 4], false, false, &[]),
        Of("Rings::ring", "src/main.rs", [2, 2, 2], false, false, &[]),
    ])?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    asks.reads(&["src/main.rs:1"])?;
    let edited = code.replace("ring()", "ring(&self)");
    fs::write(world.clone.join("src/main.rs"), edited)?;
    let part = asks.reads(&["src/main.rs:2"])?;
    assert!(part.contains("     2 +    fn ring(&self);\n"), "{part}");
    let whole = asks.reads(&["src/main.rs:1"])?;
    let news = "     2 -    fn ring();\n     2 +    fn ring(&self);\n";
    assert!(whole.contains(news), "{whole}");
    let same = asks.reads(&["src/main.rs:1"])?;
    assert!(!same.contains("ring(&self)"), "{same}");
    Ok(())
}

/// Breaks: print an outline again that stands above; or call it the same though an item moved in it.
#[test]
fn an_outline_that_stands_above_is_only_named() -> Outcome {
    let world = World::new()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    fs::write(world.clone.join("src/main.rs"), long(MAIN))?;
    let first = asks.reads(&["src/main.rs"])?;
    assert!(first.contains("\nsrc/main.rs holds "), "{first}");
    assert!(first.contains("  `stop`, "), "{first}");
    let again = asks.reads(&["src/main.rs"])?;
    assert!(
        again.contains("### What src/main.rs holds: still the same "),
        "{again}"
    );
    assert!(!again.contains("  `stop`, "), "{again}");
    let all = asks.told(&["--whole", "src/main.rs"])?;
    assert!(all.contains("  `stop`, "), "{all}");
    let moved = format!("use std::fs;\n\n{MAIN}");
    fs::write(world.clone.join("src/main.rs"), long(&moved))?;
    let anew = asks.reads(&["src/main.rs"])?;
    assert!(anew.contains("     8  `stop`, "), "{anew}");
    Ok(())
}

/// Breaks: print lists past what a session shows, and it shows a file's name in their place; give the first file all of the room;
/// or leave out how the rest is printed.
#[test]
fn lists_share_the_room_of_one_output() -> Outcome {
    let world = World::new()?;
    let long = "a_name_as_long_as_somebody_writes_one_who_tells_all_that_a_function_does";
    let names: Vec<[String; 2]> = (1..=400)
        .map(|nth| ["first", "last"].map(|file| format!("{long}_{file}_{nth}")))
        .collect();
    let mut items = Vec::new();
    for (line, [first, last]) in (1..).zip(&names) {
        for (name, file) in [(first, "src/first.rs"), (last, "src/last.rs")] {
            items.push(Of(name, file, [line; 3], false, false, &[]));
        }
    }
    world.keeps(&items)?;
    let told = world.code(&["src/first.rs", "src/last.rs"])?.stdout;
    assert!(told.len() <= 30_000, "{} bytes", told.len());
    for file in ["first", "last"] {
        assert!(told.contains(&format!("`{long}_{file}_100`")), "{told}");
        let head = told
            .lines()
            .find(|line| line.starts_with(&format!("src/{file}.rs holds 400")));
        let head = head.ok_or("its head")?;
        assert!(head.contains(&format!("`co code src/{file}.rs:")), "{head}");
        assert!(head.contains("prints the others"), "{head}");
    }
    Ok(())
}

/// Break: look for a list in any answer above, and one that is back as it was is told by the place of an older one.
#[test]
fn a_list_is_the_same_as_the_last_one_alone() -> Outcome {
    let world = World::new()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    let main = world.clone.join("src/main.rs");
    fs::write(&main, long(MAIN))?;
    asks.reads(&["src/main.rs"])?;
    fs::write(&main, long(&format!("use std::fs;\n\n{MAIN}")))?;
    let moved = asks.reads(&["src/main.rs"])?;
    assert!(moved.contains("     8  `stop`, "), "{moved}");
    let still = asks.reads(&["src/main.rs"])?;
    assert!(still.contains("still the same 7 as above"), "{still}");
    fs::write(&main, long(MAIN))?;
    let back = asks.reads(&["src/main.rs"])?;
    assert!(back.contains("     6  `stop`, "), "{back}");
    let same = asks.reads(&["src/main.rs"])?;
    assert!(same.contains("still the same 7 as above"), "{same}");
    Ok(())
}

/// A file whose two functions of one name have callers of their own.
const TWINS: &str = "fn of() {
}
fn of() {
}
// They call.
fn a() { of(); }
fn b() { of(); }
fn e() { of(); }
fn f() { of(); }
fn c() { of(); }
fn d() { of(); }
";

impl World {
    /// That of `TWINS`: all but `d` call the first `of`, and all but `c` the second.
    fn of_twins() -> Outcome<World> {
        let world = World::with(TWINS)?;
        world.keeps_twins()?;
        Ok(world)
    }

    fn keeps_twins(&self) -> Outcome {
        const FILE: &str = "src/main.rs";
        let both = [(2, 6), (3, 7), (4, 8), (5, 9)];
        let of = |last| [&both[..], &[last]].concat();
        let named = |(by, line)| (by, line, "Named");
        let first: Vec<_> = of((6, 10)).into_iter().map(named).collect();
        let second: Vec<_> = of((7, 11)).into_iter().map(named).collect();
        self.keeps(&[
            Of("of", FILE, [1, 1, 2], false, false, &first),
            Of("of", FILE, [3, 3, 4], false, false, &second),
            Of("a", FILE, [6, 6, 6], false, false, &[]),
            Of("b", FILE, [7, 7, 7], false, false, &[]),
            Of("e", FILE, [8, 8, 8], false, false, &[]),
            Of("f", FILE, [9, 9, 9], false, false, &[]),
            Of("c", FILE, [10, 10, 10], false, false, &[]),
            Of("d", FILE, [11, 11, 11], false, false, &[]),
        ])
    }
}

/// Breaks: print a whole list again where one line of it moved; or hide what went.
#[test]
fn only_the_lines_that_moved_in_a_list_are_told() -> Outcome {
    let world = World::of_twins()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    let ask = ["--callers", "0", "src/main.rs:1"];
    let first = asks.reads(&ask)?;
    assert!(first.contains("### Who calls it: 5\n- `a` "), "{first}");
    let moved = TWINS.replace("fn c()", "// It calls.\nfn c()");
    fs::write(world.clone.join("src/main.rs"), moved)?;
    let since = asks.reads(&ask)?;
    let news = "### Who calls it: 5, still the same as above: 4\n- `c` src/main.rs:11: fn c() { of(); }\n\
                Gone since:\n- `c` src/main.rs:10: fn c() { of(); }\n";
    assert!(since.contains(news), "{since}");
    assert!(since.contains("`--whole` prints all"), "{since}");
    let same = asks.reads(&ask)?;
    assert!(
        same.contains("### Who calls it: still the same 5 as above\n"),
        "{same}"
    );
    Ok(())
}

/// Breaks: know the item of a list by its name, and the callers of another one of that name are told as gone; or by its
/// line alone, and an edit above it prints the list again.
#[test]
fn a_list_is_known_by_its_item() -> Outcome {
    let world = World::of_twins()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    let ask = |line: &str| asks.reads(&["--callers", "0", line]);
    ask("src/main.rs:1")?;
    let twin = ask("src/main.rs:3")?;
    assert!(twin.contains("### Who calls it: 5\n- `a` "), "{twin}");
    assert!(!twin.contains("Gone since"), "{twin}");
    // Both move down by a line, and their callers stand where they did.
    let moved = format!("//\n{}", TWINS.replace("// They call.\n", ""));
    fs::write(world.clone.join("src/main.rs"), moved)?;
    for line in ["src/main.rs:2", "src/main.rs:4"] {
        let same = ask(line)?;
        assert!(
            same.contains("### Who calls it: still the same 5 as above\n"),
            "{line}: {same}"
        );
    }
    Ok(())
}

/// Break: pass over the last list since the line of its item changed after it, and one from before that is told as the last.
#[test]
fn a_list_is_compared_with_none_older_than_the_last() -> Outcome {
    let world = World::of_twins()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    let main = world.clone.join("src/main.rs");
    let ask = ["--callers", "0", "src/main.rs:1"];
    asks.reads(&ask)?;
    let edited = TWINS
        .replacen("fn of()", "fn of(_x: u8)", 1)
        .replace("fn c()", "// It calls.\nfn c()");
    fs::write(&main, edited)?;
    let moved = asks.reads(&ask)?;
    assert!(moved.contains("- `c` src/main.rs:11: "), "{moved}");
    fs::write(&main, TWINS)?;
    let back = asks.reads(&ask)?;
    assert!(back.contains("### Who calls it: 5\n- `a` "), "{back}");
    assert!(back.contains("- `c` src/main.rs:10: "), "{back}");
    Ok(())
}

/// Break: pass over the last list since the file of its item did not read then, and one from before that is told as the last.
#[test]
fn a_list_of_a_time_when_its_file_did_not_read_counts_as_the_last() -> Outcome {
    let mut world = World::with("fn of() {\n}\n")?;
    // The file of the item is a link that stays, so that only what it leads to stops reading.
    let (real, outside, calls) = (
        world.clone.join("src/real.rs"),
        world.folder.path().join("outside.rs"),
        world.clone.join("src/calls.rs"),
    );
    let main = world.clone.join("src/main.rs");
    fs::rename(&main, &real)?;
    symlink("real.rs", &main)?;
    let callers = "fn a() { of(); }\nfn b() { of(); }\n";
    fs::write(&calls, callers)?;
    world.head = world.clone.commit_all("callers");
    let by = [(1, 1, "Named"), (2, 2, "Named")];
    world.keeps(&[
        Of("of", "src/main.rs", [1, 1, 2], false, false, &by),
        Of("a", "src/calls.rs", [1, 1, 1], false, false, &[]),
        Of("b", "src/calls.rs", [2, 2, 2], false, false, &[]),
    ])?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    let ask = ["--callers", "0", "of"];
    asks.reads(&ask)?;
    fs::rename(&real, &outside)?;
    symlink(&outside, &real)?;
    fs::write(&calls, callers.replace("fn b", "// It calls.\nfn b"))?;
    let moved = asks.reads(&ask)?;
    assert!(moved.contains("- `b` src/calls.rs:3"), "{moved}");
    fs::remove_file(&real)?;
    fs::rename(&outside, &real)?;
    fs::write(&calls, callers)?;
    let back = asks.reads(&ask)?;
    assert!(back.contains("- `b` src/calls.rs:2"), "{back}");
    Ok(())
}

/// Break: compare the lists of two items whose file lies outside of the folder, and the callers of one are told as gone.
#[test]
fn a_list_of_an_item_that_does_not_read_is_told_whole() -> Outcome {
    let mut world = World::with(TWINS)?;
    let (main, outside) = (
        world.clone.join("src/main.rs"),
        world.folder.path().join("outside.rs"),
    );
    fs::rename(&main, &outside)?;
    symlink(&outside, &main)?;
    world.head = world.clone.commit_all("a link");
    world.keeps_twins()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    for line in ["src/main.rs:1", "src/main.rs:3"] {
        let told = asks.reads(&["--callers", "0", line])?;
        assert!(told.contains("### Who calls it: 5\n- `a` "), "{told}");
    }
    Ok(())
}

/// Break: ask each look for its lists, and one that was written without them does not read: its code is printed again.
#[test]
fn a_look_without_lists_still_holds_its_code() -> Outcome {
    let world = World::new()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    asks.reads(&["stop"])?;
    let home = Home::at(world.folder.path());
    for look in fs::read_dir(home.cache("co/looks").join(Asks::NAME))? {
        let path = look?.path();
        let text = fs::read_to_string(&path)?;
        let (before, _) = text.split_once(r#","lists":"#).ok_or("no lists")?;
        fs::write(&path, format!("{before}}}"))?;
    }
    let again = asks.told(&["stop"])?;
    assert!(
        again.contains("`stop` src/main.rs:6: still the same as above"),
        "{again}"
    );
    Ok(())
}

/// Break: tell only what went from before a line that stands, and a function without its last line reads as the same.
#[test]
fn a_last_line_that_went_is_told() -> Outcome {
    let chain = "let all = every\n    .first()\n    .second()\n";
    let world = World::with(chain)?;
    world.keeps(&[Of("all", "src/main.rs", [1, 1, 3], false, false, &[])])?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    asks.reads(&["all"])?;
    let cut = chain.replace("    .second()\n", "");
    fs::write(world.clone.join("src/main.rs"), cut)?;
    let all = asks.reads(&["all"])?;
    assert!(all.contains("     3 -    .second()\n"), "{all}");
    Ok(())
}

/// Break: know code by its path alone, and a file of another repository is told as a change of the first one's.
#[test]
fn code_of_another_repository_is_no_change_of_what_was_read() -> Outcome {
    let world = World::new()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    asks.reads(&["stop"])?;
    let id = StoreId::of(&world.folder.path().join("tasks"))?;
    let indexes = Home::at(world.folder.path())
        .state_dir(&id)
        .join("indexes/acme");
    fs::rename(indexes.join("station"), indexes.join("depot"))?;
    let depot = "https://github.com/acme/depot.git";
    world.clone.run(&["remote", "set-url", "origin", depot]);
    let stop = asks.reads(&["stop"])?;
    assert!(stop.contains(STOP), "{stop}");
    Ok(())
}

/// Breaks: look at what `co code` printed alone, and a function that a review holds is printed again; or refuse, or leave code out,
/// where the transcript does not read.
#[test]
fn code_of_a_review_that_stands_above_is_only_named() -> Outcome {
    let world = World::new()?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    let home = Home::at(world.folder.path());
    let looks = home.cache("co/looks").join(Asks::NAME);
    fs::create_dir_all(&looks)?;
    let head = &world.head;
    let look = format!(
        r#"{{"before":null,"last":{{"head":"{head}","base":"{head}","known":{{"lines":{{"src/main.rs":[[6,9]]}},"added":{{}},"removed":{{}},
            "pieces":[{{"file":"src/main.rs","name":"stop","lines":{{"start":6,"end":9}},"in_view":true}}],"told":[],"placed":{{}},"changed":[]}},
            "parts":[["read"]]}}}}"#
    );
    fs::write(looks.join("code-acme-station-1.json"), look)?;
    let before = asks.told(&["stop"])?;
    assert!(before.contains(STOP), "{before}");
    let seen = home.cache("co/seen");
    fs::create_dir_all(&seen)?;
    fs::write(seen.join(Asks::NAME), "{\"mark\":\"read\",\"length\":0}\n")?;
    let stop = asks.told(&["--callers", "1", "stop"])?;
    assert!(
        stop.contains("`stop` src/main.rs:6: still the same"),
        "{stop}"
    );
    assert!(stop.contains("     1  /// Starts.\n"), "{stop}");
    fs::remove_file(asks.transcript())?;
    let unknown = asks.told(&["stop"])?;
    assert!(unknown.contains(STOP), "{unknown}");
    Ok(())
}

/// Breaks: print a caller whole above the step that was asked for, or by a line below it; or lose the place of one.
#[test]
fn callers_stand_whole_up_to_the_step_that_is_asked_for() -> Outcome {
    let world = World::new()?;
    let start = "     1  /// Starts.\n";
    let last = "#### `last` src/main.rs:20 uses `start`\n    20  fn last() {}\n";
    let places = [
        "### Who calls it: 1\n- `start` src/main.rs:3: stop();\n",
        "### Callers, step 2 up: 1\n- `last` src/main.rs:20: fn last() {}\n",
    ];
    for (steps, whole, lines) in [
        (Some("0"), vec![], &places[..1]),
        (None, vec![], &places[..1]),
        (Some("1"), vec![start], &places[1..]),
        (Some("2"), vec![start, last], &[]),
        (Some("all"), vec![start, last], &[]),
    ] {
        let steps: Vec<&str> = steps
            .map(|steps| ["--callers", steps])
            .into_iter()
            .flatten()
            .collect();
        let told = world.code(&[&steps[..], &["stop"]].concat())?;
        for code in [start, last] {
            let is = told.stdout.contains(code);
            assert_eq!(is, whole.contains(&code), "{steps:?} {code}: {told}");
        }
        for place in places {
            let is = told.stdout.contains(place);
            assert_eq!(is, lines.contains(&place), "{steps:?} {place}: {told}");
        }
    }
    assert_ne!(world.code(&["--callers", "some", "stop"])?.code, Some(0));
    Ok(())
}

fn shell(command: &str) -> ToolCall {
    ToolCall {
        tool_name: "Bash".to_owned(),
        tool_input: ToolInput {
            command: Some(command.to_owned()),
            ..ToolInput::default()
        },
        ..ToolCall::default()
    }
}

/// Breaks: cut the function, a caller, a type or a test; call a test that comes by a caller one that names the function; keep
/// silent on which commit tells the callers; or leave A out of the callers of B where both are asked for.
#[test]
fn a_name_is_printed_with_its_callers_types_and_tests() -> Outcome {
    let world = World::new()?;
    let stop = world.code(&["--around", "stop"])?;
    assert_eq!(stop.code, Some(0), "{stop}");
    for told in [
        &*format!("The code of {}, by its index.\n", &world.head[..7]),
        "- The code below `mac/` was not read.\n",
        "     6  fn stop() {\n     7      let kept = Kept;\n     8  }\n",
        "### Who calls it: 1\n",
        "#### `start` src/main.rs:3 uses `stop`\n     1  /// Starts.\n",
        "### The types that it names: 1\n",
        "    10  struct Kept;\n",
        "### No test names it; those nearest to it, 2 calls up: 1\n",
        "     2  fn it_starts() {\n",
    ] {
        assert!(stop.stdout.contains(told), "{told}: {stop}");
    }
    let both = world.code(&["--around", "start", "stop"])?;
    let (start, stop) = both.stdout.split_once("\n## `stop`").ok_or("both")?;
    assert!(start.contains("### Tests that name it"), "{both}");
    assert!(stop.contains("### Who calls it: 1\n"), "{both}");
    assert!(stop.contains("`start` src/main.rs:3 uses `stop`"), "{both}");
    let declared = world.code(&["Rings::ring"])?.stdout;
    let implements =
        "### What implements it: 1\n- `Kept::ring` src/main.rs:17: fn ring() {}\n";
    assert!(declared.contains(implements), "{declared}");
    Ok(())
}

/// Break: call a trait's declaration the caller of what stands for it, and nobody hears who calls that by the trait.
#[test]
fn a_function_of_an_impl_is_called_by_who_calls_its_trait_s() -> Outcome {
    let ring = World::new()?.code(&["--around", "Kept::ring"])?;
    for told in [
        "### Who calls it: 1\n",
        "#### `last` src/main.rs:20 uses `Rings::ring`\n",
        "### What it stands for, so that a caller of that may mean it: 1\n- `Rings::ring` src/main.rs:13\n",
    ] {
        assert!(ring.stdout.contains(told), "{told}: {ring}");
    }
    Ok(())
}

/// Breaks: print a file that is being edited as the index's commit has it, or at its lines; print a function that went, or
/// what came into its place, or call one its caller; print a file that lies elsewhere, behind a link; or say nothing of what the index does not know.
#[test]
fn code_is_printed_as_it_stands_in_the_folder() -> Outcome {
    let world = World::new()?;
    let edited = MAIN
        .replace("/// Starts.", "use std::fs;\n\n/// Starts.")
        .replace("    let kept = Kept;", "    let kept = Kept;\n    kept;")
        .replace("fn last() {}\n", "");
    fs::write(world.clone.join("src/main.rs"), &edited)?;
    let stop = world.code(&["--around", "stop"])?;
    for told in [
        "Who calls whom is read at",
        "Files that differ from that commit: 1.\n",
        "     8  fn stop() {\n     9      let kept = Kept;\n    10      kept;\n    11  }\n",
        "`start` src/main.rs:5 uses `stop`\n     3  /// Starts.\n",
        "    13  struct Kept;\n",
    ] {
        assert!(stop.stdout.contains(told), "{told}: {stop}");
    }
    let renamed = MAIN.replace("fn stop() {\n    let", "fn halt() {\n    let");
    fs::write(world.clone.join("src/main.rs"), renamed)?;
    let stop = world.code(&["stop"])?;
    assert!(stop.stdout.contains("holds no `stop`"), "{stop}");
    let start = world.code(&["--around", "start"])?;
    assert!(!start.stdout.contains("`stop` src/main.rs"), "{start}");
    fs::write(world.clone.join("src/main.rs"), edited)?;
    let last = world.code(&["last"])?;
    assert_eq!(last.code, Some(1), "{last}");
    assert!(last.stdout.contains("holds no `last`"), "{last}");
    let tests = world.clone.join("tests/all.rs");
    fs::remove_file(&tests)?;
    let start = world.code(&["--around", "start"])?;
    assert!(!start.stdout.contains("it_starts"), "{start}");
    let elsewhere = world.folder.path().join("elsewhere.rs");
    fs::write(&elsewhere, "secret\nsecret\nsecret\nsecret\n")?;
    let main = world.clone.join("src/main.rs");
    fs::remove_file(&main)?;
    symlink(&elsewhere, &main)?;
    let led = world.code(&["stop"])?;
    assert!(!led.stdout.contains("secret"), "{led}");
    Ok(())
}

/// Breaks: ask git by the settings of the folder, and a file that nobody edited, or a repository inside, counts as edited; or
/// write its index, which a commit beside it then finds locked.
#[test]
fn the_settings_of_a_folder_change_nothing_of_what_is_told() -> Outcome {
    let world = World::new()?;
    world
        .clone
        .run(&["config", "filter.odd.clean", "tr a-z A-Z"]);
    fs::write(world.clone.join(".git/info/attributes"), "* filter=odd\n")?;
    // Written anew, so that git compares its text.
    fs::remove_file(world.clone.join("src/main.rs"))?;
    fs::write(world.clone.join("src/main.rs"), MAIN)?;
    let inner = world.clone.join("inner");
    fs::create_dir(&inner)?;
    inner.init("main");
    fs::write(inner.join("read.md"), "one\n")?;
    inner.commit_all("another station");
    world.clone.run(&["add", "inner"]);
    let index = fs::read(world.clone.join(".git/index"))?;
    let stop = world.code(&["stop"])?;
    let told = format!("The code of {}, by its index.\n", &world.head[..7]);
    assert!(stop.stdout.contains(&told), "{stop}");
    let after = fs::read(world.clone.join(".git/index"))?;
    assert!(index == after, "git wrote its index");
    Ok(())
}

/// Breaks: hold all that git writes of the folder, whatever it takes.
#[test]
fn a_folder_that_changed_past_the_limit_is_refused() -> Outcome {
    let world = World::new()?;
    let line = "// a line of a file that a program wrote anew, and that git knows\n";
    let lines = usize::try_from(MOST_TEXT)? / line.len() + 1;
    fs::write(world.clone.join("tests/all.rs"), line.repeat(lines))?;
    let done = world.code(&["last"])?;
    let told = "the lines that changed in this folder take more than 64 MB";
    assert!(done.stderr.contains(told), "{done}");
    assert_eq!(done.code, Some(1), "{done}");
    Ok(())
}

/// Breaks: take one of several for the one that is meant, or hide the others; lose a file or a
/// line of one; or take a name that nobody has for a success.
#[test]
fn a_word_names_a_file_a_line_or_an_item() -> Outcome {
    let world = World::new()?;
    let several = world.code(&["ring"])?;
    for told in [
        "2 have a name that ends with `ring`",
        "    13      fn ring();\n",
        "    17      fn ring() {}\n",
    ] {
        assert!(several.stdout.contains(told), "{told}: {several}");
    }
    for line in ["src/main.rs:17", "main.rs:17", "./src/main.rs:17"] {
        let one = world.code(&[line])?;
        assert!(one.stdout.contains("\n## `Kept::ring`"), "{one}");
    }
    let path = world.clone.canonicalize()?.join("src/main.rs");
    fs::write(&path, long(MAIN))?;
    for file in ["main.rs", path.to_str().ok_or("a path of letters")?] {
        let outline = world.code(&[file])?;
        let told = "src/main.rs holds 7; `co code src/main.rs:1-420` prints its text:\n     2  `start`, function\n     6  `stop`, function\n";
        assert!(outline.stdout.contains(told), "{outline}");
    }
    let none = world.code(&["nobody"])?;
    assert_eq!(none.code, Some(1), "{none}");
    assert!(none.stdout.contains("holds no `nobody`"), "{none}");
    Ok(())
}

/// Breaks: find a function that shares its name in its contract only by what it takes too; or a name only below its package, as
/// the index writes it; take off a package that the item is not of; or lose such a function once the line of its name changed.
#[test]
fn a_name_is_found_without_what_it_takes_and_below_its_package() -> Outcome {
    let world = World::new()?;
    let main = "src/main.rs";
    let gate = "crates/gate-keeper/src/lib.rs";
    fs::create_dir_all(world.clone.join("crates/gate-keeper/src"))?;
    fs::write(world.clone.join(gate), "fn opens() {}\n")?;
    world.keeps(&[
        Of("Shop::pay(address)", main, [2, 2, 4], false, false, &[]),
        Of(
            "Shop::pay(address,uint256)",
            main,
            [6, 6, 8],
            false,
            false,
            &[],
        ),
        Of("Shop::payable", main, [10, 10, 10], false, false, &[]),
        Of("door::opens", gate, [1, 1, 1], false, false, &[]),
    ])?;
    for name in ["pay", "Shop::pay", "crate::Shop::pay"] {
        let told = world.code(&[name])?.stdout;
        assert!(
            told.contains("2 have a name that ends with "),
            "{name}: {told}"
        );
        assert!(!told.contains("Shop::payable"), "{name}: {told}");
    }
    for name in [
        "Shop::pay(address)",
        "crate::door::opens",
        "gate_keeper::door::opens",
        "gate-keeper::opens",
    ] {
        let told = world.code(&["--callers", "0", name])?;
        assert_eq!(told.code, Some(0), "{told}");
        assert_eq!(told.stdout.matches("\n#### ").count(), 1, "{name}: {told}");
    }
    let other = world.code(&["shop::door::opens"])?;
    assert_eq!(other.code, Some(1), "{other}");

    world.keeps(&[Of(
        "Kept::stop(address)",
        main,
        [6, 6, 8],
        false,
        false,
        &[],
    )])?;
    let edited = MAIN.replace("fn stop() {", "fn stop(now: bool) {");
    fs::write(world.clone.join(main), edited)?;
    let stop = world.code(&["Kept::stop"])?;
    assert!(
        stop.stdout.contains("     6  fn stop(now: bool) {\n"),
        "{stop}"
    );
    Ok(())
}

/// Breaks: print more than a session shows of one output; leave a function out for the callers of another; leave a caller of many without its line or its count; or print
/// the outline of a file without an end; or name a command that reads the folder where a commit was asked for.
#[test]
fn callers_without_room_stand_as_a_line() -> Outcome {
    let caller = |nth: usize| {
        format!(
            "fn caller{nth}() {{\n    // {}\n    called();\n}}\n",
            "x".repeat(400)
        )
    };
    let main = format!(
        "fn called() {{}}\n{}",
        (0..300).map(caller).collect::<String>()
    );
    let world = World::with(&main)?;
    let calls: Vec<(u32, u32, &str)> =
        (1..=300).map(|by| (by, by * 4, "Named")).collect();
    let names: Vec<String> = (0..300).map(|nth| format!("caller{nth}")).collect();
    let called = Of("called", "src/main.rs", [1, 1, 1], false, false, &calls);
    let callers = (0..).zip(&names).map(|(nth, name)| {
        let first = nth * 4 + 2;
        Of(
            name,
            "src/main.rs",
            [first, first, first + 3],
            false,
            false,
            &[],
        )
    });
    let items: Vec<Of<'_>> = [called].into_iter().chain(callers).collect();
    world.keeps(&items)?;
    let told = world.code(&["--around", "called"])?;
    let text = &told.stdout;
    assert!(text.len() <= 30_000, "{} bytes", text.len());
    let whole = text.matches("\n#### `caller").count();
    assert!(whole > 30, "{whole} stand whole");
    let lines = text.matches("\n- `caller").count();
    let more = text.lines().find_map(|line| {
        line.strip_prefix("- ")?
            .strip_suffix(" more")?
            .parse::<usize>()
            .ok()
    });
    assert_eq!(whole + lines + more.unwrap_or_default(), 300, "{text}");

    let at_commit = world.code(&["--at", "HEAD", "--around", "called"])?.stdout;
    let command = format!("co code --at {}", &world.head[..7]);
    let rest = format!("carries no more in one call. `{command} --around src/main.rs:");
    assert!(at_commit.contains(&rest), "{at_commit}");

    let alone = world.code(&["called"])?.stdout;
    assert!(alone.len() <= 6_000, "{} bytes", alone.len());
    let named = alone.matches("\n- `caller").count();
    assert!(
        alone.contains(&format!("\n- {} more\n", 300 - named)),
        "{alone}"
    );
    let rest = "`co code --in src/main.rs -- 'called('` prints those of one file.";
    assert!(alone.contains(rest), "{alone}");

    // Each is asked for with another that has many callers, and stands whole all the same.
    let long = format!("fn long() {{\n    // {}\n}}\n", "x".repeat(18_000));
    fs::write(world.clone.join("src/long.rs"), &long)?;
    let own = Of("long", "src/long.rs", [1, 1, 3], false, false, &[]);
    let items: Vec<Of<'_>> = items.into_iter().chain([own]).collect();
    world.keeps(&items)?;
    let both = world.code(&["--around", "called", "long"])?.stdout;
    assert!(
        both.contains("     1  fn long() {\n     2      // xxx"),
        "{both}"
    );
    assert!(both.contains("\n#### `caller"), "{both}");
    assert!(both.len() <= 30_000, "{} bytes", both.len());

    // A path that would end the command and begin another stands in quotes.
    let odd = "src/a; b.rs";
    fs::write(world.clone.join(odd), &long)?;
    let own = [
        Of("long", "src/long.rs", [1, 1, 3], false, false, &[]),
        Of("odd", odd, [1, 1, 3], false, false, &[]),
    ];
    world.keeps(&own)?;
    let both = world.code(&["long", "odd"])?.stdout;
    assert!(
        both.contains("`co code 'src/a; b.rs:1'` prints all"),
        "{both}"
    );

    let many: Vec<Of<'_>> = (0..500)
        .map(|_| Of("called", "src/main.rs", [1, 1, 1], false, false, &[]))
        .collect();
    world.keeps(&many)?;
    let outline = world.code(&["main.rs"])?.stdout;
    assert_eq!(outline.matches("`called`").count(), 400, "{outline}");
    assert!(outline.ends_with("- 100 more\n"), "{outline}");
    let below = "the first 400 here, and `co code src/main.rs:1` prints the others";
    assert!(outline.contains(below), "{outline}");
    Ok(())
}

/// Breaks: take a search in what a program prints for one of files; or miss one behind another command or an option with a value.
#[test]
fn a_search_of_files_is_told_from_one_in_an_output() {
    for (command, is_search) in [
        ("grep -rn \"fn start\" src", true),
        ("cd ~/station && rg -n 'Duty::start|read_all' crates", true),
        ("grep -rn -A 5 read_all crates", true),
        ("rg --glob '*.rs' read_all", true),
        ("rg --glob read_all", false),
        ("git -C ~/station grep read_all", true),
        ("git -c color.ui=never --no-pager grep read_all", true),
        ("git show HEAD:src/main.rs | grep read_all", false),
        ("git log -p | grep read_all", false),
        ("ls src | grep read_all", false),
        ("echo grep read_all", false),
    ] {
        assert_eq!(shell(command).searches(), is_search, "{command}");
    }
}

/// Breaks: print a function that encloses the lines twice, or what stands around it; say that nobody calls it, which was not
/// asked; leave out lines that are in no item, or
/// a function that is newer than the index; or take the lines of a long function for all of it, which no command prints.
#[test]
fn lines_bring_the_whole_functions_that_hold_them() -> Outcome {
    let world = World::new()?;
    let two = world.code(&["src/main.rs:3-7"])?.stdout;
    for told in ["     2  fn start() {\n", "     8  }\n"] {
        assert_eq!(two.matches(told).count(), 1, "{told}: {two}");
    }
    assert!(!two.contains("Who calls it"), "{two}");
    assert!(!two.contains("no caller"), "{two}");
    let nested = world.code(&["src/main.rs:12-13"])?.stdout;
    assert_eq!(nested.matches("fn ring();").count(), 1, "{nested}");

    let newer = MAIN.replace(
        "struct Kept;",
        "fn newer() {\n    stop();\n}\n\nstruct Kept;",
    );
    fs::write(world.clone.join("src/main.rs"), newer)?;
    let whole = "    10  fn newer() {\n    11      stop();\n    12  }\n";
    for asked in ["src/main.rs:10-12", "src/main.rs:11"] {
        let new = world.code(&[asked])?;
        assert_eq!(new.code, Some(0), "{new}");
        assert!(new.stdout.contains(whole), "{asked}: {new}");
    }

    let long = format!(
        "fn long() {{\n{}}}\n",
        "    // a line of it\n".repeat(3_000)
    );
    fs::write(world.clone.join("src/main.rs"), long)?;
    world.keeps(&[Of("long", "src/main.rs", [1, 1, 3_002], false, false, &[])])?;
    let part = world.code(&["src/main.rs:40-90"])?.stdout;
    assert_eq!(part.matches("a line of it").count(), 51, "{part}");

    fs::create_dir(world.clone.join("other"))?;
    for file in ["src/main.rs", "other/main.rs"] {
        fs::write(world.clone.join(file), MAIN)?;
    }
    world.keeps(&[
        Of("stop", "src/main.rs", [6, 6, 8], false, false, &[]),
        Of("stop", "other/main.rs", [6, 6, 8], false, false, &[]),
    ])?;
    let files = world.code(&["main.rs:3-7"])?;
    let told = "2 files end with `main.rs:3-7`: ask for one by more of its path.\n- other/main.rs\n- src/main.rs\n";
    assert!(files.stdout.contains(told), "{files}");
    Ok(())
}

/// Breaks: say of a file without code, or of a line past its end, that nothing is there or that all is well; or read one that
/// git does not track, where a secret may stand.
#[test]
fn a_file_without_code_is_read_where_git_tracks_it() -> Outcome {
    let world = World::new()?;
    let settings = "[package]\nname = \"station\"\n";
    fs::write(world.clone.join("Cargo.toml"), settings)?;
    fs::write(world.clone.join(".env"), "TOKEN=hidden\n")?;
    world.clone.run(&["add", "Cargo.toml"]);
    let told = "     1  [package]\n     2  name = \"station\"\n";
    for asked in ["Cargo.toml", "Cargo.toml:1-20", "./src/../Cargo.toml:1-2"] {
        let file = world.code(&[asked])?;
        assert!(file.stdout.contains(told), "{asked}: {file}");
    }
    let past = world.code(&["Cargo.toml:30"])?;
    assert_eq!(past.code, Some(1), "{past}");
    assert!(past.stdout.contains("no code stands there"), "{past}");
    // Git tracks the first link, but not what it leads to; the other one leads to a file that git tracks.
    symlink(".env", world.clone.join("notes.md"))?;
    symlink("Cargo.toml", world.clone.join("same.toml"))?;
    world.clone.run(&["add", "notes.md", "same.toml"]);
    let same = world.code(&["same.toml"])?;
    assert!(same.stdout.contains(told), "{same}");
    for asked in [".env", ".env:1", "notes.md", "notes.md:1", "TOKEN="] {
        let secret = world.code(&[asked])?;
        assert_eq!(secret.code, Some(1), "{secret}");
        assert!(!secret.stdout.contains("hidden"), "{asked}: {secret}");
    }
    Ok(())
}

/// Breaks: print the line of a text alone, without its function or the block that it opens, or its function twice; read the text as a pattern or as an option of git; or pass
/// over code that git does not track yet, or settings.
#[test]
fn a_text_brings_the_whole_functions_that_hold_it() -> Outcome {
    let world = World::new()?;
    fs::write(
        world.clone.join("src/new.rs"),
        "fn fresh() { let kept = 1; }\n",
    )?;
    fs::write(world.clone.join("set.toml"), "a = 1\nlet kept = 2\n")?;
    world.clone.run(&["add", "set.toml"]);
    let kept = world.code(&["let kept"])?;
    assert_eq!(kept.code, Some(0), "{kept}");
    for told in [
        "holds no `let kept`. 3 lines hold that text:\n",
        STOP,
        "\nset.toml:2: let kept = 2\n",
        "\nsrc/main.rs:7:     let kept = Kept;  (in `stop`)\n",
        "\nsrc/new.rs:1: fn fresh() { let kept = 1; }\n",
    ] {
        assert_eq!(kept.stdout.matches(told).count(), 1, "{told}: {kept}");
    }
    let block = "     1  a = 1\n     2  let kept = 2\n";
    assert!(kept.stdout.contains(block), "{kept}");
    let (places, code) = (kept.stdout.find("set.toml:2:"), kept.stdout.find(STOP));
    assert!(places < code, "{kept}");
    let block = world.code(&["impl Rings for"])?.stdout;
    let whole = "    16  impl Rings for Kept {\n    17      fn ring() {}\n    18  }\n";
    assert!(block.contains(whole), "{block}");
    let none = world.code(&["--", "let.kept", "-kept"])?;
    assert_eq!(none.code, Some(1), "{none}");
    assert!(
        none.stdout
            .contains("holds no `-kept`. No line holds that text"),
        "{none}"
    );
    Ok(())
}

/// Breaks: read a choice sign for sign, also where a line quotes it; take one with an empty side, which is on every line; call
/// one that git does not read found nowhere, without the reason; or leave out files that are no code.
#[test]
fn a_choice_brings_the_places_of_each_of_its_texts() -> Outcome {
    let world = World::new()?;
    fs::write(world.clone.join("notes.md"), "one\nlet kept\nlast(|| x)\n")?;
    fs::write(world.clone.join("token.txt"), "let kept = hidden\n")?;
    world.clone.run(&["add", "notes.md"]);
    for choice in [r"let kept|fn (ring|last)\b", r"let kept\|fn ring\|fn last"] {
        let told = world.code(&[choice])?;
        assert_eq!(told.code, Some(0), "{told}");
        for place in [
            "`. 5 lines hold one of the texts of that choice:\n",
            "\nnotes.md:2: let kept\n",
            "\nsrc/main.rs:7:     let kept = Kept;  (in `stop`)\n",
            "\nsrc/main.rs:20: fn last() {}  (in `last`)\n",
            STOP,
        ] {
            assert_eq!(told.stdout.matches(place).count(), 1, "{place}: {told}");
        }
        assert!(!told.stdout.contains("hidden"), "{told}");
    }
    let so = world.code(&["last(|| x"])?;
    let told =
        "at one side of a `|`. One line holds that text:\nnotes.md:3: last(|| x)\n";
    assert!(so.stdout.contains(told), "{so}");
    for (none, why) in [
        ("kept || nowhere", "nothing stands at one side of a `|`"),
        ("kept(|one| one)", "nothing stands at one side of a `|`"),
        ("if a || b {", "nothing stands at one side of a `|`"),
        ("{ || foo }", "nothing stands at one side of a `|`"),
        (
            "unwrap_or_else(|| {})",
            "nothing stands at one side of a `|`",
        ),
        ("kept(?=x)|", "nothing stands at one side of a `|`"),
        ("nowhere(?:|x)", "nothing stands at one side of a `|`"),
        (" | None", "nothing stands at one side of a `|`"),
        ("Some(_) | ", "nothing stands at one side of a `|`"),
        ("() | None", "nothing stands at one side of a `|`"),
        ("(?i) | None", "nothing stands at one side of a `|`"),
        (
            "nowhere( |x)|(nobody) | (none)",
            "No line holds one of the texts of that choice.",
        ),
        (
            "let kept|fn (ring",
            "in it: fatal: -e option, 'let kept|fn (ring': ",
        ),
        ("let kept|fn (ring", "`\\(` is a bracket of the text."),
        (
            "nowhere[|]|nobody {",
            "No line holds one of the texts of that choice.",
        ),
        (
            "nowhere|nobody",
            "No line holds one of the texts of that choice.",
        ),
    ] {
        let told = world.code(&[none])?;
        assert_eq!(told.code, Some(1), "{told}");
        assert!(told.stdout.contains(why), "{why}: {told}");
    }
    // One line that quotes the choice hides none of the others.
    fs::write(world.clone.join("notes.md"), "grep 'let kept|fn last'\n")?;
    let quoted = world.code(&["let kept|fn last"])?;
    let first = "3 lines hold one of the texts of that choice:\nnotes.md:1: grep 'let kept|fn last'\nsrc/main.rs:7:";
    assert!(quoted.stdout.contains(first), "{quoted}");
    Ok(())
}

/// Break: end the whole call at a choice that stands on more lines than may be held, and the other names go without an answer.
#[test]
fn a_choice_on_too_many_lines_is_read_sign_for_sign() -> Outcome {
    let world = World::new()?;
    let line = format!("// {}\n", "x".repeat(997));
    fs::write(world.clone.join("large.rs"), line.repeat(70_000))?;
    let told = world.code(&["^|let kept", "stop"])?;
    let why = "since git reads no choice in it: the lines that hold these words take more than 64 MB.";
    assert!(told.stdout.contains(why), "{told}");
    assert!(told.stdout.contains(STOP), "{told}");
    Ok(())
}

/// Break: go on after the last line that has room, though a line of the choice stands before that in the file.
#[test]
fn the_rest_of_a_choice_begins_at_its_first_line() -> Outcome {
    let world = World::new()?;
    let long = "x".repeat(200);
    let exact = format!("one|other {long}\n").repeat(60);
    fs::write(
        world.clone.join("notes.md"),
        format!("other alone\n{exact}"),
    )?;
    world.clone.run(&["add", "notes.md"]);
    let told = world.code(&["one|other"])?.stdout;
    assert!(told.contains("\nnotes.md:2: one|other"), "{told}");
    assert!(!told.contains("other alone"), "{told}");
    let rest = "files with such: 1. `co code notes.md:1-61` goes on";
    assert!(told.contains(rest), "{told}");
    Ok(())
}

/// Breaks: read the folder where a commit is asked for, in the code, in a text or in the command that prints one by itself;
/// or answer for a commit that the clone lacks.
#[test]
fn code_is_read_at_the_commit_that_is_asked_for() -> Outcome {
    let world = World::new()?;
    fs::write(
        world.clone.join("src/main.rs"),
        MAIN.replace("kept", "held"),
    )?;
    fs::write(world.clone.join("old.toml"), "gone = true\n")?;
    let then = world.clone.commit_all("another");
    world.clone.run(&["tag", "then"]);
    fs::write(
        world.clone.join("src/main.rs"),
        MAIN.replace("kept", "folder"),
    )?;
    fs::remove_file(world.clone.join("old.toml"))?;
    let at = world.code(&["--at", "then", "stop", "gone =", "old.toml:1"])?;
    for told in [
        &*format!("The code of {}. Who calls whom is read at", &then[..7]),
        "     7      let held = Kept;\n",
        "     1  gone = true\n",
    ] {
        assert!(at.stdout.contains(told), "{told}: {at}");
    }
    let before = world.code(&["--at", "HEAD^", "stop"])?;
    assert!(before.stdout.contains(STOP), "{before}");
    let long = format!("fn long() {{\n    // {}\n}}\n", "x".repeat(18_000));
    fs::write(world.clone.join("src/one.rs"), &long)?;
    fs::write(world.clone.join("src/two.rs"), &long)?;
    let last = world.clone.commit_all("two that are long");
    let both = world.code(&["--at", "HEAD", "src/one.rs", "src/two.rs"])?;
    let again = format!("`co code --at {} src/two.rs:1-3` prints all", &last[..7]);
    assert!(both.stdout.contains(&again), "{again}: {both}");
    let lacks = world.code(&["--at", "nowhere", "stop"])?;
    assert_eq!(lacks.code, Some(1), "{lacks}");
    assert!(lacks.stderr.contains("has no commit `nowhere`"), "{lacks}");
    Ok(())
}

/// Breaks: ask for a clone where the daemon has a copy; name commands that need one, or read another commit; refuse a commit that
/// the copy lacks, whether the clone here holds it or the repository alone; or one that no index stands at or before, as a copy
/// has no commit of its own; refuse the beginning of an id that one commit alone has, or that GitHub alone knows, at the next call
/// too; take a branch of that name for the commit; or ask GitHub for a branch, or the default one, of a repository that stands on
/// this computer.
#[test]
fn code_of_a_named_repository_is_read_in_any_folder() -> Outcome {
    let world = World::with_a_company()?;
    let row = "[[repository]]\nname = \"this.computer/station\"\ncheckout = \"station\"\nmain = \"main\"\n\n[owner]";
    let with_place = settings("company").replacen("[owner]", row, 1);
    fs::write(
        world.folder.path().join("company/bin/co-test.toml"),
        with_place,
    )?;
    let id = StoreId::of(&world.folder.path().join("tasks"))?;
    let state = Home::at(world.folder.path()).state_dir(&id);
    let indexes = state.join("indexes");
    fs::rename(indexes.join("acme"), indexes.join("this.computer"))?;
    let long = format!("fn long() {{\n    // {}\n}}\n", "x".repeat(18_000));
    for name in ["one", "two"] {
        fs::write(world.clone.join(format!("src/{name}.rs")), &long)?;
    }
    let message = format!("two that are long\n\n{}", "One more line.\n".repeat(14));
    let head = world.clone.commit_all(&message);
    let apart = world
        .clone
        .run(&["commit-tree", "HEAD^{tree}", "-m", "apart"]);
    let apart = apart.trim();
    world.clone.run(&["branch", "apart", apart]);
    let copy = state.join("copies/callers/this.computer/station.git");
    fs::create_dir_all(&copy)?;
    copy.run(&["init", "-q", "--bare", "-b", "master", "."]);
    let from = world.clone.display().to_string();
    copy.run(&[
        "fetch",
        "-q",
        &from,
        "main:refs/heads/main",
        "apart:refs/requests/1",
    ]);
    fs::write(
        world.clone.join("src/main.rs"),
        MAIN.replace("kept", "held"),
    )?;
    let newer = world.clone.commit_all("another");
    let elsewhere = world.folder.path();
    // `gh` is started from the company's checkout.
    elsewhere.join("company").init("main");
    let tools = elsewhere.join("tools");
    fs::create_dir(&tools)?;
    let (short, branch) = (&newer[..9], "0".repeat(8));
    tools.join("gh").stand_in(&format!(
        "#!/bin/sh\ncase \"$*\" in\n*/compare/{short}...{short}*|*/compare/{branch}...{branch}*|*/compare/to/come...to/come*) \
         echo '{{\"merge_base_commit\":{{\"sha\":\"{newer}\"}}}}' ;;\n\
         *) echo 'gh: Not Found (HTTP 404)' >&2; exit 1 ;;\nesac\n"
    ))?;
    let path = env::var_os("PATH").unwrap_or_default();
    let path = env::join_paths(iter::once(tools).chain(env::split_paths(&path)))?;
    let ran = |folder: &Path, commit: &str, args: &[&str]| -> Outcome<Done> {
        let at = format!("this.computer/station@{commit}");
        let mut command = world.command(&[&["code", "--at", &at], args].concat());
        Done::of(command.env("PATH", &path).current_dir(folder).output()?)
    };

    for folder in [elsewhere, &copy, &world.clone] {
        for (commit, line) in [(&*head, "kept"), (apart, "kept"), (&newer, "held")] {
            let stop = ran(folder, commit, &["stop"])?;
            let line = format!("     7      let {line} = Kept;\n");
            assert!(stop.stdout.contains(&line), "{commit}: {stop}");
        }
    }
    let by_place = ran(
        elsewhere,
        &head,
        &["--in", "src", "src/main.rs:7", "let kept"],
    )?;
    assert!(by_place.stdout.contains(STOP), "{by_place}");
    let both = ran(elsewhere, &head, &["src/one.rs", "src/two.rs"])?;
    let again =
        format!("`co code --at this.computer/station@{head} src/two.rs:1-3` prints all");
    assert!(both.stdout.contains(&again), "{again}: {both}");
    let history = ran(elsewhere, &head, &["--history", "src/one.rs"])?;
    let git = format!("`git -C {} show -s {}`", copy.display(), &head[..7]);
    assert!(history.stdout.contains(&git), "{git}: {history}");
    let short = ran(elsewhere, &head[..9], &["stop"])?;
    assert!(short.stdout.contains(STOP), "{short}");
    let whole = format!("The code of {head}");
    assert!(short.stdout.starts_with(&whole), "{whole}: {short}");
    for call in ["the first", "the next"] {
        let short = ran(elsewhere, &newer[..9], &["stop"])?;
        assert!(short.stdout.contains("let held = Kept;"), "{call}: {short}");
        let whole = format!("The code of {newer}");
        assert!(short.stdout.starts_with(&whole), "{call}: {short}");
    }
    let tip = ran(elsewhere, "to/come", &["stop"])?;
    assert!(tip.stdout.contains("let held = Kept;"), "{tip}");
    assert!(
        tip.stdout.starts_with(&format!("The code of {newer}")),
        "{tip}"
    );
    for newest in ["HEAD", "main"] {
        let tip = ran(elsewhere, newest, &["stop"])?;
        let whole = format!("The code of {newer}");
        assert!(tip.stdout.starts_with(&whole), "{newest}: {tip}");
    }
    for (commit, why) in [
        ("no-such", "GitHub names no branch or tag `no-such`"),
        ("main~1", "is in no clone of a repository"),
        (&*"0".repeat(40), "it was not fetched"),
        (&"0".repeat(9), "GitHub names none: "),
        (&branch, "GitHub names none: it means "),
    ] {
        let refused = ran(elsewhere, commit, &["stop"])?;
        assert_eq!(refused.code, Some(1), "{refused}");
        assert!(refused.stderr.contains(why), "{why}: {refused}");
    }
    Ok(())
}

/// Breaks: refuse a commit that no index stands at or before, as few are kept; print each function that holds a common text;
/// leave out a line or the rest of a block without the command that prints it; or go past what a session shows.
#[test]
fn what_many_functions_hold_stays_within_one_output() -> Outcome {
    let world = World::new()?;
    let before = world.code(&["--at", "HEAD", "stop"])?;
    assert!(before.stdout.contains(STOP), "{before}");
    let name = |nth: usize| format!("one_of_many_functions_with_a_long_name_{nth}");
    let one = |nth| format!("fn {}() {{\n    // {}\n}}\n", name(nth), "x".repeat(300));
    let first = world.head.clone();
    fs::write(
        world.clone.join("src/main.rs"),
        (0..300).map(one).collect::<String>(),
    )?;
    let head = world.clone.commit_all("many functions");
    let names: Vec<String> = (0..300).map(name).collect();
    let items: Vec<Of<'_>> = (0..)
        .zip(&names)
        .map(|(nth, name)| {
            let line = nth * 3 + 1;
            Of(
                name,
                "src/main.rs",
                [line, line, line + 2],
                false,
                false,
                &[],
            )
        })
        .collect();
    let world = World { head, ..world };
    let id = StoreId::of(&world.folder.path().join("tasks"))?;
    let state = Home::at(world.folder.path()).state_dir(&id);
    fs::remove_dir_all(state.join("indexes"))?;
    world.keeps(&items)?;

    let old = world.code(&["--at", &first, "src/main.rs:6-8"])?;
    assert!(old.stdout.contains(STOP), "{old}");
    let text = world.code(&["// xxx"])?.stdout;
    assert!(text.len() <= 30_000, "{} bytes", text.len());
    let first = format!(
        "\nsrc/main.rs:2:     // {}  (in `{}`)\n",
        "x".repeat(233),
        name(0)
    );
    assert!(text.contains(&first), "{text}");
    let lines = text.matches("\nsrc/main.rs:").count();
    let whole = text.matches("\n#### `one_of_many").count();
    assert!((10..60).contains(&whole), "{whole}: {text}");
    assert!(
        text.contains("Not each function of these places stands here"),
        "{text}"
    );
    let more = format!(
        "- {} more lines, files with such: 1. `co code src/main.rs:{}-899` goes on",
        300 - lines,
        lines * 3 + 2
    );
    assert!(text.contains(&more), "{more}: {text}");
    let lines = world.code(&["src/main.rs:1-900"])?.stdout;
    assert!(lines.len() <= 30_000, "{} bytes", lines.len());
    let last = lines.matches("    // xxx").count() * 3;
    let rest = lines.split_once("carries no more in one call. `co code src/main.rs:");
    let (_, rest) = rest.ok_or("no command for the rest")?;
    let (from, _) = rest.split_once("-900` prints all").ok_or("no end")?;
    let from: usize = from.parse()?;
    assert!((last..=last + 3).contains(&from), "{from}: {lines}");
    Ok(())
}

/// Breaks: let an answer of code alone, or one with its callers, take less than all that a session shows; or let the named things
/// share less than that, so that one of them is a list or a word on missing room.
#[test]
fn each_thing_that_is_named_comes_whole_beside_the_others() -> Outcome {
    const PARTS: u32 = 7;
    const LINES: u32 = 107;
    const SHORT: u32 = 367;
    let part = |nth: u32| {
        let body = (2..LINES)
            .map(|line| format!("    // part {nth}, line {line}, {}\n", "x".repeat(40)));
        format!("fn part_{nth}() {{\n{}}}\n", body.collect::<String>())
    };
    let world = World::with(&(0..PARTS).map(part).collect::<String>())?;
    let short =
        (2..SHORT).map(|line| format!("    // short, line {line}, {}\n", "y".repeat(40)));
    let short = format!("fn short() {{\n{}}}\n", short.collect::<String>());
    fs::write(world.clone.join("src/short.rs"), short)?;
    let head = world.clone.commit_all("a short file");
    let world = World { head, ..world };
    let names: Vec<String> = (0..PARTS).map(|nth| format!("part_{nth}")).collect();
    let parts = (0..).zip(&names).map(|(nth, name)| {
        let first = nth * LINES + 1;
        let lines = [first, first, first + LINES - 1];
        Of(name, "src/main.rs", lines, false, false, &[])
    });
    let short = Of("short", "src/short.rs", [1, 1, SHORT], false, false, &[]);
    world.keeps(&parts.chain([short]).collect::<Vec<_>>())?;

    // Two by name, two by a line of theirs, the others by their lines, and a file.
    let places: Vec<String> = (0..PARTS)
        .map(|nth| match (nth, nth * LINES + 1) {
            (0 | 1, _) => format!("part_{nth}"),
            (2 | 3, first) => format!("src/main.rs:{}", first + 9),
            (_, first) => format!("src/main.rs:{first}-{}", first + LINES - 1),
        })
        .chain(["src/short.rs".to_owned()])
        .collect();
    for around in [&[][..], &["--callers", "1"], &["--around"]] {
        let mut args = vec!["code"];
        args.extend(around);
        args.extend(places.iter().map(String::as_str));
        let mut command = world.command(&args);
        let told = Done::of(command.env("CO_OUTPUT_SHOWN", "128000").output()?)?;
        assert_eq!(told.code, Some(0), "{told}");
        for nth in 0..PARTS {
            let lines = told
                .stdout
                .matches(&format!("// part {nth}, line "))
                .count();
            assert_eq!(lines, 105, "part {nth} with {around:?}: {told}");
        }
        let lines = told.stdout.matches("// short, line ").count();
        assert_eq!(lines, 365, "the file with {around:?}: {told}");
        assert!(told.stdout.len() <= 128_000, "{} bytes", told.stdout.len());
    }
    Ok(())
}

/// Functions `one` to `many`, each of `lines` long lines, and their index.
fn of_long_ones(many: u32, lines: u32) -> Outcome<World> {
    let all = lines + 2;
    let body = |nth: u32| {
        let lines =
            (1..=lines).map(|line| format!("    // {nth}.{line}. {}\n", "x".repeat(80)));
        format!("fn long_{nth}() {{\n{}}}\n", lines.collect::<String>())
    };
    let world = World::with(&(0..many).map(body).collect::<String>())?;
    let names: Vec<String> = (0..many).map(|nth| format!("long_{nth}")).collect();
    let items = (0..).zip(&names).map(|(nth, name)| {
        let first = nth * all + 1;
        let lines = [first, first, first + all - 1];
        Of(name, "src/main.rs", lines, false, false, &[])
    });
    world.keeps(&items.collect::<Vec<_>>())?;
    Ok(world)
}

impl World {
    /// What the commands print that go on with each other, the first of which asks for `args`; each goes on with what the one before
    /// names.
    fn goes_on(&self, args: &[&str]) -> Outcome<Vec<String>> {
        let mut answers: Vec<String> = Vec::new();
        let mut words: Vec<String> = args.iter().map(|word| (*word).to_owned()).collect();
        while answers.len() < 9 {
            let mut command = self.command(&["code"]);
            let done = Done::of(
                command
                    .args(&words)
                    .env("CO_OUTPUT_SHOWN", "128000")
                    .output()?,
            )?;
            assert_eq!(done.code, Some(0), "{done}");
            assert!(done.stdout.len() <= 128_000, "{} bytes", done.stdout.len());
            let rest = done
                .stdout
                .split_once("carries no more in one call. `co code ");
            let rest = rest.and_then(|(_, rest)| rest.split_once('`'));
            assert!(!done.stdout.contains("No room is left"), "{done}");
            let next =
                rest.map(|(words, _)| words.split(' ').map(ToOwned::to_owned).collect());
            answers.push(done.stdout);
            match next {
                Some(next) => words = next,
                None => return Ok(answers),
            }
        }
        Err("it goes on without end".into())
    }
}

/// Breaks: cut one of several things; say nothing of those that one call can't hold, or name them one by one; bring one of them
/// twice; or lose what the call was asked with.
#[test]
fn things_past_one_call_come_whole_by_one_command() -> Outcome {
    let world = of_long_ones(7, 300)?;
    let names: Vec<String> = (0..7).map(|nth| format!("long_{nth}")).collect();
    let mut args: Vec<&str> = names.iter().map(String::as_str).collect();
    args.push("--whole");
    let answers = world.goes_on(&args)?;
    assert_eq!(answers.len(), 2, "{answers:?}");
    for nth in 0..7 {
        let in_each = answers
            .iter()
            .map(|answer| answer.matches(&format!("    // {nth}.")).count());
        let in_each: Vec<usize> = in_each.filter(|count| *count > 0).collect();
        assert_eq!(in_each, [300], "long_{nth}");
    }
    let first = &answers[0];
    assert!(first.contains(" --whole src/main.rs:"), "{first}");
    assert!(
        first.contains("still to come: `long_4`, `long_5`, `long_6`."),
        "{first}"
    );
    assert!(!first.contains("No room is left"), "{first}");
    Ok(())
}

/// Breaks: bring nothing of a function that no call holds; cut it within a line; or go on with the whole of it again, above all
/// where one line is left.
#[test]
fn one_thing_longer_than_a_call_comes_in_parts_of_whole_lines() -> Outcome {
    // At one of these lengths one line alone is left for the last call.
    for lines in (1_200..1_230).chain([2_600]) {
        let world = of_long_ones(1, lines)?;
        let answers = world.goes_on(&["long_0"])?;
        let all: String = answers.concat();
        for line in 1..=lines {
            let text = format!("    // 0.{line}. {}\n", "x".repeat(80));
            assert_eq!(all.matches(&text).count(), 1, "line {line} of {lines}");
        }
        let parts = if lines == 2_600 { 3..=3 } else { 1..=2 };
        assert!(
            parts.contains(&answers.len()),
            "{} for {lines}",
            answers.len()
        );
    }
    Ok(())
}

/// Breaks: stop at a line that no call holds, print more than a call shows of it, or keep silent on what is missing; or cut a
/// short function in two, whose first lines then come twice.
#[test]
fn a_cut_goes_past_a_long_line_and_parts_no_short_function() -> Outcome {
    let wide = format!("// {}\n", "é".repeat(100_000));
    let world = World::with(&format!("// before\n{wide}// behind\n"))?;
    let answers = world.goes_on(&["src/main.rs", "--whole"])?;
    let all = answers.concat();
    for line in [
        "     1  // before\n",
        "     2  // éé",
        "     3  // behind\n",
    ] {
        assert_eq!(all.matches(line).count(), 1, "{line}");
    }
    assert!(all.contains("The line goes on: "), "{}", all.len());

    let world = of_long_ones(60, 30)?;
    let answers = world.goes_on(&["src/main.rs:1-1920", "--whole"])?;
    assert_eq!(answers.len(), 2);
    for nth in 0..60 {
        let whole = answers.iter().filter(|answer| {
            answer.contains(&format!("fn long_{nth}() {{\n"))
                && answer.contains(&format!("    // {nth}.30. "))
        });
        assert_eq!(whole.count(), 1, "long_{nth}");
    }
    Ok(())
}

/// Break: let a list take the room of code that was asked for.
#[test]
fn code_goes_before_lists() -> Outcome {
    let world = of_long_ones(4, 300)?;
    let names: Vec<String> = (0..400)
        .map(|nth| format!("{}_{nth}", "listed".repeat(20)))
        .collect();
    let listed = (1..)
        .zip(&names)
        .map(|(line, name)| Of(name, "src/listed.rs", [line; 3], false, false, &[]));
    let long = ["long_0", "long_1", "long_2", "long_3"];
    let own = (0..).zip(long).map(|(nth, name)| {
        let first = nth * 302 + 1;
        Of(
            name,
            "src/main.rs",
            [first, first, first + 301],
            false,
            false,
            &[],
        )
    });
    world.keeps(&own.chain(listed).collect::<Vec<_>>())?;
    let args = [&["src/listed.rs"][..], &long].concat();
    let answers = world.goes_on(&args)?;
    assert_eq!(answers.len(), 1);
    assert!(answers[0].contains("src/listed.rs holds 400, the first "));
    Ok(())
}

/// Breaks: leave a caller that one call can't hold without its place in the command that goes on; or bring a function that had no
/// room without its callers.
#[test]
fn callers_past_one_call_come_by_the_same_command() -> Outcome {
    let world = of_long_ones(7, 300)?;
    let main = world.clone.join("src/main.rs");
    let text = fs::read_to_string(&main)?;
    fs::write(&main, text + "fn called() {}\n")?;
    let head = world.clone.commit_all("one that they call");
    let world = World { head, ..world };
    let names: Vec<String> = (0..7).map(|nth| format!("long_{nth}")).collect();
    let callers = (0..).zip(&names).map(|(nth, name)| {
        let first = nth * 302 + 1;
        Of(
            name,
            "src/main.rs",
            [first, first, first + 301],
            false,
            false,
            &[],
        )
    });
    let calls: Vec<(u32, u32, &str)> =
        (0..7).map(|by| (by, by * 302 + 2, "Named")).collect();
    let line = 7 * 302 + 1;
    let called = Of("called", "src/main.rs", [line; 3], false, false, &calls);
    world.keeps(&callers.chain([called]).collect::<Vec<_>>())?;
    let answers = world.goes_on(&["--callers", "1", "called"])?;
    assert_eq!(answers.len(), 2);
    for nth in 0..7 {
        let lines = answers.concat().matches(&format!("    // {nth}.")).count();
        assert_eq!(lines, 300, "long_{nth}");
    }

    // The last one named has no room, and comes with its caller.
    let world = of_long_ones(6, 300)?;
    let names: Vec<String> = (0..6).map(|nth| format!("long_{nth}")).collect();
    let items = (0..).zip(&names).map(|(nth, name)| {
        let first = nth * 302 + 1;
        let calls: &[(u32, u32, &str)] = if nth == 4 {
            &[(5, 1_511, "Named")]
        } else {
            &[]
        };
        Of(
            name,
            "src/main.rs",
            [first, first, first + 301],
            false,
            false,
            calls,
        )
    });
    world.keeps(&items.collect::<Vec<_>>())?;
    let args = [
        &["--callers", "1"],
        &names[..5].iter().map(String::as_str).collect::<Vec<_>>()[..],
    ];
    let answers = world.goes_on(&args.concat())?;
    assert_eq!(answers.len(), 2);
    let last = &answers[1];
    for nth in [4, 5] {
        let lines = last.matches(&format!("    // {nth}.")).count();
        assert_eq!(lines, 300, "long_{nth}");
    }
    assert!(last.contains("### Who calls it: 1\n"), "{}", last.len());
    Ok(())
}

/// Breaks: keep silent on who calls a function that is cut, so that it seems to have no caller; or leave a caller out that was asked
/// for with its code.
#[test]
fn a_cut_function_still_tells_who_calls_it() -> Outcome {
    const LINES: u32 = 1_500;
    let world = of_long_ones(1, LINES)?;
    let main = world.clone.join("src/main.rs");
    let text = fs::read_to_string(&main)?;
    fs::write(&main, text + "fn calls() { long_0(); }\n")?;
    let head = world.clone.commit_all("its caller");
    let world = World { head, ..world };
    let last = LINES + 2;
    let calls = [(1, last + 1, "Named")];
    world.keeps(&[
        Of("long_0", "src/main.rs", [1, 1, last], false, false, &calls),
        Of("calls", "src/main.rs", [last + 1; 3], false, false, &[]),
    ])?;
    for args in [
        &["long_0"][..],
        &["--callers", "1", "long_0"],
        &["--around", "long_0"],
    ] {
        let answers = world.goes_on(args)?;
        assert_eq!(answers.len(), 2, "{args:?}");
        let first = &answers[0];
        assert!(first.contains("Who calls it"), "{args:?}: {}", first.len());
        assert!(first.contains("- `calls` "), "{args:?}: {}", first.len());
        let all = answers.concat();
        for line in 1..=LINES {
            let text = format!("    // 0.{line}. {}\n", "x".repeat(80));
            assert_eq!(all.matches(&text).count(), 1, "line {line} with {args:?}");
        }
        let code = format!("  {}  fn calls() {{ long_0(); }}\n", last + 1);
        assert_eq!(all.contains(&code), args.len() > 1, "{args:?}");
    }
    Ok(())
}

/// Break: cut a function that the next call holds whole, since a history takes the room in this one.
#[test]
fn a_function_beside_a_history_is_not_cut() -> Outcome {
    let world = of_long_ones(1, 250)?;
    let main = world.clone.join("src/main.rs");
    for nth in 0..20 {
        let text = fs::read_to_string(&main)?;
        fs::write(&main, format!("{text}// {nth}\n"))?;
        world
            .clone
            .commit_all(&format!("change {nth}, {}", "why ".repeat(150)));
    }
    let first = world.code(&["--history", "src/main.rs", "long_0"])?.stdout;
    assert!(!first.contains("    // 0.1. "), "{first}");
    let rest = first.split_once("in one call. `co code ");
    let rest = rest.and_then(|(_, rest)| rest.split_once('`'));
    let (place, _) = rest.ok_or("no command for the rest")?;
    let next = world.code(&[place])?.stdout;
    assert_eq!(next.matches("    // 0.").count(), 250, "{next}");
    Ok(())
}

/// Breaks: bring a part of a long constant that was asked for by its name, or other lines of it than those asked for, where it comes
/// with the next call; or pass over the second of two places in one.
#[test]
fn a_constant_comes_with_the_next_call_as_it_was_asked_for() -> Outcome {
    let scripts = Scripts::open()?;
    let world = &scripts.0;
    let long = (1..=1_300).map(|line| format!("// {line}. {}\n", "x".repeat(80)));
    fs::write(world.clone.join("notes.txt"), long.collect::<String>())?;
    world.clone.commit_all("long notes");
    let long = "notes.txt:1-1300";
    let whole = world.goes_on(&[long, "TABLE"])?;
    let (_, behind) = whole.split_first().ok_or("no answer")?;
    let behind = behind.concat();
    for line in 1..=202 {
        let number = format!("{line:>6}  ");
        assert_eq!(behind.matches(&number).count(), 1, "line {line}: {behind}");
    }
    let near = world.goes_on(&[long, "src/table.rs:150"])?;
    assert!(near.len() > 1);
    assert!(near[1..].concat().contains("   150  "), "{}", near[1]);
    let two = scripts.told(&["src/table.rs:20", "src/table.rs:150"])?;
    for line in ["    20  ", "   150  "] {
        assert!(two.contains(line), "{line}: {two}");
    }
    Ok(())
}

/// Break: let the places of very many files take the room of their lines, so that nothing comes and each call loses some.
#[test]
fn very_many_files_come_by_the_commands_that_go_on() -> Outcome {
    let world = World::new()?;
    let files: Vec<String> = (0..900).map(|nth| format!("src/f{nth}.txt")).collect();
    for file in &files {
        fs::write(world.clone.join(file), format!("{file} 1\n{file} 2\n"))?;
    }
    world.clone.commit_all("many files");
    let mut words = files.clone();
    let mut all = String::new();
    for _ in 0..20 {
        let asked: Vec<&str> = words.iter().map(String::as_str).collect();
        let told = world.code(&asked)?.stdout;
        assert!(told.len() <= 30_000, "{} bytes", told.len());
        let rest = told.split_once("in one call. `co code ");
        let rest = rest.and_then(|(_, rest)| rest.split_once('`'));
        words = rest.map_or(Vec::new(), |(words, _)| {
            words.split(' ').map(ToOwned::to_owned).collect()
        });
        all += &told;
        if words.is_empty() {
            break;
        }
    }
    assert!(words.is_empty(), "{} are still to come", words.len());
    for file in &files {
        for line in 1..=2 {
            let text = format!("     {line}  {file} {line}\n");
            assert_eq!(all.matches(&text).count(), 1, "{text}");
        }
    }
    Ok(())
}

/// Break: name the rest of a file so that it means another one in the folder where the command is typed.
#[test]
fn what_goes_on_is_of_the_same_file_in_a_folder_below() -> Outcome {
    let world = World::new()?;
    let lines = |of: &str| {
        (1..=900)
            .map(|line| format!("{of} {line} {}\n", "x".repeat(60)))
            .collect::<String>()
    };
    fs::write(world.clone.join("notes.txt"), lines("top"))?;
    fs::write(world.clone.join("src/notes.txt"), lines("below"))?;
    world.clone.commit_all("two notes");
    let mut command = world.command(&["code", "../notes.txt:1-900"]);
    let first = Done::of(command.current_dir(world.clone.join("src")).output()?)?.stdout;
    let rest = first.split_once("in one call. `cd ");
    let rest = rest.and_then(|(_, rest)| rest.split_once('`'));
    let (folder, place) = rest
        .and_then(|(rest, _)| rest.split_once(" && co code "))
        .ok_or("no command from the top")?;
    let mut command = world.command(&["code", place]);
    let next = Done::of(command.current_dir(folder).output()?)?.stdout;
    assert!(next.contains("  top "), "{next}");
    assert!(!next.contains("  below "), "{next}");
    Ok(())
}

/// Break: take room from a list for code that the conversation holds, which is only named.
#[test]
fn code_that_stands_above_takes_no_room_from_a_list() -> Outcome {
    let world = of_long_ones(1, 200)?;
    let names: Vec<String> = (0..200)
        .map(|nth| format!("{}_{nth}", "listed".repeat(8)))
        .collect();
    let listed = (1..)
        .zip(&names)
        .map(|(line, name)| Of(name, "src/listed.rs", [line; 3], false, false, &[]));
    let long = Of("long_0", "src/main.rs", [1, 1, 202], false, false, &[]);
    world.keeps(&[long].into_iter().chain(listed).collect::<Vec<_>>())?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    asks.reads(&["long_0"])?;
    let again = asks.reads(&["long_0", "src/listed.rs"])?;
    assert!(again.contains("still the same"), "{again}");
    assert!(again.contains(&names[150]), "{again}");
    Ok(())
}

/// Break: ask git for the files of a text one by one.
#[test]
fn the_files_of_a_text_are_read_at_once() -> Outcome {
    let world = World::new()?;
    for nth in 0..20 {
        let text = format!("one of many = {nth}\n");
        fs::write(world.clone.join(format!("{nth}.rs")), text)?;
    }
    world.clone.commit_all("many files");
    let bin = world.folder.path().join("bin");
    let asked = world.folder.path().join("asked");
    fs::create_dir(&bin)?;
    bin.join("git").script(&format!(
        "#!/bin/sh\nPATH=${{PATH#*:}}\necho \"$*\" >> '{}'\nexec git \"$@\"\n",
        asked.display()
    ))?;
    let path = env::var_os("PATH").ok_or("no PATH")?;
    let path = env::join_paths([bin].into_iter().chain(env::split_paths(&path)))?;
    let mut command = world.command(&["code", "--at", "HEAD", "one of many"]);
    let many = Done::of(command.env("PATH", path).output()?)?;
    assert!(many.stdout.contains("20 lines hold that text"), "{many}");
    let asked = fs::read_to_string(asked)?;
    // The first asks for a file of that name.
    assert_eq!(asked.matches("cat-file --batch").count(), 2, "{asked}");
    Ok(())
}

/// A clone with two functions named `state`, in files that a path, the end of one, a folder and a pattern hold.
fn of_places() -> Outcome<World> {
    let world = World::with("fn state() {\n    let one = 1;\n}\n")?;
    fs::create_dir_all(world.clone.join("parts/duty/src"))?;
    let duty = "fn state() {\n    let two = 2;\n}\n\nfn asks() { state(); }\n";
    fs::write(world.clone.join("parts/duty/src/duty.rs"), duty)?;
    fs::write(world.clone.join("parts/duty/set.toml"), "two = 2\n")?;
    let head = world.clone.commit_all("a duty");
    let world = World { head, ..world };
    const DUTY: &str = "parts/duty/src/duty.rs";
    let calls = [(2, 5, "Named")];
    world.keeps(&[
        Of("state", "src/main.rs", [1, 1, 3], false, false, &[]),
        Of("state", DUTY, [1, 1, 3], false, false, &calls),
        Of("asks", DUTY, [5, 5, 5], false, false, &[]),
    ])?;
    Ok(world)
}

/// Breaks: read a place otherwise for a name than for a text; print what lies outside of it, or list what stands once in it; or
/// take one that holds no file for an empty one.
#[test]
fn a_name_and_a_text_are_looked_for_in_one_place_alone() -> Outcome {
    let world = of_places()?;
    for place in [
        "parts/duty/src/duty.rs",
        "duty.rs",
        "parts/duty/src",
        "duty/src/",
        "./parts",
        "parts/*/src",
        "duty/*/*.rs",
    ] {
        let name = world.code(&["--in", place, "state"])?;
        assert!(name.stdout.contains("let two = 2;"), "{place}: {name}");
        assert!(!name.stdout.contains("let one"), "{place}: {name}");
        let caller = "- `asks` parts/duty/src/duty.rs:5: fn asks() { state(); }\n";
        assert!(name.stdout.contains(caller), "{place}: {name}");
        let text = world.code(&["--in", place, "let "])?;
        assert!(text.stdout.contains("One line in `"), "{place}: {text}");
        assert!(text.stdout.contains("let two = 2;"), "{place}: {text}");
    }
    let two = world.code(&["--in", "duty.rs", "--in", "src/main.rs", "state"])?;
    for told in ["let one = 1;", "let two = 2;"] {
        assert!(two.stdout.contains(told), "{two}");
    }
    let settings = world.code(&["--in", "set.toml", "two ="])?;
    assert!(settings.stdout.contains("two = 2\n"), "{settings}");
    let none = world.code(&["--in", "nowhere", "state"])?;
    assert_eq!(none.code, Some(1), "{none}");
    assert!(
        none.stderr.contains("`--in nowhere` holds no file"),
        "{none}"
    );
    let file = world.code(&["--in", "duty.rs", "src/main.rs"])?;
    assert!(file.stdout.contains("     2      let one = 1;\n"), "{file}");
    for place in [
        "src/main.rs:1-2",
        "src/main.rs:2",
        "main.rs:1",
        "parts/duty/set.toml",
    ] {
        let outside = world.code(&["--in", "duty.rs", place, "let "])?;
        assert_eq!(outside.code, Some(0), "{outside}");
        let told = match place.ends_with("toml") {
            true => "     1  two = 2\n",
            false => "     2      let one = 1;\n",
        };
        assert!(outside.stdout.contains(told), "{place}: {outside}");
        assert!(
            !outside.stdout.contains("main.rs:2: "),
            "{place}: {outside}"
        );
    }
    Ok(())
}

/// Break: say that the index holds no such name where it stands in another place.
#[test]
fn a_name_that_stands_elsewhere_is_told_with_its_command() -> Outcome {
    let elsewhere = of_places()?.code(&["--in", "src/main.rs", "asks"])?;
    assert_eq!(elsewhere.code, Some(1), "{elsewhere}");
    let told =
        "None has the name `asks` in `src/main.rs`, and 1 elsewhere: `co code asks`.";
    assert!(elsewhere.stdout.contains(told), "{elsewhere}");
    Ok(())
}

/// Breaks: search a file in a place that git does not track, where a secret may stand; pass over new code there; or read the
/// folder's files where a commit's are asked for.
#[test]
fn a_place_holds_the_files_of_what_is_read() -> Outcome {
    let world = of_places()?;
    let parts = world.clone.join("parts/duty");
    fs::write(parts.join("token.txt"), "two = hidden\n")?;
    fs::write(parts.join("src/new.rs"), "fn fresh() { let two = 3; }\n")?;
    let folder = world.code(&["--in", "parts", "two ="])?;
    assert!(folder.stdout.contains("let two = 3;"), "{folder}");
    assert!(!folder.stdout.contains("hidden"), "{folder}");
    let secret = world.code(&["--in", "token.txt", "two ="])?;
    assert!(secret.stderr.contains("holds no file"), "{secret}");
    fs::remove_file(parts.join("src/duty.rs"))?;
    let at = world.code(&["--at", "HEAD", "--in", "duty.rs", "state"])?;
    assert!(at.stdout.contains("let two = 2;"), "{at}");
    let later = world.code(&["--at", "HEAD", "--in", "new.rs", "fresh"])?;
    assert!(later.stderr.contains("holds no file"), "{later}");
    Ok(())
}

/// Break: name a list by its word alone, and what the same word means in another place is told as gone.
#[test]
fn a_list_of_one_place_is_not_that_of_another() -> Outcome {
    let long = |nth: usize| format!("fn state() {{ // {nth}{}\n}}\n", "x".repeat(5_000));
    let world = World::with(&(0..2).map(long).collect::<String>())?;
    fs::write(
        world.clone.join("src/two.rs"),
        (2..4).map(long).collect::<String>(),
    )?;
    let head = world.clone.commit_all("four of a name");
    let world = World { head, ..world };
    let of = |file, line| Of("state", file, [line, line, line + 1], false, false, &[]);
    world.keeps(&[
        of("src/main.rs", 1),
        of("src/main.rs", 3),
        of("src/two.rs", 1),
        of("src/two.rs", 3),
    ])?;
    let asks = Asks(&world);
    asks.goes_on("{}")?;
    let main = asks.reads(&["--in", "main.rs", "state"])?;
    assert!(
        main.contains("- `state` src/main.rs:3, function\n"),
        "{main}"
    );
    let two = asks.reads(&["--in", "two.rs", "state"])?;
    assert!(two.contains("- `state` src/two.rs:3, function\n"), "{two}");
    assert!(!two.contains("Gone since"), "{two}");
    Ok(())
}

/// Break: print what stands around a function to who asked for it alone, or keep silent on how it is asked for.
#[test]
fn a_function_stands_alone_with_the_places_that_call_it() -> Outcome {
    let stop = World::new()?.code(&["stop"])?.stdout;
    assert!(stop.contains(STOP), "{stop}");
    let caller = "### Who calls it: 1\n- `start` src/main.rs:3: stop();\n";
    assert!(stop.contains(caller), "{stop}");
    for around in ["struct Kept;", "it_starts", "step 2 up"] {
        assert!(!stop.contains(around), "{around}: {stop}");
    }
    assert!(stop.contains("`--around` adds the types"), "{stop}");
    Ok(())
}

/// Breaks: keep silent on the lines that hold a name and are no code, or tell a line of its code or of a call twice; put them
/// before the calls; take a longer word for the name first; or print a command for them that brings its callers again.
#[test]
fn a_name_tells_the_other_lines_that_hold_it() -> Outcome {
    let world = World::new()?;
    let notes = "stopped\nrun stop\n";
    fs::write(world.clone.join("notes.md"), notes)?;
    fs::write(world.clone.join("token.txt"), "stop = hidden\n")?;
    fs::write(world.clone.join("src/new.rs"), "// Before stop.\n")?;
    world.clone.run(&["add", "notes.md"]);
    let stop = world.code(&["stop"])?.stdout;
    let others = "\n### Other lines that hold `stop`: 3, files with such: 2. `co code --text -- stop` prints all that hold it.\n\
                  notes.md:2: run stop\nsrc/new.rs:1: // Before stop.\nnotes.md:1: stopped\n";
    assert!(stop.ends_with(others), "{stop}");
    assert!(stop.contains(STOP), "{stop}");
    assert!(
        stop.contains("- `start` src/main.rs:3: stop();\n"),
        "{stop}"
    );
    let whole = world.code(&["--callers", "1", "stop"])?.stdout;
    assert!(whole.ends_with(others), "{whole}");

    let text = world.code(&["--text", "--", "stop"])?;
    assert_eq!(text.code, Some(0), "{text}");
    for told in [
        "`stop` is looked for as a text. 5 lines hold that text:\n",
        "\nnotes.md:1: stopped\n",
        "\nsrc/main.rs:3:     stop();  (in `start`)\n",
        "\nsrc/main.rs:6: fn stop() {  (in `stop`)\n",
    ] {
        assert!(text.stdout.contains(told), "{told}: {text}");
    }
    assert!(!text.stdout.contains("Who calls it"), "{text}");
    assert!(!text.stdout.contains("hidden"), "{text}");

    let none = world.code(&["--in", "src/main.rs", "stop"])?.stdout;
    let told = "\nNo other line in `src/main.rs` holds `stop`.\n";
    assert!(none.ends_with(told), "{none}");
    let placed = world.code(&["--in", "notes.md", "--in", "src", "stop"])?;
    let command = "`co code --text --in notes.md --in src -- stop` prints all";
    assert!(placed.stdout.contains(command), "{placed}");
    let line = world.code(&["src/main.rs:6"])?.stdout;
    assert!(!line.contains("ther line"), "{line}");
    Ok(())
}

/// Breaks: tell a definition or a call that has its line already once more; or keep silent on the calls of a name of several
/// places.
#[test]
fn a_name_of_several_places_tells_its_other_lines() -> Outcome {
    let told = of_places()?.code(&["state"])?.stdout;
    let caller = "### Who calls it: 1\n- `asks` parts/duty/src/duty.rs:5: fn asks() { state(); }\n";
    assert_eq!(told.matches(caller).count(), 1, "{told}");
    assert!(told.ends_with("\nNo other line holds `state`.\n"), "{told}");
    Ok(())
}

/// Breaks: let the other lines of a name take more than their share, or go uncounted; lose the switch in the command that goes on
/// with them; or fail for a name on more lines than may be held.
#[test]
fn the_other_lines_of_a_name_have_a_share_of_the_room() -> Outcome {
    let world = World::new()?;
    let many = format!("stop {}\n", "x".repeat(200)).repeat(300);
    for file in ["one.md", "two.md"] {
        fs::write(world.clone.join(file), &many)?;
    }
    world.clone.run(&["add", "one.md", "two.md"]);
    let told = world.code(&["stop"])?.stdout;
    let (before, others) = told.split_once("\n### Other lines").ok_or("none")?;
    assert!(before.contains(STOP), "{told}");
    assert!(
        others.contains("`stop`: 600, files with such: 2."),
        "{told}"
    );
    let lines = others.matches("\none.md:").count();
    assert!((10..20).contains(&lines), "{lines}: {told}");
    assert!(
        others.ends_with(&format!("- {} more\n", 600 - lines)),
        "{told}"
    );
    let short = format!("stop {}\n", "x".repeat(200)).repeat(36);
    fs::write(world.clone.join("one.md"), short)?;
    let text = world.code(&["--text", "stop"])?.stdout;
    let rest = "- 300 more lines, files with such: 1. `co code --text --in two.md -- stop` goes on";
    assert!(text.contains(rest), "{text}");

    let line = format!("// stop {}\n", "x".repeat(992));
    fs::write(world.clone.join("large.rs"), line.repeat(70_000))?;
    let large = world.code(&["stop"])?;
    assert_eq!(large.code, Some(0), "{large}");
    assert!(large.stdout.contains(STOP), "{large}");
    let why = "Which other lines hold `stop` is not told: the lines that hold these words take more than 64 MB";
    assert!(large.stdout.contains(why), "{large}");
    Ok(())
}

/// The clone lacks the text of one file, as one that was made without the old texts does. Breaks: end the call there, though the
/// code of the name is found; or count the lines of the other files as if they were all.
#[test]
fn a_name_is_told_where_git_lacks_the_text_of_a_file() -> Outcome {
    let world = World::new()?;
    fs::write(world.clone.join("notes.md"), "run stop\n")?;
    fs::write(world.clone.join("more.md"), "stop it\n")?;
    let head = world.clone.commit_all("notes");
    let text = world.clone.run(&["rev-parse", &format!("{head}:notes.md")]);
    let (folder, file) = text.split_at_checked(2).ok_or("an id")?;
    fs::remove_file(world.clone.join(".git/objects").join(folder).join(file))?;
    let world = World { head, ..world };
    let calls = [(0, 3, "Named")];
    world.keeps(&[
        Of("start", "src/main.rs", [1, 2, 4], false, false, &[]),
        Of("stop", "src/main.rs", [6, 6, 8], false, false, &calls),
    ])?;
    let stop = world.code(&["--at", "HEAD", "stop"])?;
    assert_eq!(stop.code, Some(0), "{stop}");
    assert!(stop.stdout.contains(STOP), "{stop}");
    let caller = "- `start` src/main.rs:3: stop();\n";
    assert!(stop.stdout.contains(caller), "{stop}");
    let told = "\nWhich other lines hold `stop` is not told: error: ";
    assert!(stop.stdout.contains(told), "{stop}");
    assert!(!stop.stdout.contains("ther lines that hold"), "{stop}");
    Ok(())
}

/// Break: let the many that implement a function of a trait take the room of who calls it.
#[test]
fn a_function_of_many_implementers_is_told_with_its_callers() -> Outcome {
    let long = "x".repeat(60);
    let one = |nth: usize| format!("fn runs() {{}} // {nth} {long}\n");
    let main = "fn runs();\nfn calls() { runs(); }\n".to_owned()
        + &(0..150).map(one).collect::<String>();
    let world = World::with(&main)?;
    let names: Vec<String> = (0..150).map(|nth| format!("One{nth}::runs")).collect();
    let calls = [(1, 2, "Named")];
    let by_trait = [(0, 1, "Trait")];
    let first = [
        Of("Runs::runs", "src/main.rs", [1, 1, 1], false, false, &calls),
        Of("calls", "src/main.rs", [2, 2, 2], false, false, &[]),
    ];
    let others = (3..)
        .zip(&names)
        .map(|(line, name)| Of(name, "src/main.rs", [line; 3], false, false, &by_trait));
    world.keeps(&first.into_iter().chain(others).collect::<Vec<_>>())?;
    let told = world.code(&["src/main.rs:1"])?.stdout;
    assert!(told.contains("### What implements it: 150\n"), "{told}");
    let caller = "### Who calls it: 1\n- `calls` src/main.rs:2: fn calls() { runs(); }\n";
    assert!(told.contains(caller), "{told}");
    assert!(!told.contains("Further up"), "{told}");
    let named = told.matches("\n- `One").count();
    let rest = format!(
        "`co code src/main.rs:{}-152` prints those of one file.",
        named + 3
    );
    assert!(told.contains(&rest), "{rest}: {told}");
    Ok(())
}

/// Break: name for the uses of a type that have no room a command that prints the type and the same ones again.
#[test]
fn the_uses_of_a_type_past_the_room_are_named_by_their_lines() -> Outcome {
    let long = "x".repeat(60);
    let one = |nth: usize| format!("fn uses{nth}(_: Kept) {{}} // {long}\n");
    let main = "struct Kept;\n".to_owned() + &(0..100).map(one).collect::<String>();
    let world = World::with(&main)?;
    let names: Vec<String> = (0..100).map(|nth| format!("uses{nth}")).collect();
    let calls: Vec<(u32, u32, &str)> = (1..=100).map(|by| (by, by + 1, "Type")).collect();
    let kept = Of("Kept", "src/main.rs", [1, 1, 1], true, false, &calls);
    let users = (2..)
        .zip(&names)
        .map(|(line, name)| Of(name, "src/main.rs", [line; 3], false, false, &[]));
    world.keeps(&[kept].into_iter().chain(users).collect::<Vec<_>>())?;
    let told = world.code(&["Kept"])?.stdout;
    let named = told.matches("\n- `uses").count();
    let rest = format!("src/main.rs:{}-101", named + 2);
    assert!(
        told.contains(&format!("`co code {rest}` prints those")),
        "{told}"
    );
    let others = world.code(&[&rest])?.stdout;
    assert_eq!(others.matches("(_: Kept)").count(), 100 - named, "{others}");
    Ok(())
}

/// Breaks: read a whole path from the folder that it is typed in, and another folder of that name is meant; or pass over the
/// folder where a part of a path is typed in it.
#[test]
fn a_place_is_the_same_wherever_its_whole_path_is_typed() -> Outcome {
    let world = of_places()?;
    fs::create_dir_all(world.clone.join("parts/src"))?;
    fs::write(
        world.clone.join("parts/src/near.rs"),
        "fn near() { let near = 3; }\n",
    )?;
    let top = world.clone.canonicalize()?;
    let ask = |place: &str| {
        let mut command = world.command(&["code", "--in", place, "let "]);
        Done::of(command.current_dir(top.join("parts")).output()?)
    };
    let whole = ask(top.join("src").to_str().ok_or("a path of letters")?)?;
    assert!(whole.stdout.contains("let one = 1;"), "{whole}");
    assert!(!whole.stdout.contains("let near"), "{whole}");
    let all = ask(top.to_str().ok_or("a path of letters")?)?;
    for told in ["let one = 1;", "let two = 2;", "let near = 3;"] {
        assert!(all.stdout.contains(told), "{told}: {all}");
    }
    let near = ask("src")?;
    assert!(near.stdout.contains("let near = 3;"), "{near}");
    assert!(!near.stdout.contains("let one"), "{near}");
    Ok(())
}

/// Breaks: read a path into another clone in the one where it is typed; say that it stands in this folder; name a command that
/// reads the clone here; read one of two clones and keep silent of the other; or take a
/// clone within the folder for a part of it.
#[test]
fn a_path_into_another_clone_is_read_there() -> Outcome {
    let world = World::new()?;
    let office = world.folder.path().join("office");
    fs::create_dir_all(office.join("desk"))?;
    office.init("main");
    fs::write(office.join("desk/lamp.txt"), "on\n")?;
    office.commit_all("an office");
    let ask = |args: &[&str]| {
        let mut command = world.command(&[&["code"], args].concat());
        Done::of(command.current_dir(&office).output()?)
    };
    let station = world.clone.canonicalize()?;
    let main = station.join("src/main.rs");
    let main = main.to_str().ok_or("a path of letters")?;
    let stands = format!("The code as it stands in {}", station.display());
    for place in [&format!("{main}:7"), "../station/src/main.rs:7"] {
        let told = ask(&[place])?;
        assert_eq!(told.code, Some(0), "{told}");
        assert!(told.stdout.contains(STOP), "{place}: {told}");
        let clean = format!("The code of {} in {},", &world.head[..7], station.display());
        assert!(told.stdout.starts_with(&clean), "{clean}: {told}");
    }
    fs::write(world.clone.join("src/main.rs"), format!("{MAIN}// more\n"))?;
    let changed = ask(&["--in", main, "let kept"])?;
    assert!(changed.stdout.starts_with(&stands), "{changed}");
    assert!(changed.stdout.contains(STOP), "{changed}");
    let folder = ask(&["../station/src/"])?;
    assert!(folder.stdout.contains("src/ holds 1 files"), "{folder}");
    let elsewhere = ask(&["--in", "../station/tests", "stop"])?;
    let command = format!("`cd {} && co code stop`", station.display());
    assert!(elsewhere.stdout.contains(&command), "{elsewhere}");
    let history = ask(&["--history", main])?;
    assert!(history.stdout.contains("a station"), "{history}");
    let named = format!("in {}", station.display());
    let first = history.stdout.lines().next().unwrap_or_default();
    assert!(first.contains(&named), "{history}");
    let pattern = ask(&["--in", "../station/src/*.rs", "let kept"])?;
    assert!(pattern.stdout.contains(STOP), "{pattern}");
    fs::remove_file(world.clone.join("tests/all.rs"))?;
    let gone = ask(&["--history", "../station/tests/all.rs"])?;
    assert!(gone.stdout.contains("a station"), "{gone}");
    let text = ask(&["--text", "--history", main])?;
    assert!(!text.stdout.contains(&named), "{text}");

    let both = ask(&[main, "desk/lamp.txt"])?;
    assert_ne!(both.code, Some(0), "{both}");
    for told in [
        format!("`{main}` in {}", station.display()),
        format!("`desk/lamp.txt` in {}", office.canonicalize()?.display()),
    ] {
        assert!(both.stderr.contains(&told), "{told}: {both}");
    }
    let annex = office.join("annex");
    fs::create_dir(&annex)?;
    annex.init("main");
    fs::write(annex.join("door.txt"), "open\n")?;
    annex.commit_all("an annex");
    let door = annex.join("door.txt");
    let within = ask(&[door.to_str().ok_or("a path of letters")?])?;
    assert!(within.stdout.contains("     1  open\n"), "{within}");
    fs::write(office.join("README.md"), "here\n")?;
    for args in [[main, "README.md"], [main, "--in=desk"], [main, "desk/"]] {
        let both = ask(&args)?;
        assert!(both.stderr.contains("one call reads one clone"), "{both}");
    }
    let own = ask(&["desk/lamp.txt"])?;
    assert!(own.stdout.contains("     1  on\n"), "{own}");
    Ok(())
}

/// Break: take git's word on a folder that it may not open for a search that failed.
#[test]
fn a_text_is_looked_for_beside_a_folder_that_does_not_open() -> Outcome {
    let world = World::new()?;
    let shut = world.clone.join("shut");
    fs::create_dir(&shut)?;
    fs::set_permissions(&shut, Permissions::from_mode(0o000))?;
    let told = [&["no such text"][..], &["stop"]].map(|args| world.code(args));
    fs::set_permissions(&shut, Permissions::from_mode(0o755))?;
    for told in told {
        let told = told?;
        assert!(!told.stdout.contains("not told"), "{told}");
    }
    Ok(())
}

/// Breaks: print what git does not track from a folder that has the name of a file now; or pass over a file that git tracks
/// and is told to ignore.
#[test]
fn a_text_in_a_place_is_read_from_its_own_files() -> Outcome {
    let world = of_places()?;
    fs::write(world.clone.join("conf"), "key = 1\n")?;
    fs::write(world.clone.join(".gitignore"), "kept.toml\n")?;
    fs::write(world.clone.join("kept.toml"), "key = 2\n")?;
    world.clone.run(&["add", "-f", "conf", "kept.toml"]);
    let kept = world.code(&["--in", "kept.toml", "key ="])?;
    assert!(kept.stdout.contains("key = 2\n"), "{kept}");
    fs::remove_file(world.clone.join("conf"))?;
    fs::create_dir(world.clone.join("conf"))?;
    fs::write(world.clone.join("conf/secret.env"), "key = hidden\n")?;
    let secret = world.code(&["--in", "conf", "key ="])?;
    assert!(!secret.stdout.contains("hidden"), "{secret}");
    Ok(())
}

/// Break: search the callers two steps up by the name of the item, which they do not call.
#[test]
fn callers_further_up_past_the_room_are_named_by_their_lines() -> Outcome {
    let long = "x".repeat(60);
    let one = |nth: usize| format!("fn top{nth}() {{ mid(); }} // {long}\n");
    let main = "fn base() {}\nfn mid() { base(); }\n".to_owned()
        + &(0..100).map(one).collect::<String>();
    let world = World::with(&main)?;
    let names: Vec<String> = (0..100).map(|nth| format!("top{nth}")).collect();
    let calls: Vec<(u32, u32, &str)> = (2..102).map(|by| (by, by + 1, "Named")).collect();
    let below = [
        Of(
            "base",
            "src/main.rs",
            [1, 1, 1],
            false,
            false,
            &[(1, 2, "Named")],
        ),
        Of("mid", "src/main.rs", [2, 2, 2], false, false, &calls),
    ];
    let tops = (3..)
        .zip(&names)
        .map(|(line, name)| Of(name, "src/main.rs", [line; 3], false, false, &[]));
    world.keeps(&below.into_iter().chain(tops).collect::<Vec<_>>())?;
    let told = world.code(&["--callers", "1", "base"])?.stdout;
    assert!(told.contains("fn mid() { base(); }"), "{told}");
    let named = told.matches("\n- `top").count();
    let rest = format!(
        "`co code src/main.rs:{}-102` prints those of one file.",
        named + 3
    );
    assert!(told.contains(&rest), "{rest}: {told}");
    Ok(())
}

/// Breaks: add code, or a line that names `co code`, behind a command that reads or searches it, also where the settings still name the table that once asked for it.
#[test]
fn nothing_is_added_behind_a_plain_read_or_search() -> Outcome {
    let world = World::of_an_older_company()?;
    for (command, stdout) in [
        (
            "sed -n 3,7p src/main.rs",
            "    stop();\n}\n\nfn stop() {\n    let kept = Kept;",
        ),
        (
            "git show HEAD:src/main.rs | sed -n 7p",
            "    let kept = Kept;",
        ),
        ("grep -rn 'stop();' src", "src/main.rs:3:    stop();"),
        (
            "git grep -n 'Rings::ring' -- src",
            "src/main.rs:17:    fn ring() {}",
        ),
    ] {
        let call = ToolCall {
            tool_response: Some(ToolResponse {
                stdout: Some(stdout.to_owned()),
                ..ToolResponse::default()
            }),
            ..shell(command)
        };
        let hook = world.command(&["hook", "post"]);
        assert_eq!(world.hook_by(hook, "5f1c-a7", call)?, "", "{command}");
    }
    Ok(())
}

/// Breaks: take the clone's folder off a full path as it is typed alone, so that a path through a link to the clone, which its
/// folder has not, names no file.
#[test]
fn a_path_through_a_link_to_the_clone_names_its_file() -> Outcome {
    let world = of_places()?;
    let linked = world.folder.path().canonicalize()?.join("linked");
    symlink(&world.clone, &linked)?;
    for place in ["parts/duty/src/duty.rs", "parts/duty/src", "parts"] {
        let place = linked.join(place).display().to_string();
        let told = world.code(&["--in", &place, "state"])?;
        assert!(told.stdout.contains("let two = 2;"), "{place}: {told}");
        assert!(!told.stdout.contains("let one"), "{place}: {told}");
    }
    let all = linked.display().to_string();
    let told = world.code(&["--in", &all, "let "])?;
    assert!(told.stdout.contains("let one = 1;"), "{told}");
    let lines = format!("{all}/src/main.rs:2");
    let told = world.code(&[&lines])?;
    assert!(told.stdout.contains("let one = 1;"), "{told}");
    let none = linked.join("src/gone.rs").display().to_string();
    let told = world.code(&["--in", &none, "state"])?;
    assert_eq!(told.code, Some(1), "{told}");
    Ok(())
}

/// Breaks: follow a link in the clone where the path begins with the clone's folder; or follow a file that is a link, or keep the
/// name of a linked folder, where the path comes through a link to the clone; or follow no link outside the clone to a file in it.
#[test]
fn a_link_in_the_clone_keeps_its_name_but_for_a_folder_behind_a_link() -> Outcome {
    let world = of_places()?;
    let clone = world.clone.canonicalize()?;
    let outside = world.folder.path().canonicalize()?;
    let linked = outside.join("linked");
    symlink(&clone, &linked)?;
    symlink("parts/duty/src/duty.rs", clone.join("named.rs"))?;
    symlink("parts/duty", clone.join("near"))?;
    let (file, folder, real) = ("named.rs", "near/src/duty.rs", "parts/duty/src/duty.rs");
    symlink(clone.join(real), outside.join("into.rs"))?;
    for (top, typed, named) in [
        (&clone, file, file),
        (&clone, folder, folder),
        (&linked, file, file),
        (&linked, folder, real),
        (&outside, "into.rs", real),
    ] {
        let place = format!("{}:2", top.join(typed).display());
        let told = world.code(&[&place])?;
        assert!(told.stdout.contains("let two = 2;"), "{place}: {told}");
        for name in [file, folder, real] {
            let is_told = told.stdout.contains(name);
            assert_eq!(is_told, name == named, "{place}, {name}: {told}");
        }
    }
    Ok(())
}

/// A script and a TypeScript file, with a function each, and a long file of tests and a long table.
struct Scripts(World);

impl Scripts {
    const FARES: &'static str = "import fs from 'node:fs';

const RATES = {
  day: 1,
  night: 2,
};

export function fare(week) {
  const rate = RATES.day;
  return week * rate;
}

process.stdout.write(
  String(fare(3)),
);
";
    const TRAIN: &'static str = "import { fare } from './fares.mjs';

type Train = {
  week: number;
};

export function depart(train: Train) {
  return fare(train.week);
}

export default {
  async fetch() {
    return depart({ week: 4 });
  },
};
";

    fn open() -> Outcome<Scripts> {
        let world = World::new()?;
        let row =
            |nth: usize| format!("  {{ week: {nth}, note: '{}' }},\n", "x".repeat(60));
        let rows: String = (0..200).map(row).collect();
        let body = |nth: usize| format!("    step({nth}); // {}\n", "x".repeat(60));
        let body: String = (0..40).map(body).collect();
        let test = |nth: usize| format!("  it('runs {nth}', () => {{\n{body}  }});\n");
        let tests: String = (0..10).map(test).collect();
        let files = [
            ("src/fares.mjs", Scripts::FARES.to_owned()),
            ("src/train.ts", Scripts::TRAIN.to_owned()),
            (
                "tests/train.test.ts",
                format!("describe('a train', () => {{\n{tests}}});\n"),
            ),
            (
                "src/table.ts",
                format!("export const TABLE = [\n{rows}];\n"),
            ),
            (
                "src/table.rs",
                format!("const TABLE: &[Row] = &[\n{rows}];\n"),
            ),
        ];
        for (file, text) in &files {
            fs::write(world.clone.join(file), text)?;
        }
        let head = world.clone.commit_all("scripts");
        let world = World { head, ..world };
        let scripts = files.iter().filter(|(file, _)| !file.ends_with(".rs"));
        let modules = scripts.map(|(file, text)| {
            let last = u32::try_from(text.lines().count() + 1)?;
            Ok((file.replace('/', "::"), *file, last))
        });
        let modules: Vec<_> = modules.collect::<Outcome<_>>()?;
        let mut items: Vec<String> = modules
            .iter()
            .map(|(name, file, last)| {
                Of(name, file, [1, 1, *last], false, false, &[]).written()
            })
            .collect();
        let calls = [(0, 14, "Named"), (5, 8, "Named")];
        items.push(
            Of("fare", "src/fares.mjs", [8, 8, 11], false, false, &calls).written(),
        );
        items.push(Of("depart", "src/train.ts", [7, 7, 9], false, false, &[]).written());
        for (name, file, [line, last]) in [
            ("RATES", "src/fares.mjs", [3, 3]),
            ("TABLE", "src/table.rs", [1, 202]),
        ] {
            let one = Of(name, file, [line, line, last], false, false, &[]).written();
            items.push(one.replace(r#""what":"function""#, r#""what":"value""#));
        }
        world.keeps_written(&items)?;
        Ok(Scripts(world))
    }

    fn told(&self, args: &[&str]) -> Outcome<String> {
        let told = self.0.code(args)?;
        assert_eq!(told.code, Some(0), "{told}");
        Ok(told.stdout)
    }
}

/// How many lines of code `told` has.
fn count(told: &str) -> usize {
    let numbers = told
        .lines()
        .filter_map(|line| line.trim_start().split_once("  "));
    numbers
        .filter(|(number, _)| number.parse::<u32>().is_ok())
        .count()
}

/// Breaks: print the whole script for a line at its top level; print the first line alone of a constant that is asked for by its
/// name; cut a function there; or leave the function out that holds a line.
#[test]
fn a_line_outside_the_functions_of_a_script_brings_its_statement() -> Outcome {
    let scripts = Scripts::open()?;
    for (asked, first, lines) in [
        ("src/fares.mjs:1", "     1  import fs", 1),
        ("src/fares.mjs:3", "     3  const RATES", 4),
        ("src/fares.mjs:5", "     3  const RATES", 4),
        ("RATES", "     3  const RATES", 4),
        ("src/fares.mjs:9", "     8  export function fare", 4),
        ("src/fares.mjs:14", "    13  process.stdout", 3),
        ("src/train.ts:4", "     3  type Train", 3),
        ("src/train.ts:8", "     7  export function depart", 3),
        ("src/train.ts:13", "    11  export default {", 5),
        ("String(fare(3))", "    13  process.stdout", 3),
    ] {
        let told = scripts.told(&["--callers", "0", asked])?;
        assert!(told.contains(first), "{asked}: {told}");
        assert_eq!(count(&told), lines, "{asked}: {told}");
    }
    let callers = scripts.told(&["--callers", "1", "fare"])?;
    assert!(callers.contains("    13  process.stdout"), "{callers}");
    assert!(!callers.contains("import fs"), "{callers}");
    Ok(())
}

/// Breaks: print all of a file of tests or of a long table for one line of it; or a part of a test.
#[test]
fn a_long_statement_stands_as_far_as_it_is_near() -> Outcome {
    let scripts = Scripts::open()?;
    let test = scripts.told(&["tests/train.test.ts:50"])?;
    assert_eq!(count(&test), 42, "{test}");
    assert!(test.contains("    44    it('runs 1', () => {\n"), "{test}");
    let row = scripts.told(&["src/table.ts:150"])?;
    assert!(row.contains("week: 148,"), "{row}");
    assert!(count(&row) < 100, "{row}");
    for asked in ["src/table.rs:150", "src/table.rs:1", "src/table.ts:1"] {
        let near = scripts.told(&["--callers", "0", asked])?;
        let line = asked.rsplit_once(':').ok_or("a line")?.1;
        assert!(near.contains(&format!("{line:>6}  ")), "{asked}: {near}");
        assert!((20..100).contains(&count(&near)), "{asked}: {near}");
    }
    let whole = scripts.told(&["TABLE"])?;
    assert_eq!(count(&whole), 202, "{whole}");
    Ok(())
}

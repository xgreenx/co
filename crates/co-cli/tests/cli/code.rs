//! `co code`: code by its name, as it stands in the folder, by the index of the last commit that has one.

use std::{
    cell::Cell,
    env,
    error::Error,
    fs::{
        self,
        OpenOptions,
        Permissions,
    },
    io::Write as _,
    iter,
    ops::Range,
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
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    Index,
    MOST_TEXT,
    Shelf,
};
use co_cli::cmd::hook::{
    call::{
        ReadText,
        ToolCall,
        ToolInput,
        ToolResponse,
    },
    searched::Searches as _,
    triggers::{
        PlainCode,
        Table,
    },
    values::Valued,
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
use serde::{
    Deserialize,
    Serialize,
};
use tempfile::TempDir;

use crate::{
    done::Done,
    ran::short_home,
    settings::settings,
};

mod followed;
mod looks;
mod sandbox;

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

    /// One whose company has `co` add what belongs to the code that plain commands show.
    fn adding() -> Outcome<World> {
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
        world.switches("[plain_code]\nwithin = \"5s\"\n")?;
        Ok(world)
    }

    /// Gives its company `rules` for the hooks alone.
    fn switches(&self, rules: &str) -> Outcome {
        let file = self.folder.path().join("company/build/triggers.toml");
        Ok(fs::write(file, format!("rule = []\n{rules}"))?)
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
        let index = format!(
            r#"{{"commit":"{}","items":[{}],"gaps":["{gap}"]}}"#,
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

    /// What `co hook post` answers a call of Bash that ran `command` in the clone.
    fn hook(&self, conversation: &str, command: &str) -> Outcome<String> {
        self.hook_by(self.command(&["hook", "post"]), conversation, command)
    }

    /// The same, where `hook` starts it.
    fn hook_by(
        &self,
        mut hook: Command,
        conversation: &str,
        command: &str,
    ) -> Outcome<String> {
        #[derive(Serialize)]
        struct Input<'a> {
            session_id: &'a str,
            hook_event_name: &'a str,
            cwd: &'a str,
            #[serde(flatten)]
            call: ToolCall,
        }
        let input = Input {
            session_id: conversation,
            hook_event_name: "PostToolUse",
            cwd: self.clone.to_str().ok_or("a path of letters")?,
            call: shell(command),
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
    let rest = format!(
        "`{command} <name>` prints one by itself, and `{command} <file>:<line>` what"
    );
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
        both.contains("`co code 'src/a; b.rs:1'` prints it"),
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

/// Breaks: name the command to who searches for no name of the index, for one that several items share, or in what a program
/// prints; twice in a conversation; or to who uses it already.
#[test]
fn a_search_for_a_known_name_is_told_of_the_command_once() -> Outcome {
    let world = World::new()?;
    let hint = "`co code Rings::ring`";
    for silent in [
        "grep -rn Rings::rang src",
        "grep -rn 'fn ring' src",
        "git show HEAD:src/main.rs | grep Rings::ring",
        "cat src/main.rs | grep Rings::ring",
    ] {
        let told = world.hook("5f1c-a7", silent)?;
        assert!(!told.contains("co code"), "{silent}: {told}");
    }
    let search = "git grep -n 'Rings::ring' -- src";
    let told = world.hook("5f1c-a7", search)?;
    assert!(told.contains(hint), "{told}");
    let again = world.hook("5f1c-a7", search)?;
    assert!(!again.contains("co code"), "{again}");
    world.hook("5f1c-b8", "co code Rings::ring")?;
    let known = world.hook("5f1c-b8", search)?;
    assert!(!known.contains("co code"), "{known}");
    Ok(())
}

/// Breaks: look again at each search for a name that was not found; or wait for a git that does not answer until Claude Code ends
/// the hook, and all that it had for the conversation is lost.
#[test]
fn a_search_holds_no_call_up() -> Outcome {
    let world = World::new()?;
    let search = "grep -rn Kept::rang src";
    assert!(!world.hook("5f1c-a7", search)?.contains("co code"));
    world.keeps(&[Of("Kept::rang", "src/main.rs", [17; 3], false, false, &[])])?;
    assert!(!world.hook("5f1c-a7", search)?.contains("co code"));
    assert!(
        world
            .hook("5f1c-b8", search)?
            .contains("`co code Kept::rang`")
    );

    let bin = world.folder.path().join("bin");
    fs::create_dir(&bin)?;
    let git = bin.join("git");
    fs::write(&git, "#!/bin/sh\nexec sleep 15\n")?;
    fs::set_permissions(&git, Permissions::from_mode(0o755))?;
    let mut hook = world.command(&["hook", "post"]);
    let path = env::var("PATH")?;
    hook.env("PATH", format!("{}:{path}", bin.display()));
    let began = Instant::now();
    let told = world.hook_by(hook, "5f1c-c9", search)?;
    assert!(!told.contains("co code"), "{told}");
    let took = began.elapsed();
    assert!(took < Duration::from_secs(10), "{took:?}");
    Ok(())
}

/// Breaks: miss a name behind an option, a folder, a word that defines it or another name; or take a word of prose, a path or
/// an expression for one.
#[test]
fn the_names_of_a_search_are_read_from_its_command() {
    let of = |command: &str| shell(command).searched();
    for (command, names) in [
        ("grep -rn \"fn start\" src", vec!["start"]),
        (
            "cd ~/station && rg -n 'Duty::start|read_all' crates",
            vec!["Duty::start", "read_all"],
        ),
        (
            "git grep -n \"struct Kept\\|impl Rings\" -- src",
            vec!["Kept", "Rings"],
        ),
        ("grep -n 'pub(crate) fn start(' a.rs", vec!["start"]),
        ("grep -rn '\\bread_all\\b' .", vec!["read_all"]),
        ("grep -rn begins_at .", vec!["begins_at"]),
        ("grep -rn '\\bbegins_at\\b' .", vec!["begins_at"]),
        ("grep -n error run.log", vec![]),
        ("grep -rn 'no such file' src", vec![]),
        ("grep -rn publish_after crates", vec!["publish_after"]),
        ("grep -rn -A 5 read_all crates", vec!["read_all"]),
        ("rg -t rust 'pub fn start' crates", vec!["start"]),
        ("rg --glob '*.rs' read_all", vec!["read_all"]),
        ("git -C ~/station grep read_all", vec!["read_all"]),
        (
            "git -c color.ui=never --no-pager grep read_all",
            vec!["read_all"],
        ),
        ("git show HEAD:src/main.rs | grep read_all", vec![]),
        ("git log -p | grep read_all", vec![]),
        ("ls src | grep read_all", vec![]),
        ("echo grep read_all", vec![]),
    ] {
        assert_eq!(of(command), names, "{command}");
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
    let again = format!("`co code --at {} src/two.rs:2-3` prints them", &last[..7]);
    assert!(both.stdout.contains(&again), "{again}: {both}");
    let lacks = world.code(&["--at", "nowhere", "stop"])?;
    assert_eq!(lacks.code, Some(1), "{lacks}");
    assert!(lacks.stderr.contains("has no commit `nowhere`"), "{lacks}");
    Ok(())
}

/// Breaks: ask for a clone where the daemon has a copy; name commands that need one, or read another commit; refuse a commit that
/// the copy lacks, whether the clone here holds it or the repository alone; or one that no index stands at or before, as a copy
/// has no commit of its own; refuse the beginning of an id that one commit alone has, or that GitHub alone knows, at the next call
/// too; or take a branch of that name for the commit.
#[test]
fn code_of_a_named_repository_is_read_in_any_folder() -> Outcome {
    let world = World::adding()?;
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
        format!("`co code --at this.computer/station@{head} src/two.rs:2-3` prints them");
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
        text.contains("Not each function of these places has room here"),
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
    let rest = lines.split_once(" lines are left out: `co code src/main.rs:");
    let (_, rest) = rest.ok_or("no command for the rest")?;
    let (from, _) = rest.split_once("-900` prints them").ok_or("no end")?;
    let from: usize = from.parse()?;
    assert!((last..=last + 3).contains(&from), "{from}: {lines}");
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

/// Breaks: tell a definition that has its line already once more; or keep silent on the calls of a name of several places.
#[test]
fn a_name_of_several_places_tells_its_other_lines() -> Outcome {
    let told = of_places()?.code(&["state"])?.stdout;
    let others = "`: 1, files with such: 1. `co code --text -- state` prints all that hold it.\n\
                  parts/duty/src/duty.rs:5: fn asks() { state(); }  (in `asks`)\n";
    assert!(told.ends_with(others), "{told}");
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

/// What stands before and behind what `co` adds to an output.
const BEGINS: &str =
    "\n\n[co adds the lines from here on, the command did not print them]\n";
const ENDS: &str = "\n[co's lines end here]";

/// A conversation that reads code by plain commands, with the settings that have `co` add what belongs to it.
struct Plain<'w> {
    world: &'w World,
    calls: Cell<usize>,
    /// How many characters of an output its session shows; none where that does not say it.
    shows: Option<usize>,
    /// A folder whose programs its hook starts before any other of their names.
    programs: Option<PathBuf>,
    /// The folder that it stands in.
    cwd: PathBuf,
}

impl Plain<'_> {
    fn of(world: &World) -> Plain<'_> {
        Plain {
            world,
            calls: Cell::new(0),
            shows: None,
            programs: None,
            cwd: world.clone.clone(),
        }
    }

    /// The same in a session that shows `shows` characters of an output.
    fn showing(world: &World, shows: usize) -> Plain<'_> {
        Plain {
            shows: Some(shows),
            ..Plain::of(world)
        }
    }

    /// What `co hook post` adds to the answer `stdout` of `command`, once the conversation holds both.
    fn adds(&self, command: &str, stdout: &str) -> Outcome<String> {
        let call = ToolCall {
            tool_response: Some(ToolResponse {
                stdout: Some(stdout.trim_end().to_owned()),
                ..ToolResponse::default()
            }),
            ..shell(command)
        };
        self.told_of(call)
    }

    /// What `co hook post` adds to the answer of `call`, beside it or behind its output, which stays as it was.
    fn told_of(&self, call: ToolCall) -> Outcome<String> {
        let stdout = call.tool_response.clone().and_then(ToolResponse::shown);
        let stdout = stdout.unwrap_or_default();
        let (beside, reads) = self.answers(call)?;
        let Some(reads) = reads else {
            return Ok(beside);
        };
        let behind = reads.strip_prefix(&stdout).ok_or("another output")?;
        let behind = behind
            .strip_prefix(BEGINS)
            .and_then(|behind| behind.strip_suffix(ENDS));
        Ok(beside + behind.ok_or("no line says whose words these are")?)
    }

    /// What `co hook post` adds beside the answer of `call`, and what the conversation reads in place of its output.
    fn answers(&self, call: ToolCall) -> Outcome<(String, Option<String>)> {
        #[derive(Serialize)]
        struct Input<'a> {
            session_id: &'a str,
            transcript_path: PathBuf,
            hook_event_name: &'a str,
            tool_use_id: String,
            cwd: &'a Path,
            #[serde(flatten)]
            call: ToolCall,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Output {
            hook_specific_output: Added,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Added {
            #[serde(default)]
            additional_context: String,
            #[serde(default)]
            updated_tool_output: Option<ToolResponse>,
        }
        let asks = Asks(self.world);
        asks.goes_on("{}")?;
        self.calls.set(self.calls.get() + 1);
        let input = Input {
            session_id: Asks::NAME,
            transcript_path: asks.transcript(),
            hook_event_name: "PostToolUse",
            tool_use_id: format!("toolu_{}", self.calls.get()),
            cwd: &self.cwd,
            call,
        };
        let mut hook = self.world.command(&["hook", "post"]);
        if let Some(shows) = self.shows {
            hook.env("CO_OUTPUT_SHOWN", shows.to_string());
        }
        if let Some(programs) = &self.programs {
            let path = env::var_os("PATH").unwrap_or_default();
            let folders = [programs.clone()]
                .into_iter()
                .chain(env::split_paths(&path));
            hook.env("PATH", env::join_paths(folders)?);
        }
        let mut hook = hook
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = hook.stdin.take().ok_or("no standard input")?;
        stdin.write_all(&serde_json::to_vec(&input)?)?;
        drop(stdin);
        let done = hook.wait_with_output()?;
        asks.goes_on("{}")?;
        if done.stdout.is_empty() {
            return Ok((String::new(), None));
        }
        let output: Output = serde_json::from_slice(&done.stdout)?;
        let Added {
            additional_context,
            updated_tool_output,
        } = output.hook_specific_output;
        let reads = updated_tool_output.and_then(ToolResponse::shown);
        Ok((additional_context, reads))
    }
}

trait Shows {
    /// What the tool showed.
    fn shown(self) -> Option<String>;
}

impl Shows for ToolResponse {
    fn shown(self) -> Option<String> {
        let file = self.file.map(|file| file.content);
        self.stdout.or(self.content).or(file)
    }
}

/// The lines `lines` of [`MAIN`], as `sed` prints them.
fn cut(lines: Range<usize>) -> String {
    let lines: Vec<&str> = MAIN
        .lines()
        .skip(lines.start - 1)
        .take(lines.len())
        .collect();
    lines.join("\n")
}

/// Breaks: leave out a line of a function that a read cut; print it again once it stands whole, also by `co code`, or say
/// nothing of it then.
#[test]
fn a_read_that_cuts_a_function_brings_it_whole_once() -> Outcome {
    let world = World::adding()?;
    let plain = Plain::of(&world);
    let read = "sed -n '3,7p' src/main.rs";
    let told = plain.adds(read, &cut(3..8))?;
    let start = "     2  fn start() {\n     3      stop();\n     4  }\n";
    assert!(told.contains(start), "{told}");
    assert!(told.contains(STOP.trim_end()), "{told}");
    let again = plain.adds(read, &cut(3..8))?;
    let held = "`stop` src/main.rs:6: still the same as above";
    assert!(again.contains(held), "{again}");
    assert!(!again.contains("fn stop() {"), "{again}");
    let named = Asks(&world).told(&["stop"])?;
    assert!(!named.contains("fn stop() {"), "{named}");
    Ok(())
}

/// Breaks: say anything of a read that cut nothing, or left out what stands above a function alone; or forget it, so that
/// `co code` prints it again.
#[test]
fn a_read_of_whole_functions_adds_nothing_and_counts_as_read() -> Outcome {
    let world = World::adding()?;
    let plain = Plain::of(&world);
    assert_eq!(plain.adds("sed -n 6,8p src/main.rs", &cut(6..9))?, "");
    let lacks_its_comment = plain.adds("sed -n 2,4p src/main.rs", &cut(2..5))?;
    assert_eq!(lacks_its_comment, "");
    let named = Asks(&world).told(&["stop"])?;
    assert!(!named.contains("fn stop() {"), "{named}");
    Ok(())
}

/// Breaks: leave out the function around a hit, however the search writes it; or tell who uses a name where the settings do not
/// ask for it.
#[test]
fn a_search_brings_the_function_around_each_hit() -> Outcome {
    let start = "     2  fn start() {\n     3      stop();\n     4  }";
    for (search, hit) in [
        ("grep -rn 'stop();' src", "src/main.rs:3:    stop();"),
        ("grep -r 'stop();' src", "src/main.rs:    stop();"),
        ("grep -n 'stop();' src/main.rs", "3:    stop();"),
        (
            "grep -rn -A1 'stop();' src",
            "src/main.rs:3:    stop();\nsrc/main.rs-4-}",
        ),
    ] {
        let world = World::adding()?;
        let told = Plain::of(&world).adds(search, hit)?;
        assert!(told.contains(start), "{search}: {told}");
        assert!(!told.contains("fn stop() {"), "{search}: {told}");
    }
    let world = World::adding()?;
    let plain = Plain::of(&world);
    let search = "grep -rn 'fn start' src";
    let hit = "src/main.rs:2:fn start() {";
    let told = plain.adds(search, hit)?;
    assert!(told.contains(start), "{told}");
    assert!(!told.contains("Who calls it"), "{told}");
    world.switches("[plain_code]\nwithin = \"5s\"\ncallers = true\n")?;
    let told = plain.adds(search, hit)?;
    assert!(told.contains("- `last` src/main.rs:20: "), "{told}");
    Ok(())
}

/// Breaks: read an answer of the Grep tool as nothing; look for its files in the folder that it searched, where it names them from
/// the conversation's own; or lose the file that it looked in alone, which its lines do not name.
#[test]
fn a_search_by_the_grep_tool_brings_the_function_around_each_hit() -> Outcome {
    let start = "     2  fn start() {\n     3      stop();\n     4  }";
    for (path, hit) in [
        (None, "src/main.rs:3:    stop();"),
        (Some("src"), "src/main.rs:3:    stop();"),
        (Some("src"), "src/main.rs:    stop();"),
        (Some("src/main.rs"), "3:    stop();"),
    ] {
        for is_whole in [false, true] {
            let world = World::adding()?;
            let path = path.map(|path| match is_whole {
                true => world.clone.join(path),
                false => PathBuf::from(path),
            });
            let search = ToolCall {
                tool_name: "Grep".to_owned(),
                tool_input: ToolInput {
                    pattern: Some("stop\\(\\);".to_owned()),
                    path: path.map(|path| path.display().to_string()),
                    ..ToolInput::default()
                },
                tool_response: Some(ToolResponse {
                    content: Some(hit.to_owned()),
                    ..ToolResponse::default()
                }),
                ..ToolCall::default()
            };
            let told = Plain::of(&world).told_of(search)?;
            assert!(told.contains(start), "{hit}: {told}");
        }
    }
    Ok(())
}

/// What a search for `let found`, which each of many functions with these `names` holds, reads and adds to its hits, in a session
/// that shows `shows` characters.
fn told_of_many(names: &[String], shows: usize) -> Outcome<String> {
    let line = "x".repeat(900);
    let code = names
        .iter()
        .map(|name| format!("fn {name}() {{\n    // {line}\n    let found = 1;\n}}\n"));
    let world = World::adding()?;
    fs::write(world.clone.join("src/main.rs"), code.collect::<String>())?;
    let head = world.clone.commit_all("many functions");
    let world = World { head, ..world };
    let items = (0..).zip(names).map(|(nth, name)| {
        let line = nth * 4 + 1;
        let lines = [line, line, line + 3];
        Of(name, "src/main.rs", lines, false, false, &[])
    });
    world.keeps(&items.collect::<Vec<_>>())?;
    let hits = (0..names.len())
        .map(|nth| format!("src/main.rs:{}:    let found = 1;", nth * 4 + 3));
    let hits: Vec<String> = hits.collect();
    let hits = hits.join("\n");
    let plain = Plain::showing(&world, shows);
    let told = plain.adds("grep -rn 'let found' src", &hits)?;
    let all = [&hits, BEGINS, &told, ENDS].map(|part| part.encode_utf16().count());
    assert!(all.iter().sum::<usize>() < shows, "{all:?}");
    Ok(told)
}

/// Breaks: leave out a function with a hit while the session shows more, or stop at the length of a hook's own text.
#[test]
fn every_function_with_a_hit_stands_whole_behind_the_output() -> Outcome {
    let names: Vec<String> = (0..100).map(|nth| format!("one_of_many_{nth}")).collect();
    let told = told_of_many(&names, 128_000)?;
    assert_eq!(told.matches("let found = 1;").count(), 100);
    assert!(!told.contains("No room is left"), "{told}");
    Ok(())
}

/// Breaks: go past what a session shows, which then reads next to nothing of the output; print a part of a function; leave one
/// without its name; or let the names of very many take the room of the code.
#[test]
fn functions_without_room_are_named() -> Outcome {
    let names: Vec<String> = (0..50).map(|nth| format!("one_of_many_{nth}")).collect();
    let told = told_of_many(&names, 30_000)?;
    let whole = told.matches("let found = 1;").count();
    assert!(whole >= 15, "{whole}: {told}");
    let list = told
        .split("No room is left for the code of these.")
        .nth(1)
        .ok_or("no list")?;
    let named = list.matches("- `one_of_many_").count();
    assert_eq!(whole + named, 50, "{told}");

    let long = "n".repeat(150);
    let names: Vec<String> = (0..120).map(|nth| format!("{long}{nth}")).collect();
    let told = told_of_many(&names, 30_000)?;
    assert!(told.contains("let found = 1;"), "{told}");
    assert!(told.trim_end().ends_with(" more"), "{told}");
    Ok(())
}

/// Breaks: stop at the length of a hook's own text beside the Read and the Grep tool; lose what they showed; or go past what
/// Claude Code shows of the Grep tool, which then reads next to nothing of it.
#[test]
fn the_tools_that_read_have_room_behind_their_answers() -> Outcome {
    let line = "    let kept = Kept;";
    for (tool, long, is_whole) in [
        ("Read", 15_000, true),
        ("Read", 100_000, true),
        ("Grep", 15_000, true),
        ("Grep", 25_000, false),
    ] {
        let world = World::adding()?;
        let filler = format!("    // {}\n", "x".repeat(90)).repeat(long / 98);
        let code = format!("fn start() {{\n{line}\n{filler}    last();\n}}\n");
        fs::write(world.clone.join("src/main.rs"), &code)?;
        let head = world.clone.commit_all("a long function");
        let world = World { head, ..world };
        let last = u32::try_from(code.lines().count())?;
        world.keeps(&[Of("start", "src/main.rs", [1, 1, last], false, false, &[])])?;
        let (input, answer) = match tool {
            "Read" => (
                ToolInput {
                    file_path: Some(
                        world.clone.join("src/main.rs").display().to_string(),
                    ),
                    ..ToolInput::default()
                },
                ToolResponse {
                    file: Some(ReadText {
                        content: line.to_owned(),
                    }),
                    ..ToolResponse::default()
                },
            ),
            _ => (
                ToolInput {
                    pattern: Some("let kept".to_owned()),
                    path: Some("src".to_owned()),
                    ..ToolInput::default()
                },
                ToolResponse {
                    content: Some(format!("src/main.rs:2:{line}")),
                    ..ToolResponse::default()
                },
            ),
        };
        let told = Plain::of(&world).told_of(ToolCall {
            tool_name: tool.to_owned(),
            tool_input: input,
            tool_response: Some(answer),
            ..ToolCall::default()
        })?;
        assert_eq!(
            told.contains("    last();"),
            is_whole,
            "{tool} {long}: {told}"
        );
        assert!(told.contains("`start`"), "{tool} {long}: {told}");
        assert!(tool == "Read" || told.len() < 20_000, "{}", told.len());
    }
    Ok(())
}

/// Breaks: bring nothing beside an output that is cut to its ends; or count the middle, which nobody read, as read.
#[test]
fn a_cut_output_brings_the_functions_of_its_ends() -> Outcome {
    let world = World::adding()?;
    let plain = Plain::showing(&world, 128_000);
    let filler = "docs: a line of no code\n".repeat(1_000);
    let hits = [
        "src/main.rs:3:    stop();",
        "src/main.rs:7:    let kept = Kept;",
    ];
    let output = format!("{}\n{filler}{}\n{filler}end", hits[0], hits[1]);
    let call = ToolCall {
        tool_response: Some(ToolResponse {
            stdout: Some(output),
            ..ToolResponse::default()
        }),
        ..shell("grep -rn stop src docs")
    };
    let (_, reads) = plain.answers(call)?;
    let reads = reads.ok_or("it is not cut")?;
    assert!(
        reads.contains(" more characters; all of the output: "),
        "{reads}"
    );
    assert!(reads.contains("     2  fn start() {\n"), "{reads}");
    let told = plain.adds("sed -n 7p src/main.rs", &cut(7..8))?;
    assert!(told.contains(STOP.trim_end()), "{told}");
    Ok(())
}

/// Breaks: look outside the system's lock where the settings have one and its files are missing, or say nowhere why; or leave something behind where a
/// look is cut off.
#[test]
fn a_missing_lock_brings_nothing_and_a_cut_look_leaves_nothing() -> Outcome {
    let world = World::adding()?;
    let plain = Plain::of(&world);
    let left = || -> Outcome<usize> {
        Ok(fs::read_dir(world.folder.path().join("tmp"))?.count())
    };
    for within in [20, 60, 120, 200] {
        world.switches(&format!("[plain_code]\nwithin = \"{within}ms\"\n"))?;
        plain.adds("sed -n 3,7p src/main.rs", &cut(3..8))?;
    }
    assert_eq!(left()?, 0);
    let world = World::adding()?;
    let lock = "[lock]\non = true\nwho = { all-but = [] }\nplaces = [\"~/elsewhere\"]\n";
    fs::write(world.folder.path().join("company/build/shell.toml"), lock)?;
    let plain = Plain::of(&world);
    let told = plain.adds("sed -n 3,7p src/main.rs", &cut(3..8))?;
    assert_eq!(told, "");
    let failed = Home::at(world.folder.path()).cache("co/plain/failed.jsonl");
    assert_eq!(fs::read_to_string(failed)?.lines().count(), 1);
    Ok(())
}

/// Break: end the look alone where it is cut off, and a git that it started writes on in its folder, which then stays.
#[test]
fn what_a_cut_look_started_ends_with_it() -> Outcome {
    let world = World::adding()?;
    world.switches("[plain_code]\nwithin = \"1s\"\n")?;
    let programs = world.folder.path().join("programs");
    fs::create_dir_all(&programs)?;
    let real = env::var_os("PATH").unwrap_or_default();
    let mut real = env::split_paths(&real).map(|folder| folder.join("git"));
    let real = real.find(|git| git.is_file()).ok_or("no git")?;
    // That of the look, which has a folder of its own, writes until its folder is gone.
    programs.join("git").script(&format!(
        "#!/bin/sh\n\
         [ \"$TMPDIR\" = \"$HOME/tmp\" ] && exec {} \"$@\"\n\
         : > \"$HOME/began\"\n\
         n=0\n\
         while [ $n -lt 300000 ] && : > \"$TMPDIR/$n\"; do n=$((n + 1)); done\n",
        real.display()
    ))?;
    let plain = Plain {
        programs: Some(programs),
        ..Plain::of(&world)
    };
    plain.adds("sed -n 3,7p src/main.rs", &cut(3..8))?;
    assert!(world.folder.path().join("began").exists(), "no git began");
    let left = fs::read_dir(world.folder.path().join("tmp"))?.count();
    assert_eq!(left, 0);
    Ok(())
}

/// Breaks: let a line of prose that reads as a path, but as none that a disk can hold, end the look for the files beside it.
#[test]
fn a_line_that_names_no_possible_file_hides_no_other() -> Outcome {
    let world = World::adding()?;
    let long = format!("{} main.rs", "word ".repeat(60));
    for path in [&*long, "src/main.rs/main.rs", "src/\0main.rs"] {
        let answer = format!("{path}: told\nsrc/main.rs:7:    let kept = Kept;");
        let plain = Plain::of(&world);
        let told = plain.adds("grep -rn kept src docs", &answer)?;
        let failed = Home::at(world.folder.path()).cache("co/plain/failed.jsonl");
        let failed = fs::read_to_string(failed).unwrap_or_default();
        assert_eq!(failed, "", "{path:?}");
        let is_there = ["fn stop() {", "`stop` src/main.rs:6: still the same"];
        assert!(
            is_there.iter().any(|part| told.contains(part)),
            "{path:?}: {told}"
        );
    }
    Ok(())
}

/// Breaks: write a look down as failed where the conversation stands in no clone, or where a word such as an address names a commit
/// that the clone lacks.
#[test]
fn a_look_with_nothing_to_find_is_no_failed_one() -> Outcome {
    let world = World::adding()?;
    let outside = world.folder.path().join("outside");
    fs::create_dir(&outside)?;
    let mut code = world.command(&["code", "stop"]);
    let code = Done::of(code.current_dir(&outside).output()?)?;
    assert!(code.stderr.contains("is in no clone"), "{code}");
    let in_no_clone = Plain {
        cwd: outside,
        ..Plain::of(&world)
    };
    let in_a_clone = Plain::of(&world);
    for (plain, command) in [
        (in_no_clone, "sed -n 3,7p main.rs"),
        (in_a_clone, "sed -n 3,7p https://example.org/main.rs"),
    ] {
        assert_eq!(plain.adds(command, &cut(3..8))?, "", "{command}");
        let failed = Home::at(world.folder.path()).cache("co/plain/failed.jsonl");
        let failed = fs::read_to_string(failed).unwrap_or_default();
        assert_eq!(failed, "", "{command}");
    }
    Ok(())
}

/// Breaks: let the places of two names that stand at many take all the room, so that nothing is told.
#[test]
fn names_of_many_places_leave_each_other_room() -> Outcome {
    let world = World::adding()?;
    let name = |nth: usize| format!("part_{nth}::{}", ["make_it", "take_it"][nth % 2]);
    let names: Vec<String> = (0..110).map(name).collect();
    let line = "y".repeat(300);
    let code = names.iter().map(|name| {
        let last = name.rsplit("::").next().unwrap_or_default();
        format!("fn {last}() {{\n    // {line}\n}}\n")
    });
    fs::write(world.clone.join("src/main.rs"), code.collect::<String>())?;
    let head = world.clone.commit_all("two names");
    let world = World { head, ..world };
    let items = (0..).zip(&names).map(|(nth, name)| {
        let line = nth * 3 + 1;
        Of(
            name,
            "src/main.rs",
            [line, line, line + 2],
            false,
            false,
            &[],
        )
    });
    world.keeps(&items.collect::<Vec<_>>())?;
    let search = "grep -rn 'fn make_it\\|fn take_it' src";
    let told = Plain::of(&world).adds(search, "src/main.rs:1:fn make_it() {")?;
    for part in ["ends with `make_it`", "ends with `take_it`", "// yyy"] {
        assert!(told.contains(part), "{part}: {told}");
    }
    assert!(told.encode_utf16().count() < 30_000, "{}", told.len());
    Ok(())
}

/// Breaks: take a time that leaves the hook none for the messages, or none at all.
#[test]
fn a_look_has_a_time_that_leaves_the_hook_its_own() -> Outcome {
    let folder = TempDir::new()?;
    for (within, is_read) in [
        ("1s", true),
        ("5s", true),
        ("6s", false),
        ("0s", false),
        ("-1s", false),
    ] {
        let rules = format!("rule = []\n[plain_code]\nwithin = \"{within}\"\n");
        fs::write(folder.path().join("triggers.toml"), rules)?;
        let read = Table::of(&Build::at(folder.path().to_owned()));
        assert_eq!(read.is_ok(), is_read, "{within}");
    }
    let [one, three, eight, ten] = [1, 3, 8, 10].map(Duration::from_secs);
    assert_eq!(PlainCode::left(three, one), three);
    assert_eq!(PlainCode::left(three, eight), one);
    assert_eq!(PlainCode::left(three, ten), Duration::ZERO);
    Ok(())
}

/// Breaks: read the Read tool's answer as nothing; read an answer that went to a file, or one that shows no line of the clone;
/// or take lines that stand at two places for one of them.
#[test]
fn only_lines_that_the_answer_shows_bring_more() -> Outcome {
    let world = World::adding()?;
    let plain = Plain::of(&world);
    let file = world.clone.join("src/main.rs").display().to_string();
    let read = ToolCall {
        tool_name: "Read".to_owned(),
        tool_input: ToolInput {
            file_path: Some(file),
            ..ToolInput::default()
        },
        tool_response: Some(ToolResponse {
            file: Some(ReadText { content: cut(3..8) }),
            ..ToolResponse::default()
        }),
        ..ToolCall::default()
    };
    let told = plain.told_of(read)?;
    assert!(told.contains("     2  fn start() {\n"), "{told}");

    let world = World::adding()?;
    let plain = Plain::of(&world);
    let to_file = ToolCall {
        tool_response: Some(ToolResponse {
            stdout: Some(cut(3..8)),
            persisted_output_path: Some("/tmp/none.txt".to_owned()),
            ..ToolResponse::default()
        }),
        ..shell("sed -n 3,7p src/main.rs")
    };
    assert_eq!(plain.told_of(to_file)?, "");
    let refused = "grep: src: Operation not permitted\nsrc/main.rs:5:\nend";
    let told = plain.adds("grep -rn 'fn start' src", refused)?;
    assert!(!told.contains("     2  fn start() {"), "{told}");

    let twice = "fn a() {\n    let one = first();\n    let two = second();\n    let three = third();\n}\n";
    let twice = format!("{twice}{}", twice.replace("fn a", "fn b"));
    fs::write(world.clone.join("src/main.rs"), &twice)?;
    let lines: Vec<&str> = twice.lines().skip(1).take(3).collect();
    assert_eq!(
        plain.adds("sed -n 2,4p src/main.rs", &lines.join("\n"))?,
        ""
    );
    Ok(())
}

/// Breaks: take the clone's folder off a full path as it is typed alone, so that a path through a link to the clone, which its
/// folder has not, names no file.
#[test]
fn a_path_through_a_link_to_the_clone_names_its_file() -> Outcome {
    let world = World::adding()?;
    let linked = world.folder.path().canonicalize()?.join("linked");
    symlink(&world.clone, &linked)?;
    let plain = Plain::of(&world);
    let read = ToolCall {
        tool_name: "Read".to_owned(),
        tool_input: ToolInput {
            file_path: Some(linked.join("src/main.rs").display().to_string()),
            ..ToolInput::default()
        },
        tool_response: Some(ToolResponse {
            file: Some(ReadText { content: cut(3..8) }),
            ..ToolResponse::default()
        }),
        ..ToolCall::default()
    };
    let told = plain.told_of(read)?;
    assert!(told.contains("     2  fn start() {\n"), "{told}");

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

/// Breaks: add something while the settings name no such look; let a look past its time pass for one that found nothing, or lose
/// count of those; or name `co code` no more to who searches a name and gets nothing.
#[test]
fn without_the_switch_nothing_is_added_and_a_late_look_says_so() -> Outcome {
    let world = World::adding()?;
    let plain = Plain::of(&world);
    let late = Home::at(world.folder.path()).cache("co/plain/late.jsonl");
    for (settings, is_late) in [("", false), ("[plain_code]\nwithin = \"1ms\"\n", true)] {
        world.switches(settings)?;
        let told = plain.adds("sed -n 3,7p src/main.rs", &cut(3..8))?;
        assert_eq!(told.contains("were not found in time"), is_late, "{told}");
        assert_eq!(told.is_empty(), !is_late, "{told}");
        assert_eq!(late.exists(), is_late, "{settings}");
    }
    // The line that names `co code` stands where no function does: without the look, and where it finds no line of the clone.
    for (settings, answer) in [
        ("", "src/main.rs:2:fn start() {"),
        (
            "[plain_code]\nwithin = \"5s\"\n",
            "docs/none.md:2:how to start",
        ),
    ] {
        let world = World::adding()?;
        world.switches(settings)?;
        let told = Plain::of(&world).adds("grep -rn 'fn start' src", answer)?;
        assert!(told.contains("`co code start`"), "{settings}: {told}");
    }
    Ok(())
}

/// Breaks: take a clone whose folder is called `co` for a call of `co`, whose answer brings nothing.
#[test]
fn a_clone_called_co_is_read_as_any_other() -> Outcome {
    let mut world = World::adding()?;
    let clone = world.folder.path().join("co");
    fs::rename(&world.clone, &clone)?;
    world.clone = clone;
    let plain = Plain::of(&world);
    let read = format!("cd {} && sed -n 3,7p src/main.rs", world.clone.display());
    let told = plain.adds(&read, &cut(3..8))?;
    assert!(told.contains("     2  fn start() {\n"), "{told}");
    for of_co in [
        "co code src/main.rs:3-7",
        "CO=bin/co; $CO code src/main.rs:3-7",
        "/x/bin/co pr diff https://github.com/acme/station/pull/7",
        "co pr take https://github.com/acme/station/pull/7",
        "ssh there true",
    ] {
        let command = format!("{of_co} && sed -n 3,7p src/main.rs");
        assert_eq!(plain.adds(&command, &cut(3..8))?, "", "{command}");
    }
    Ok(())
}

/// Break: pass over what a line reads since it calls `co` too, for what prints no code.
#[test]
fn a_read_beside_another_call_of_co_brings_its_functions() -> Outcome {
    let world = World::adding()?;
    let read = "git show \"${H}:src/main.rs\" | sed -n 3,7p";
    let link = "https://github.com/acme/station/pull/7";
    let line = format!("H={}; {read}; co verdict {link}", world.head);
    let told = Plain::of(&world).adds(&line, &cut(3..8))?;
    assert!(told.contains("     2  fn start() {\n"), "{told}");
    Ok(())
}

/// Breaks: refuse the daemon's copy, which is no clone with files; or tell a command that its reader can type in no folder.
#[test]
fn a_read_in_the_daemon_s_copy_brings_its_functions() -> Outcome {
    let world = World::adding()?;
    let id = StoreId::of(&world.folder.path().join("tasks"))?;
    let state = Home::at(world.folder.path()).state_dir(&id);
    let copies = state.join("copies/callers/acme");
    fs::create_dir_all(&copies)?;
    let copy = copies.join("station.git").display().to_string();
    world.clone.run(&["clone", "-q", "--bare", ".", &copy]);
    fs::write(
        world.clone.join("src/main.rs"),
        MAIN.replace("kept", "held"),
    )?;
    let head = &world.head;
    let read = format!("git -C '{copy}' show '{head}:src/main.rs' | sed -n 3,7p");
    let told = Plain::of(&world).adds(&read, &cut(3..8))?;
    assert!(told.contains(STOP.trim_end()), "{told}");
    let at = format!("by `co code --at acme/station@{head}`");
    assert!(told.contains(&at), "{told}");
    Ok(())
}

/// Breaks: read the folder where the commit stands in a name, before a function's own argument or before `--`; lose the folder or
/// the file that a name holds; go to the shell's folder where git is given another; take a line of `git grep` for that of a
/// file called after the commit; take any word before a file for a commit; or take the pattern of a search behind `-A 1`, a `*` in
/// quotes, or one for which the shell puts other files, for a file of the folder.
#[test]
fn a_name_that_holds_the_commit_the_folder_or_the_file_is_read() -> Outcome {
    let lines = cut(3..8);
    let changed = lines.replace("kept", "held");
    let hit = "7:    let kept = Kept;";
    for (command, answer, is_at_commit) in [
        (
            "H=<head>; git show \"${H}:src/main.rs\" | sed -n 3,7p",
            &*lines,
            true,
        ),
        (
            "cd /; C=<clone> H=<head>\nF=src/main.rs; git -C \"$C\" show $H:$F | sed -n 3,7p",
            &lines,
            true,
        ),
        (
            "H=<head>; s() { git show \"${H}:$1\" | sed -n \"$2p\"; }; s src/main.rs 3,7",
            &lines,
            true,
        ),
        (
            "H=<head>; git grep -n 'let kept' $H -- src/main.rs | cut -d: -f3-",
            hit,
            true,
        ),
        (
            "H=$(git rev-parse HEAD); git grep -n 'let kept' $H",
            &format!("<head>:src/main.rs:{hit}"),
            true,
        ),
        (
            "echo '== main.rs'; git grep -n 'let kept' <head> 2>/dev/null -- src | cut -d: -f2-",
            &format!("== main.rs\nsrc/main.rs:{hit}"),
            true,
        ),
        (
            "git grep -n 'let held' 2>/dev/null -- src/main.rs",
            "src/main.rs:7:    let held = Kept;",
            false,
        ),
        (
            "for f in src/main.rs; do git show \"<head>:$f\" | sed -n 3,7p; done",
            &lines,
            true,
        ),
        (
            "git grep -n -E 'let kept|Vec<String>' HEAD",
            &format!("HEAD:src/main.rs:{hit}"),
            true,
        ),
        (
            "git grep -n -E 'let kept|Vec<' HEAD -- src/main.rs",
            &format!("HEAD:src/main.rs:{hit}"),
            true,
        ),
        (
            "git show 'HEAD@{0}:src/main.rs' 2>&1 | sed -n 3,7p",
            &lines,
            true,
        ),
        (
            "git grep -n 'let kept' HEAD",
            &format!("HEAD:src/main.rs:{hit}"),
            true,
        ),
        (
            "s() { git show \"<head>:$1\" | grep -n -A 1 \"$2\"; }; s src/main.rs 'let kept'",
            &format!("{hit}\n8-}}"),
            true,
        ),
        (
            "P=$(cat p); git show <head>:src/main.rs | grep -n -A 1 \"$P\"",
            &format!("{hit}\n8-}}"),
            true,
        ),
        (
            "git show <head>:src/main.rs | sed -n -e 's/gone.*//' -e 3,7p",
            &lines,
            true,
        ),
        (
            "N=$((1 * 7)); git show <head>:src/main.rs | sed -n \"3,${N}p\"",
            &lines,
            true,
        ),
        (
            "git show <head>:src/main.rs | sed -n 3,7p; wc -l docs/*.md out/*",
            &lines,
            true,
        ),
        (
            "W=<clone>; F=$W/src/main.rs; sed -n 3,7p $F",
            &changed,
            false,
        ),
        (
            "grep error run.log; sed -n 3,7p src/main.rs",
            &format!("error:src/main.rs:9: gone\n{changed}"),
            false,
        ),
    ] {
        let world = World::adding()?;
        let file = world.clone.join("src/main.rs");
        fs::write(&file, MAIN.replace("kept", "held"))?;
        let clone = world.clone.display().to_string();
        let filled = |text: &str| {
            text.replace("<head>", &world.head)
                .replace("<clone>", &clone)
        };
        let told = Plain::of(&world).adds(&filled(command), &filled(answer))?;
        let name = if is_at_commit { "kept" } else { "held" };
        let stop = format!("     7      let {name} = Kept;\n     8  }}");
        assert!(told.contains(&stop), "{command}: {told}");
        let at = format!("by `co code --at {}`", &world.head[..7]);
        assert_eq!(told.contains(&at), is_at_commit, "{command}: {told}");
    }
    Ok(())
}

/// Breaks: read the folder in the place of a commit that the command does not tell; choose one of two commits; read a file of
/// the folder at the commit of another; or pass over the files that `src/*.rs` stands for.
#[test]
fn a_commit_that_the_command_does_not_tell_brings_nothing() -> Outcome {
    let lines = "fn stop() {\n    let kept = Kept;";
    for (command, answer) in [
        (
            "H=$(git rev-parse HEAD); git show ${H}:src/main.rs | sed -n 6,7p",
            lines,
        ),
        (
            "H=<head>; git show ${H}:src/main.rs | sed -n 6,7p; git show HEAD:src/main.rs | wc -l",
            lines,
        ),
        (
            "H=$(git rev-parse HEAD); s() { git show \"${H}:$1\" | sed -n \"$2p\"; }; s src/main.rs 6,7",
            lines,
        ),
        (
            "H=$(git rev-parse HEAD); git grep -n 'let kept' $H -- src/main.rs | cut -d: -f3-",
            "7:    let kept = Kept;",
        ),
        (
            "H=$(git rev-parse HEAD); git grep -n 'let kept' $H | cut -d: -f2-",
            "src/main.rs:7:    let kept = Kept;",
        ),
        (
            "H=$(git rev-parse HEAD); git show ${H}:src/main.rs | sed -n 6,7p; grep -c x src/main.rs",
            lines,
        ),
        (
            "H=<head>; git show ${H}:tests/all.rs | head -0; sed -n 6,7p src/main.rs",
            lines,
        ),
        (
            "git grep -n 'let gone' HEAD; git grep -n 'let kept'",
            "src/main.rs:7:    let kept = Kept;",
        ),
        (
            "git grep -n 'let gone' HEAD; rg -n 'let kept'",
            "src/main.rs:7:    let kept = Kept;",
        ),
        (
            "git grep -n 'let gone' HEAD; grep -n 'let kept' src/*.rs",
            "src/main.rs:7:    let kept = Kept;",
        ),
        (
            "F=$(ls src/main.rs); git show HEAD:src/main.rs | head -0; grep -n 'let kept' $F",
            "7:    let kept = Kept;",
        ),
        ("git show HEAD:src/main.rs | head -0; cat src/*.rs", lines),
        (
            "git show HEAD:src/main.rs | head -0; cat src/{main,all}.rs",
            lines,
        ),
        (
            "git show HEAD:src/main.rs | head -0; cat src/mai?.rs",
            lines,
        ),
        (
            "git show HEAD:src/main.rs | head -0; cat src/mai[mn].rs",
            lines,
        ),
        ("git show HEAD:src/main.rs | head -0; cat ./src/*.rs", lines),
        (
            "git show HEAD:src/main.rs | head -0; cd src && cat *.rs",
            lines,
        ),
        (
            "git show HEAD:src/main.rs | head -0; cd src && cat ./*.rs",
            lines,
        ),
        (
            "D=$(git rev-parse --show-toplevel)/src; git show HEAD:src/main.rs | head -0; cat $D/*.rs",
            lines,
        ),
        (
            "git show HEAD:src/main.rs | head -0; tail -q src/*.rs",
            lines,
        ),
        (
            "git show HEAD:src/main.rs | head -0; grep -h -A 1 'fn stop' src/*.rs",
            lines,
        ),
        (
            "for f in src/main.rs; do git show HEAD:$f | head -0; sed -n 6,7p $f; done",
            lines,
        ),
    ] {
        let world = World::adding()?;
        let changed = MAIN.replace("Kept;\n}", "Kept;\n    more();\n}");
        assert!(changed.contains("more();"));
        fs::write(world.clone.join("src/main.rs"), changed)?;
        let command = command.replace("<head>", &world.head);
        let told = Plain::of(&world).adds(&command, answer)?;
        assert_eq!(told, "", "{command}");
    }
    Ok(())
}

/// Breaks: give a name a value that it has not where it stands: of a later command, of the program that alone gets it, of a
/// loop, of what may not have run; or put one where the shell reads none.
#[test]
fn a_name_has_the_value_that_the_line_gives_it_there() {
    for (line, valued) in [
        (
            "H=1a2b; git show $H:a ${H}:b",
            "H=1a2b; git show 1a2b:a 1a2b:b",
        ),
        (
            "A=/x B=$A/y && cat \"$B/a.rs\"",
            "A=/x B=/x/y && cat \"/x/y/a.rs\"",
        ),
        (
            "export H='HEAD~2'; echo $H",
            "export H='HEAD~2'; echo HEAD~2",
        ),
        ("cd a && \\\nH=b; echo $H", "cd a && \\\nH=b; echo b"),
        ("H=a; echo $H; H=b; echo $H", "H=a; echo a; H=b; echo b"),
        ("# it's\nH=a; echo $H", "# it's\nH=a; echo a"),
        ("echo $H; H=a", "echo $H; H=a"),
        (
            "H=a; awk '$H' \\$H ${H%x} $HH",
            "H=a; awk '$H' \\$H ${H%x} $HH",
        ),
        ("H=a; H=$(b); echo $H", "H=a; H=$(b); echo $H"),
        ("H=a; H+=b; echo $H", "H=a; H+=b; echo $H"),
        ("H=a git show $H", "H=a git show $H"),
        ("H=a git show b; echo $H", "H=a git show b; echo $H"),
        (
            "H=a; for H in b c; do echo $H; done",
            "H=a; for H in b c; do echo $H; done",
        ),
        ("H=a; b || H=c; echo $H", "H=a; b || H=c; echo $H"),
        ("if b; then H=a; fi; echo $H", "if b; then H=a; fi; echo $H"),
        ("H='a b'; echo $H", "H='a b'; echo $H"),
        ("H=a >b 2>&1; echo $H >>$H", "H=a >b 2>&1; echo a >>a"),
        (
            "if b; then\n  H=a; echo $H\nelse\n  H=c\nfi\necho $H",
            "if b; then\n  H=a; echo a\nelse\n  H=c\nfi\necho $H",
        ),
        ("H=a; false && H=b; echo $H", "H=a; false && H=b; echo $H"),
        ("H=a; (H=b); echo $H", "H=a; (H=b); echo $H"),
        ("s() { H=b; }; echo $H", "s() { H=b; }; echo $H"),
        (
            "case b in c) H=a;; esac; echo $H",
            "case b in c) H=a;; esac; echo $H",
        ),
        ("(cd a && ls); H=b; echo $H", "(cd a && ls); H=b; echo b"),
    ] {
        assert_eq!(Valued::of(line).line, valued, "{line}");
    }
    let doubles = format!("A={}{}; echo $A", "a".repeat(64), "; A=$A$A".repeat(40));
    assert!(Valued::of(&doubles).line.len() < 100_000);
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
        let world = World::adding()?;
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

/// Breaks: add the whole script to a search with a hit at its top level; add what the search shows whole; or leave out the function
/// around a hit.
#[test]
fn a_search_brings_the_statement_around_a_hit_outside_the_functions() -> Outcome {
    for (search, hit, first, lines) in [
        (
            "night",
            "src/fares.mjs:5:  night: 2,",
            "     3  const RATES",
            4,
        ),
        (
            "rate;",
            "src/fares.mjs:10:  return week * rate;",
            "     8  export function",
            4,
        ),
        (
            "week:",
            "src/train.ts:4:  week: number;",
            "     3  type Train",
            3,
        ),
        (
            "return fare",
            "src/train.ts:8:  return fare(train.week);",
            "     7  export function",
            3,
        ),
        ("from", "src/fares.mjs:1:import fs from 'node:fs';", "", 0),
    ] {
        let scripts = Scripts::open()?;
        let command = format!("git grep -n '{search}'");
        let told = Plain::of(&scripts.0).adds(&command, hit)?;
        assert!(told.contains(first), "{search}: {told}");
        assert_eq!(count(&told), lines, "{search}: {told}");
    }
    Ok(())
}

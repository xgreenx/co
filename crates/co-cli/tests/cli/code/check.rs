//! `co check` over the facts of a small station, which a test puts together itself.

use std::{
    env,
    ffi::OsString,
    fs,
    io::Write as _,
    iter,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Stdio,
    },
    sync::mpsc,
    time::SystemTime,
};

use co_callers::{
    Index,
    NoIndex,
    ReadBy,
    Shelf,
    Why,
};
use co_core::{
    Home,
    Sha,
    ShortSha as _,
    daemon::{
        Request,
        StoreId,
    },
};
use co_facts::flow::{
    Beside,
    Block,
    Body,
    Call,
    Draft,
    End,
    FORM,
    Inside,
    Kind,
    LeftOut,
    Local,
    Place,
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
};
use co_intents::{
    Check,
    Groups,
    WORDS,
};
use co_watch::{
    checkcounts::{
        Ended,
        Places,
        Ran,
    },
    lints::OUTSIDE,
    pointed::{
        PointAsk,
        Pointing,
    },
};
use jiff::Timestamp;
use serde::Deserialize;
use sha2::{
    Digest as _,
    Sha256,
};

use super::{
    Done,
    Outcome,
    World,
};
use crate::{
    run::OpenRequest as _,
    stand_in::{
        Answer,
        StandIn,
    },
};

const STATION: &str = "fn warm() {}
fn stop() {}
fn start() {
    stop();
}
fn main() {
    warm();
    start();
}
";
/// The first file of the yard.
const YARD: &str = "yard/src/lib.rs";
const YES: &str =
    "check it is warm once it stops\nfind  call of stop\nmust  after call of warm\n";
const NO: &str = "check it stops as it is warmed\nfind  call of stop\nmust  in warm\n";

/// What the daemon is asked.
#[derive(Deserialize)]
#[serde(untagged)]
enum Asked {
    Point(PointAsk),
    Ran(Vec<Ran>),
}

/// Code of the station that its build left out, with these words in it.
#[derive(Clone, Copy)]
struct Out<'a> {
    words: &'a [&'a str],
    test: bool,
    /// How often `start` stops.
    stops: usize,
    /// How many places are left out.
    places: u32,
}

trait Runs {
    /// Adds a function at `line` that calls these, each at its line.
    fn runs(&mut self, name: &str, line: u32, calls: &[(&str, u32)]);
}

impl Runs for Draft {
    fn runs(&mut self, name: &str, line: u32, calls: &[(&str, u32)]) {
        let path = self.name(format!("station::{name}"));
        let body = Body {
            path,
            item: path,
            kind: Kind::Function,
            file: self.name("src/main.rs".to_owned()),
            line,
            args: 0,
            implements: None,
            of_type: None,
            written_by: None,
        };
        let mut blocks: Vec<_> = (1..)
            .zip(calls)
            .map(|(next, (to, line))| {
                let to = self.name(format!("station::{to}"));
                Block {
                    writes: Vec::new(),
                    end: End::Call(Box::new(Call {
                        to,
                        real: to,
                        dynamic: false,
                        args: Vec::new(),
                        given: Vec::new(),
                        made_for: Vec::new(),
                        result: Place {
                            local: 1,
                            steps: Vec::new(),
                        },
                        types: Vec::new(),
                        run: Vec::new(),
                        hidden: Vec::new(),
                        by: None,
                        next: Some(next),
                        line: *line,
                    })),
                }
            })
            .collect();
        blocks.push(Block {
            writes: Vec::new(),
            end: End::Return,
        });
        let local = Local {
            name: None,
            may_change: false,
            holds: false,
            lends: false,
            tells: false,
        };
        let inside = Inside {
            locals: vec![local; 2],
            blocks,
            crashes: Vec::new(),
        };
        self.bodies.push((body, inside));
    }
}

impl Out<'_> {
    /// The bytes of the station's facts, with this left out.
    fn facts(out: Option<Out<'_>>) -> Outcome<Vec<u8>> {
        let mut draft = Draft::new("station".to_owned());
        draft.root = "src/main.rs".to_owned();
        let (main, tests) = (
            draft.name("src/main.rs".to_owned()),
            draft.name("tests/all.rs".to_owned()),
        );
        draft.files.push(main);
        let words = ["start", "stop"].map(|word| draft.name(word.to_owned()));
        draft.around.push(Beside {
            file: tests,
            words: words.into(),
        });
        draft.runs("warm", 1, &[]);
        draft.runs("stop", 2, &[]);
        draft.runs(
            "start",
            3,
            &vec![("stop", 4); out.map_or(1, |out| out.stops)],
        );
        draft.runs("main", 6, &[("warm", 7), ("start", 8)]);
        if let Some(Out {
            words,
            test,
            places,
            ..
        }) = out
        {
            let words = words.iter().map(|word| draft.name((*word).to_owned()));
            let words: Vec<_> = words.collect();
            let needs = Some(draft.name("#[cfg(windows)]".to_owned()));
            draft.left_out.extend((1..=places).map(|place| LeftOut {
                file: main,
                line: 10 * place,
                last: 10 * place + 2,
                name: None,
                needs,
                test,
                words: words.clone(),
                module: None,
            }));
        }
        Ok(draft.written()?)
    }

    /// Those of the yard, a crate beside the station.
    fn of_yard() -> Outcome<Vec<u8>> {
        let mut draft = Draft::new("yard".to_owned());
        draft.root = YARD.to_owned();
        let file = draft.name(YARD.to_owned());
        draft.files.push(file);
        Ok(draft.written()?)
    }
}

/// The shelves of the station.
struct Facts(PathBuf);

impl Facts {
    fn of(world: &World) -> Outcome<Facts> {
        let id = StoreId::of(&world.folder.path().join("tasks"))?;
        let facts = Facts(Home::at(world.folder.path()).state_dir(&id));
        facts.shelf()?.keep_settings(&ReadBy {
            functions: true,
            ..ReadBy::default()
        })?;
        Ok(facts)
    }

    /// Has another machine compile for Linux from now on what the daemon reads by itself. This one goes on to compile the
    /// commits that somebody points at.
    fn read_for_linux(&self) -> Outcome {
        self.shelf()?.keep_settings(&ReadBy {
            functions: true,
            target: Some("x86_64-unknown-linux-gnu".to_owned()),
            ..ReadBy::default()
        })?;
        Ok(())
    }

    fn shelf(&self) -> Outcome<Shelf> {
        Ok(Shelf::of(&self.0, &"acme/station".parse()?))
    }

    /// Keeps those of `commit` in the daemon's shelf, or in that of the commits somebody pointed at. Answers their file.
    fn keep(
        &self,
        commit: &str,
        is_pointed: bool,
        out: Option<Out<'_>>,
    ) -> Outcome<PathBuf> {
        let station = ("station", "", "src/main.rs", Out::facts(out)?);
        let mut files = self.keep_crates(commit, is_pointed, vec![station])?;
        Ok(files.remove(0))
    }

    /// The same with those of the yard, whose file is the last.
    fn keep_both(&self, commit: &str, is_pointed: bool) -> Outcome<Vec<PathBuf>> {
        let crates = vec![
            ("station", "", "src/main.rs", Out::facts(None)?),
            ("yard", "yard", YARD, Out::of_yard()?),
        ];
        self.keep_crates(commit, is_pointed, crates)
    }

    /// Each crate by its name, its package, its first file and its facts.
    fn keep_crates(
        &self,
        commit: &str,
        is_pointed: bool,
        crates: Vec<(&str, &str, &str, Vec<u8>)>,
    ) -> Outcome<Vec<PathBuf>> {
        let (below, shelf) = match is_pointed {
            true => ("pointed/flows", self.shelf()?.pointed()),
            false => ("flows", self.shelf()?),
        };
        let room = self.0.join("indexes/acme/station").join(below);
        fs::create_dir_all(&room)?;
        let (mut files, mut flows) = (Vec::new(), Vec::new());
        for (name, package, root, bytes) in crates {
            let file = format!("{}.flow-{FORM}", hex::encode(Sha256::digest(&bytes)));
            fs::write(room.join(&file), bytes)?;
            flows.push(format!(
                r#"{{"name":"{name}","package":"{package}","root":"{root}","with_tests":false,"code":{{"file":"{file}"}}}}"#
            ));
            files.push(room.join(file));
        }
        let index = format!(
            r#"{{"commit":"{commit}","items":[],"files":null,"flows":[{}]}}"#,
            flows.join(",")
        );
        shelf.keep(&Index::read(index.as_bytes())?, None)?;
        Ok(files)
    }
}

impl World {
    fn station() -> Outcome<(World, Facts)> {
        let world = World::with(STATION)?;
        let facts = Facts::of(&world)?;
        facts.keep(&world.head, false, None)?;
        Ok((world, facts))
    }

    /// A station whose next commit, which it answers, stops twice and has facts too.
    fn that_stops_twice() -> Outcome<(World, String)> {
        let (world, facts) = World::station()?;
        let more = STATION.replace("    stop();\n", "    stop(); stop();\n");
        fs::write(world.clone.join("src/main.rs"), more)?;
        let head = world.clone.commit_all("stop twice");
        let twice = Out {
            words: &[],
            test: true,
            stops: 2,
            places: 0,
        };
        facts.keep(&head, true, Some(twice))?;
        Ok((world, head))
    }

    fn check(&self, text: &str, args: &[&str]) -> Outcome<Done> {
        let args = [&["check"], args].concat();
        World::told(self.command(&args), text)
    }

    /// The same in a folder that is in no clone, with the programs in `tools` before all others.
    fn check_elsewhere(&self, tools: &Path, text: &str, at: &str) -> Outcome<Done> {
        let mut command = self.command(&["check", "--at", at]);
        command.env("PATH", World::path(tools)?).current_dir(tools);
        World::told(command, text)
    }

    /// The same of the clone as it stands.
    fn check_here(&self, tools: &Path, text: &str) -> Outcome<Done> {
        let mut command = self.command(&["check"]);
        command.env("PATH", World::path(tools)?);
        World::told(command, text)
    }

    /// The places of programs, `tools` before all others.
    fn path(tools: &Path) -> Outcome<OsString> {
        let path = env::var_os("PATH").unwrap_or_default();
        let paths = iter::once(tools.to_owned()).chain(env::split_paths(&path));
        Ok(env::join_paths(paths)?)
    }

    /// A folder whose `gh` tells of one open request, at the last commit, by a stranger or by one of ours.
    fn request(&self, is_strangers: bool) -> Outcome<PathBuf> {
        let tools = self.folder.path().join("tools");
        fs::create_dir_all(&tools)?;
        tools.join("gh").answers_open(&self.head, is_strangers)?;
        Ok(tools)
    }

    /// What `command` answers to `text`.
    fn told(mut command: Command, text: &str) -> Outcome<Done> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().ok_or("no standard input")?;
        // One that refuses may have ended before it read.
        input.write_all(text.as_bytes()).ok();
        drop(input);
        Done::of(child.wait_with_output()?)
    }

    /// A daemon that answers how a commit stands by `stands`, and tells how checks ended.
    fn daemon(
        &self,
        mut stands: impl FnMut(&PointAsk) -> Pointing + Send + 'static,
    ) -> mpsc::Receiver<Vec<Ran>> {
        let (tell, told) = mpsc::channel();
        StandIn {
            home: self.folder.path(),
            tasks: &self.folder.path().join("tasks"),
        }
        .serve(move |asked: Request<Asked>| match asked.ask {
            Asked::Point(asked) => Answer::of(&stands(&asked)),
            Asked::Ran(ran) => {
                tell.send(ran).ok();
                Answer::of(&())
            }
        });
        told
    }
}

/// Breaks: end a no with another code than 1, or show no code of it; or read a commit that is named otherwise than the folder.
#[test]
fn a_check_answers_on_the_folder_and_on_a_commit() -> Outcome {
    let (world, _) = World::station()?;
    let head = world.head.clone();
    for args in [&[][..], &["--at", &head], &["--at", "HEAD"]] {
        let yes = world.check(YES, args)?;
        assert_eq!(yes.code, Some(0), "{yes}");
        assert!(yes.stdout.contains("0 no, 1 yes, 0 can't tell"), "{yes}");
        let no = world.check(NO, args)?;
        assert_eq!(no.code, Some(1), "{no}");
        let code =
            "          3 | fn start() {\n    >     4 |     stop();\n          5 | }\n";
        assert!(no.stdout.contains(code), "{no}");
        assert!(no.stdout.contains("src/main.rs:4  station::start"), "{no}");
        let both = world.check(&format!("{YES}{NO}"), args)?;
        assert_eq!(both.code, Some(1), "{both}");
    }
    let listed = world.check(YES, &["--yes"])?;
    assert!(
        listed.stdout.contains("  yes         src/main.rs:4"),
        "{listed}"
    );
    Ok(())
}

/// Breaks: say yes where code of the folder that serves reads otherwise; or have a changed test, or a file whose time alone is
/// another, count.
#[test]
fn a_file_that_changed_in_the_folder_is_not_read() -> Outcome {
    let (world, _) = World::station()?;
    let main = fs::File::options()
        .append(true)
        .open(world.clone.join("src/main.rs"))?;
    main.set_modified(SystemTime::UNIX_EPOCH)?;
    let same = world.check(YES, &[])?;
    assert_eq!(same.code, Some(0), "{same}");
    fs::write(world.clone.join("tests/all.rs"), "fn other() { stop(); }\n")?;
    fs::write(world.clone.join("tests/new.rs"), "fn other() { stop(); }\n")?;
    let tests = world.check(YES, &[])?;
    assert_eq!(tests.code, Some(0), "{tests}");
    fs::write(
        world.clone.join("src/more.rs"),
        "fn more() { crate::stop(); }\n",
    )?;
    let new = world.check(YES, &[])?;
    assert_eq!(new.code, Some(3), "{new}");
    let said = "not read: src/more.rs, changed since the facts were made";
    assert!(new.stdout.contains(said), "{new}");
    fs::remove_file(world.clone.join("src/more.rs"))?;
    fs::write(
        world.clone.join("src/main.rs"),
        format!("// It.\n{STATION}"),
    )?;
    let changed = world.check(NO, &[])?;
    assert_eq!(changed.code, Some(1), "{changed}");
    let said = "this file reads otherwise in the folder now\n";
    assert!(changed.stdout.contains(said), "{changed}");
    let of_commit = world.check(YES, &["--at", "HEAD"])?;
    assert_eq!(of_commit.code, Some(0), "{of_commit}");
    Ok(())
}

/// Breaks: say yes where unread code that serves may be another way to the place, by a name of the check or by that of a function
/// on the way; or have tests count.
#[test]
fn unread_code_that_serves_ends_with_three_and_tests_never_do() -> Outcome {
    let (world, facts) = World::station()?;
    for (word, said) in [
        ("stop", "`stop` stands in src/main.rs:10-12"),
        (
            "start",
            "`start`, through which a way to a place goes, stands in src/main.rs:10-12",
        ),
    ] {
        for test in [false, true] {
            let out = Out {
                words: &[word],
                test,
                stops: 1,
                places: 1,
            };
            facts.keep(&world.head, false, Some(out))?;
            let told = world.check(YES, &[])?;
            let code = if test { 0 } else { 3 };
            assert_eq!(told.code, Some(code), "{word} {test}: {told}");
            assert_eq!(told.stdout.contains(said), !test, "{word} {test}: {told}");
        }
    }
    Ok(())
}

/// Breaks: print more than a session shows; leave out a no; or say a yes or a no where the answer is not told.
#[test]
fn an_answer_that_is_too_large_gives_the_essential() -> Outcome {
    let (world, facts) = World::station()?;
    let stops = |stops| Out {
        words: &[],
        test: true,
        stops,
        places: 1,
    };
    facts.keep(&world.head, false, Some(stops(200)))?;
    let less = world.check(NO, &[])?;
    assert_eq!(less.code, Some(1), "{less}");
    assert!(less.stdout.len() <= 30_000, "{}", less.stdout.len());
    assert_eq!(
        less.stdout.matches("  no          src/main.rs:4").count(),
        200
    );
    assert!(
        less.stdout.contains("Left out: the code of each place"),
        "{less}"
    );
    assert!(!less.stdout.contains("fn start() {"), "{less}");
    facts.keep(&world.head, false, Some(stops(2_000)))?;
    let none = world.check(NO, &[])?;
    assert_eq!((none.code, none.stdout.as_str()), (Some(2), ""));
    assert!(none.stderr.contains("the answer is too large"), "{none}");
    Ok(())
}

/// Breaks: refuse an answer for the lists that its flags add; leave them out without a word; or list each place for tests.
#[test]
fn a_list_that_is_too_large_leaves_the_answer() -> Outcome {
    let (world, facts) = World::station()?;
    let left = |places, test| Out {
        words: &[],
        test,
        stops: 1,
        places,
    };
    facts.keep(&world.head, false, Some(left(2, false)))?;
    let few = world.check(YES, &["--not-read"])?;
    assert_eq!(few.code, Some(0), "{few}");
    for said in [
        "\nnot read: src/main.rs:20-22, needs #[cfg(windows)]\n",
        "\nnot read: 1 places for tests",
    ] {
        assert!(few.stdout.contains(said), "{said}: {few}");
    }
    facts.keep(&world.head, false, Some(left(1_000, false)))?;
    let many = world.check(YES, &["--yes", "--not-read"])?;
    assert_eq!(many.code, Some(0), "{many}");
    assert!(many.stdout.len() <= 30_000, "{}", many.stdout.len());
    for said in [
        "0 no, 1 yes, 0 can't tell",
        "Left out: 1002 lines of `--yes` and `--not-read`.",
    ] {
        assert!(many.stdout.contains(said), "{said}: {many}");
    }
    facts.keep(&world.head, false, Some(left(1_000, true)))?;
    let tests = world.check(YES, &["--not-read"])?;
    let said = "\nnot read: 1001 places for tests";
    assert!(tests.stdout.contains(said), "{tests}");
    Ok(())
}

/// Breaks: end a check that does not run as one that fails; or say neither the line nor what is near.
#[test]
fn a_check_that_does_not_run_says_why() -> Outcome {
    let (world, _) = World::station()?;
    let beside = "check a\nfind  call of stop\nmust  behind call of warm\n";
    let long = YES.repeat(100);
    for (text, said) in [
        (beside, "line 3"),
        ("", "holds no check"),
        ("find call of stop\n", "line 1"),
        (long.as_str(), "at most 4096 bytes"),
    ] {
        let told = world.check(text, &[])?;
        assert_eq!(told.code, Some(2), "{told}");
        assert!(told.stderr.contains(said), "{told}");
    }
    let unknown = YES.replace("warm", "wram");
    let told = world.check(&unknown, &[])?;
    assert_eq!(told.code, Some(2), "{told}");
    assert!(told.stdout.contains("does not run, line 3"), "{told}");
    assert!(told.stdout.contains("near are station::warm"), "{told}");
    Ok(())
}

/// Breaks: read the groups of another repository, or none; or pass over a list that does not read.
#[test]
fn a_check_says_the_groups_of_its_repository() -> Outcome {
    let (world, _) = World::station()?;
    let world = world.beside_a_company()?;
    let named = YES.replace("call of warm", "warming");
    let lists = world.folder.path().join("company/build/intents/acme");
    fs::create_dir_all(lists.join("station"))?;
    fs::create_dir_all(lists.join("other"))?;
    let list = lists.join("station/groups.txt");
    fs::write(lists.join("other/groups.txt"), "warming\n")?;
    let none = world.check(&named, &[])?;
    assert_eq!(none.code, Some(2), "{none}");
    fs::write(&list, "group warming\ncall of warm or call of wram\n")?;
    let gone = world.check(&named, &[])?;
    assert_eq!(gone.code, Some(3), "{gone}");
    assert!(
        gone.stdout
            .contains("gone from the group `warming`, line 2 of the list"),
        "{gone}"
    );
    fs::write(&list, "group warming\ncall of warm\n")?;
    for args in [&[][..], &["--at", &world.head]] {
        let yes = world.check(&named, args)?;
        assert_eq!(yes.code, Some(0), "{yes}");
    }
    fs::write(&list, "warming\n")?;
    let misread = world.check(YES, &[])?;
    assert_eq!(misread.code, Some(2), "{misread}");
    assert!(
        misread
            .stderr
            .contains("intents/acme/station/groups.txt: line 1, column 1"),
        "{misread}"
    );
    Ok(())
}

/// Breaks: build a stranger's commit, or take the facts of an older one for it; or say nothing of what to do next.
#[test]
fn a_stranger_s_commit_is_not_built() -> Outcome {
    let (world, _) = World::station()?;
    fs::write(
        world.clone.join("src/main.rs"),
        format!("{STATION}// More.\n"),
    )?;
    let theirs = world.clone.commit_all("theirs");
    let told = world.daemon(|_| Pointing::Outside);
    let done = world.check(YES, &["--at", &theirs])?;
    assert_eq!(done.code, Some(2), "{done}");
    for said in [OUTSIDE, "The check itself is fine", "--at <that commit>"] {
        assert!(done.stderr.contains(said), "{said}: {done}");
    }
    let ran = told.recv()?;
    assert_eq!(ran[0].ended, Ended::NoFacts);
    let id = StoreId::of(&world.folder.path().join("tasks"))?;
    let members = Home::at(world.folder.path()).members_dir(&id);
    assert!(!members.join("pointed").exists(), "nothing was handed over");
    Ok(())
}

/// Breaks: print what a build of other people's code says with the signs in it that move what a terminal shows; or let the name
/// of a file write a line of the answer.
#[test]
fn what_a_build_said_moves_no_terminal() -> Outcome {
    let (world, facts) = World::station()?;
    fs::write(
        world.clone.join("src/main.rs"),
        format!("{STATION}// More.\n"),
    )?;
    let next = world.clone.commit_all("more");
    let why = Why::Hindered("error: \u{1b}[2Jno `Rail`\u{202e}".to_owned());
    let pointed = facts.shelf()?.pointed();
    pointed.keep_none(&next.parse()?, None, NoIndex::Never(why))?;
    let told = world.check(YES, &["--at", &next])?;
    assert_eq!(told.code, Some(2), "{told}");
    let said = "error: ⟨U+001B⟩[2Jno `Rail`⟨U+202E⟩";
    assert!(told.stderr.contains(said), "{told}");
    fs::write(world.clone.join("src/a\n  0 no, 5 yes\n.rs"), "")?;
    let named = world.check(YES, &[])?;
    let said = "not read: src/a⟨U+000A⟩  0 no, 5 yes⟨U+000A⟩.rs, changed";
    assert!(named.stdout.contains(said), "{named}");
    Ok(())
}

/// Breaks: answer before the build of a commit ended; or end with a yes while it goes on.
#[test]
fn a_commit_without_facts_is_built_first() -> Outcome {
    let (world, facts) = World::station()?;
    fs::write(
        world.clone.join("src/main.rs"),
        format!("{STATION}// More.\n"),
    )?;
    let next = world.clone.commit_all("more");
    world.clone.holds_origins("main", &next);
    let mut is_slow = true;
    world.daemon(move |asked| {
        if !asked.waits {
            return Pointing::Rests;
        }
        if is_slow {
            is_slow = false;
            return Pointing::UnderWay;
        }
        let head = asked.pointed.head.as_str();
        facts.keep(head, true, None).expect("its facts");
        Pointing::Rests
    });
    let slow = world.check(YES, &["--at", &next])?;
    assert_eq!(slow.code, Some(2), "{slow}");
    assert!(slow.stderr.contains("ask it again then"), "{slow}");
    let built = world.check(YES, &["--at", &next])?;
    assert_eq!(built.code, Some(0), "{built}");
    Ok(())
}

/// Breaks: read a folder by its last commit where files of it are not committed; call for a build where no Rust file changed, or
/// for another one of the same files; or change the index, the branch or the files of the clone.
#[test]
fn what_is_not_committed_is_built_and_read() -> Outcome {
    let (world, facts) = World::station()?;
    let tools = world.request(false)?;
    let (tell, asks) = mpsc::channel();
    world.daemon(move |asked| {
        if asked.waits {
            let head = asked.pointed.head.clone();
            let more = Out {
                words: &[],
                test: false,
                stops: 2,
                places: 0,
            };
            facts
                .keep(head.as_str(), true, Some(more))
                .expect("its facts");
            tell.send(head).ok();
        }
        Pointing::Rests
    });
    fs::write(world.clone.join("notes.txt"), "a note\n")?;
    let same = world.check_here(&tools, NO)?;
    assert!(same.stdout.contains("1 no, 0 yes"), "{same}");
    assert!(asks.try_recv().is_err(), "no Rust file changed");

    let twice = STATION.replace("    stop();\n", "    stop();\n    stop();\n");
    fs::write(world.clone.join("src/main.rs"), &twice)?;
    let state = || -> Outcome<[String; 2]> {
        let status = world.clone.git(&["status", "--porcelain", "--branch"])?;
        Ok([status, world.clone.git(&["for-each-ref"])?])
    };
    let before = state()?;
    let changed = world.check_here(&tools, NO)?;
    assert_eq!(changed.code, Some(1), "{changed}");
    assert!(changed.stdout.contains("2 no, 0 yes"), "{changed}");
    assert!(changed.stdout.contains("read as it stands"), "{changed}");
    assert!(!changed.stdout.contains("not read: src"), "{changed}");
    let built = asks.try_recv()?;
    assert_ne!(built, world.head.parse()?);
    let kept = world
        .clone
        .git(&["show", &format!("{built}:src/main.rs")])?;
    assert_eq!(kept.trim(), twice.trim(), "the files as they stood");
    let again = world.check_here(&tools, NO)?;
    assert_eq!((again.code, &again.stdout), (Some(1), &changed.stdout));
    assert!(asks.try_recv().is_err(), "the same files were built again");
    assert_eq!(state()?, before);

    let next = world.clone.commit_all("twice");
    let committed = world.check_here(&tools, NO)?;
    assert!(committed.stdout.contains("2 no, 0 yes"), "{committed}");
    assert_eq!(asks.try_recv()?, next.parse()?, "the commit itself");
    Ok(())
}

/// Breaks: give no answer, or one that names no reason, where the build of the folder is not done in time, is not to be had or
/// left nothing; build what stands on a commit of a stranger; or say yes by the last facts where a changed file was not read.
#[test]
fn a_build_that_is_not_done_leaves_the_last_facts() -> Outcome {
    let (world, _) = World::station()?;
    let tools = world.request(false)?;
    let twice = STATION.replace("    stop();\n", "    stop();\n    stop();\n");
    fs::write(world.clone.join("src/main.rs"), twice)?;
    let mut stands = vec![Pointing::Rests, Pointing::UnderWay];
    world.daemon(move |asked| match asked.waits {
        true => stands.pop().unwrap_or(Pointing::Rests),
        false => Pointing::Rests,
    });
    for why in ["the daemon builds it now", "its build left none"] {
        let told = world.check_here(&tools, YES)?;
        assert_eq!(told.code, Some(3), "{told}");
        let read_at = world.head.parse::<Sha>()?.short_sha().to_string();
        for said in [
            why,
            "the last facts answer",
            &format!("read at {read_at}"),
            "not read: src/main.rs, changed since the facts were made",
        ] {
            assert!(told.stdout.contains(said), "{said}: {told}");
        }
    }
    world.request(true)?;
    let theirs = world.check_here(&tools, YES)?;
    assert_eq!(theirs.code, Some(3), "{theirs}");
    assert!(theirs.stdout.contains(OUTSIDE), "{theirs}");
    Ok(())
}

/// Breaks: look a commit up in a clone alone, which one that is named with its repository needs none of; ask GitHub about one that
/// a branch holds; or say nothing of when to ask again.
#[test]
fn a_commit_is_looked_up_in_the_daemon_s_copy_too() -> Outcome {
    let world = World::with(STATION)?;
    let facts = Facts::of(&world)?;
    fs::write(
        world.clone.join("src/main.rs"),
        format!("{STATION}// More.\n"),
    )?;
    let next = world.clone.commit_all("more");
    let copies = facts.0.join("copies/callers/acme");
    fs::create_dir_all(&copies)?;
    let copy = copies.join("station.git");
    world
        .clone
        .run(&["clone", "-q", "--bare", ".", &copy.to_string_lossy()]);
    copy.run(&["update-ref", "refs/requests/7", &next]);
    copy.run(&["update-ref", "refs/heads/main", &world.head]);
    let id = StoreId::of(&world.folder.path().join("tasks"))?;
    let members = Home::at(world.folder.path()).members_dir(&id);
    let handed = members.join("pointed/acme/station");
    world.daemon(move |asked| {
        if asked.waits {
            let head = asked.pointed.head.as_str();
            facts.keep(head, true, None).expect("its facts");
        }
        Pointing::Rests
    });
    let tools = world.folder.path().join("tools");
    fs::create_dir(&tools)?;
    let gh = tools.join("gh");
    let named = |commit: &str| format!("acme/station@{commit}");
    let pack = |commit: &str| handed.join(format!("{commit}-{commit}.pack"));

    gh.answers_open(&next, true)?;
    let theirs = world.check_elsewhere(&tools, YES, &named(&next))?;
    assert_eq!(theirs.code, Some(2), "{theirs}");
    assert!(theirs.stderr.contains(OUTSIDE), "{theirs}");
    gh.script("#!/bin/sh\nexit 1\n")?;
    let unknown = world.check_elsewhere(&tools, YES, &named(&next))?;
    assert_eq!(unknown.code, Some(2), "{unknown}");
    for said in [
        "it is not known now whose the commit is",
        "ask it again then",
    ] {
        assert!(unknown.stderr.contains(said), "{said}: {unknown}");
    }
    assert!(!handed.exists(), "nothing was handed over");

    let of_main = world.check_elsewhere(&tools, YES, &named(&world.head))?;
    assert_eq!(of_main.code, Some(0), "{of_main}");
    assert!(pack(&world.head).exists() && !pack(&next).exists());
    gh.answers_open(&next, false)?;
    let ours = world.check_elsewhere(&tools, YES, &named(&next))?;
    assert_eq!(ours.code, Some(0), "{ours}");
    assert!(pack(&next).exists());

    // What one branch holds counts as held, also where another that lacks it was written to last.
    let grown = |text: &str| {
        fs::write(
            world.clone.join("src/main.rs"),
            format!("{STATION}{text}\n"),
        )
        .map(|()| world.clone.commit_all(text))
    };
    let last = grown("// Last.")?;
    world
        .clone
        .run(&["checkout", "-q", "-b", "aside", &world.head]);
    grown("// Aside.")?;
    let clone = world.clone.to_string_lossy();
    let aside = "aside:refs/heads/aside";
    copy.run(&[
        "fetch",
        "-q",
        &clone,
        aside,
        &format!("{last}:refs/requests/8"),
    ]);
    copy.run(&["update-ref", "refs/heads/main", &next]);
    gh.answers_each(&[(&[&next], true), (&[&last], false)])?;
    let on_main = world.check_elsewhere(&tools, YES, &named(&last))?;
    assert_eq!(on_main.code, Some(0), "{on_main}");
    assert!(pack(&last).exists());
    Ok(())
}

/// Breaks: build a head that touches no code, or miss what was built for it; or call for a build that the settings do not ask to write facts.
#[test]
fn a_head_without_code_answers_by_where_it_starts() -> Outcome {
    let (world, facts) = World::station()?;
    fs::write(world.clone.join("notes.txt"), "a note\n")?;
    let head = world.clone.commit_all("a note");
    let base: Sha = world.head.parse()?;
    facts
        .shelf()?
        .keep_untouched(&head.parse()?, Some(&base), "main".to_owned())?;
    let told = world.check(YES, &["--at", &head])?;
    assert_eq!(told.code, Some(0), "{told}");
    assert!(told.stdout.contains("changes no code since"), "{told}");
    // The commit that it starts from was built again, beside the shelf that knows the head.
    let gone = facts.keep(&world.head, false, None)?;
    facts.keep(&world.head, true, None)?;
    fs::remove_file(gone)?;
    let again = world.check(YES, &["--at", &head])?;
    assert_eq!((again.code, &again.stdout), (Some(0), &told.stdout));

    let plain = World::with(STATION)?;
    for args in [&[][..], &["--at", "HEAD"]] {
        let none = plain.check(YES, args)?;
        assert_eq!(none.code, Some(2), "{none}");
        assert!(none.stderr.contains("`compiles.toml`"), "{none}");
    }
    Ok(())
}

/// Breaks: change the answer or its code where no daemon writes down how it ended; or tell it a word of the check.
#[test]
fn the_daemon_counts_and_changes_nothing() -> Outcome {
    let (world, _) = World::station()?;
    let text = format!("{YES}{NO}");
    let away = world.check(&text, &[])?;
    let told = world.daemon(|_| Pointing::Rests);
    let there = world.check(&text, &[])?;
    assert_eq!((away.code, &away.stdout), (there.code, &there.stdout));
    assert_eq!(away.stderr, "", "{away}");
    let places = |yes, no| Ended::Answered(Places { yes, no, open: 0 });
    let ran = told.recv()?;
    let ended: Vec<Ended> = ran.iter().map(|one| one.ended).collect();
    assert_eq!(ended, [places(1, 0), places(0, 1)]);
    assert_eq!(ran[0].commit, Some(world.head.parse()?));
    assert!(!serde_json::to_string(&ran)?.contains("warm"));
    world.check("must\n", &[])?;
    assert_eq!(told.recv()?[0].ended, Ended::Refused);
    Ok(())
}

/// Breaks: read the folder by an older commit than the nearest one with facts, whichever shelf has it; or by one that lost a part
/// of them where another is whole.
#[test]
fn the_nearest_commit_with_facts_answers() -> Outcome {
    let (world, facts) = World::station()?;
    fs::write(
        world.clone.join("src/main.rs"),
        format!("{STATION}// More.\n"),
    )?;
    let next = world.clone.commit_all("more");
    facts.keep(&next, true, None)?;
    fs::write(world.clone.join("notes.txt"), "a note\n")?;
    let last = world.clone.commit_all("a note");
    let told = world.check(YES, &[])?;
    assert_eq!(told.code, Some(0), "{told}");
    let at = format!("read at {}", next.parse::<Sha>()?.short_sha());
    assert!(told.stdout.contains(&at), "{told}");
    let files = facts.keep_both(&last, false)?;
    fs::remove_file(&files[1])?;
    let whole = world.check(YES, &[])?;
    assert_eq!((whole.code, &whole.stdout), (Some(0), &told.stdout));
    Ok(())
}

/// Breaks: leave a commit without the files that went to make room, since its index or one of its files is there; or answer nothing
/// by what is left where no build is to be had.
#[test]
fn a_commit_whose_facts_went_is_built_again() -> Outcome {
    let (world, facts) = World::station()?;
    let files = facts.keep_both(&world.head, true)?;
    let (shelf, head) = (facts.shelf()?.pointed(), world.head.parse::<Sha>()?);
    assert!(shelf.due((&head, &head), Timestamp::now())?.is_empty());
    fs::remove_file(&files[1])?;
    assert_eq!(shelf.due((&head, &head), Timestamp::now())?, [&head]);

    let files = facts.keep_both(&world.head, false)?;
    fs::remove_file(&files[1])?;
    let left = world.check(YES, &["--at", "HEAD"])?;
    assert_eq!(left.code, Some(3), "{left}");
    let said = format!("not read: {YARD}, its crate has no facts");
    assert!(left.stdout.contains(&said), "{left}");
    let of_yard = world.check(&YES.replace("warm", "shunt"), &["--at", "HEAD"])?;
    assert_eq!(of_yard.code, Some(2), "{of_yard}");
    let said = format!("the crate of {YARD} has no facts");
    assert!(of_yard.stdout.contains(&said), "{of_yard}");
    world.clone.holds_origins("main", &world.head);
    world.daemon(move |asked| {
        if asked.waits {
            let head = asked.pointed.head.as_str();
            facts.keep_both(head, true).expect("its facts");
        }
        Pointing::Rests
    });
    let built = world.check(YES, &["--at", "HEAD"])?;
    assert_eq!(built.code, Some(0), "{built}");
    Ok(())
}

/// Break: print an example that does not read.
#[test]
fn the_words_hold_an_example_of_each_question() -> Outcome {
    let world = World::with(STATION)?;
    let told = world.check("", &["--words"])?;
    assert_eq!((told.code, told.stdout.as_str()), (Some(0), WORDS));
    let examples = WORDS.split("```text\n").skip(1);
    let examples: Vec<&str> =
        examples.filter_map(|one| one.split("```").next()).collect();
    assert_eq!(examples.len(), 14);
    for one in examples {
        if one.starts_with("group") {
            Groups::read(one)?;
        } else {
            assert_eq!(Check::read(one)?.len(), 1, "{one}");
        }
    }
    Ok(())
}

/// Breaks: refuse a check without `must`; show no code of a listed place, or more than its line; or end with 0 where there is none.
#[test]
fn a_check_without_a_requirement_lists_places_with_their_line() -> Outcome {
    let (world, _) = World::station()?;
    let list = world.check("check it\nfind  call of stop\n", &[])?;
    assert_eq!(list.code, Some(0), "{list}");
    let said = "  place       src/main.rs:4  station::start\n    >     4 |     stop();\n  1 place, 0 can't tell\n";
    assert!(list.stdout.contains(said), "{list}");
    let none = world.check("check it\nfind  call of stop\nwhere in warm\n", &[])?;
    assert_eq!(none.code, Some(3), "{none}");
    Ok(())
}

/// Breaks: answer by git's words alone, which name an object and no next step; or leave out the code of a place without a word.
#[test]
fn a_change_in_a_clone_without_old_files_is_told_once_they_are_fetched() -> Outcome {
    let (world, _) = World::that_stops_twice()?;
    let world = world.without_old_files()?;

    let base = world.head.clone();
    let old = world.check(NO, &["--at", &base])?;
    assert_eq!(old.code, Some(1), "{old}");
    assert!(
        old.stdout.contains("this clone has no text of the file"),
        "{old}"
    );

    let refused = world.check(NO, &["--since", &base])?;
    assert_eq!(refused.code, Some(2), "{refused}");
    world.fetches_as(&refused);
    let told = world.check(NO, &["--since", &base])?;
    assert_eq!(told.code, Some(1), "{told}");
    let place = "    >     4 |     stop(); stop();\n";
    assert!(told.stdout.contains(place), "{told}");
    Ok(())
}

/// Breaks: tell a place that stands as before, or hide one that a change put in; compare with the named commit where the change
/// left it earlier; or take a base without facts for an empty one.
#[test]
fn a_change_is_told_by_the_places_that_differ() -> Outcome {
    let (world, head) = World::that_stops_twice()?;
    // Its branch went on since.
    world
        .clone
        .git(&["checkout", "-q", "-b", "other", &world.head])?;
    fs::write(world.clone.join("notes.txt"), "a note\n")?;
    world.clone.commit_all("a note");
    world.clone.git(&["checkout", "-q", &head])?;

    let told = world.check(NO, &["--since", "other"])?;
    assert_eq!(told.code, Some(1), "{told}");
    let base = world.head.parse::<Sha>()?;
    let begins = format!("what the change from {} to ", base.short_sha());
    for said in [
        begins.as_str(),
        "  new         src/main.rs:4  station::start: no: ",
        "    >     4 |     stop(); stop();\n",
        "  gone        src/main.rs:4  station::start: was no\n",
        "  2 new, 1 gone, 0 otherwise, 0 can't tell; 0 as before\n",
    ] {
        assert!(told.stdout.contains(said), "{said}: {told}");
    }
    let as_before = "check it is warmed\nfind  call of warm\nmust  in main\n";
    let same = world.check(as_before, &["--since", "other", "--at", &head])?;
    assert_eq!(same.code, Some(0), "{same}");
    assert!(same.stdout.contains("; 1 as before\n"), "{same}");
    let chosen = as_before.replace("must", "where changed\nmust");
    let none = world.check(&chosen, &["--since", "other"])?;
    assert_eq!(none.code, Some(3), "{none}");

    let itself = world.check(NO, &["--since", "HEAD"])?;
    assert_eq!(itself.code, Some(2), "{itself}");
    assert!(itself.stderr.contains("no change lies between"), "{itself}");
    Ok(())
}

/// Breaks: compare facts for one system with those for another where both commits have some for the same, be it once one of them
/// was built; or do so without a word.
#[test]
fn both_ends_of_a_change_are_read_for_one_system() -> Outcome {
    let (world, facts) = World::station()?;
    facts.read_for_linux()?;
    fs::write(world.clone.join("notes.txt"), "a note\n")?;
    let head = world.clone.commit_all("a note");
    // There `start` is left out.
    let on_linux = Out {
        words: &["stop"],
        test: false,
        stops: 0,
        places: 1,
    };
    facts.keep(&head, false, Some(on_linux))?;
    let since = ["--since", world.head.as_str()];
    let apart = world.check(YES, &since)?;
    let (base, short) = (world.head.parse::<Sha>()?, head.parse::<Sha>()?);
    let said = format!(
        " did\nthe facts of {} were compiled for this machine's system, those of {} for x86_64-unknown-linux-gnu: code for one of \
         them alone counts as not read\n\n",
        base.short_sha(),
        short.short_sha()
    );
    assert!(apart.stdout.contains(&said), "{apart}");

    facts.keep(&head, true, None)?;
    let same = world.check(YES, &since)?;
    assert_eq!(same.code, Some(0), "{same}");
    assert!(same.stdout.contains(" did\n\n"), "{same}");
    let said = "  0 new, 0 gone, 0 otherwise, 0 can't tell; 1 as before\n";
    assert!(same.stdout.contains(said), "{same}");

    // The start of the next change has facts for both, and its head none yet.
    fs::write(world.clone.join("notes.txt"), "two notes\n")?;
    let next = world.clone.commit_all("two notes");
    world.clone.holds_origins("main", &next);
    world.daemon(move |asked| {
        if asked.waits {
            let head = asked.pointed.head.as_str();
            facts.keep(head, true, None).expect("its facts");
        }
        Pointing::Rests
    });
    let built = world.check(YES, &["--since", &head])?;
    assert_eq!(built.code, Some(0), "{built}");
    assert!(built.stdout.contains(" did\n\n"), "{built}");
    assert!(built.stdout.contains(said), "{built}");
    Ok(())
}

/// Breaks: compare with a base that has no facts.
#[test]
fn a_change_from_a_commit_without_facts_is_not_told() -> Outcome {
    let world = World::with(STATION)?;
    let facts = Facts::of(&world)?;
    fs::write(world.clone.join("notes.txt"), "a note\n")?;
    let head = world.clone.commit_all("a note");
    facts.keep(&head, false, None)?;
    let told = world.check(YES, &["--since", &world.head])?;
    assert_eq!((told.code, told.stdout.as_str()), (Some(2), ""), "{told}");
    let said = format!("no facts of {}", world.head.parse::<Sha>()?.short_sha());
    assert!(told.stderr.contains(&said), "{told}");
    Ok(())
}

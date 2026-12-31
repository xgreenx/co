//! A run that the program of another machine does, called as this machine calls it: real git on both sides, and a stand-in for the
//! program that makes the fence.

use std::{
    fs::{
        self,
        File,
    },
    io::{
        self,
        Write,
    },
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    sync::mpsc,
    thread,
    time::Duration,
};

use co_core::{
    Sha,
    System,
};
use co_fixtures::Program as _;
use co_run::{
    Carries,
    Job,
    Limit,
    Machine,
    Offers,
    Pack,
    Part,
    Reach,
    Runners,
    Server,
    Stays,
};
use nix::{
    sys::stat::Mode,
    unistd::mkfifo,
};
use tempfile::TempDir;

use super::{
    away::Outcome,
    pack::Repository as _,
};

/// Goes into the folder that the fence opens as the checkout, notes how it was called, and starts the command. The program of a
/// reading stands at its fixed path inside alone.
const FENCE: &str = r#"#!/bin/bash
printf '%s\n' "$*" > "${0%/*}/fenced"
while [ "$1" != -- ]; do
  [[ "$1 $3" != "--bind "*/checkout ]] || at=$2
  [[ "$1 $3" != "--ro-bind "*/reading/* ]] || own=$2
  shift
done
shift
cd "$at"
[ -z "$own" ] || { shift; exec "$own/co" "$@"; }
exec "$@"
"#;
/// The program that reads commits: its answer is what it was asked, and it prints what stands built.
const READS: &str = r#"#!/bin/bash
echo "$*" > "$5"
cat built 2> /dev/null
echo read >> built
"#;
/// The call: its input and output are those of the server's thread, which leaves its code in the third pipe. Its input
/// ends before it takes the code: the thread goes on to the next call then, and would hear this one's end in its place.
const CALL: &str = r#"#!/bin/bash
cat <&0 > "$1/in" &
cat "$1/out"
kill $! 2> /dev/null
wait $! 2> /dev/null
read -r code < "$1/code"
exit "$code"
"#;

/// The commit that the machine's program is built from.
pub(crate) const CO: &str = "3333333333333333333333333333333333333333";

/// A clone, and the machine that runs its commands.
pub(crate) struct World {
    top: TempDir,
    pub(crate) server: Server,
}

/// The files of a clone's commit.
struct Tree<'a>(&'a Path, Sha);

impl Carries for Tree<'_> {
    fn pack(&self, held: Option<&Sha>) -> Result<Pack, Stays> {
        let joined = self.0.with_file_name("joined");
        Pack::of(self.0, &self.1, held, &joined, &System::default())
    }
}

/// A log that does something at the first line which holds a word.
struct Hears<'a, F: FnOnce()> {
    log: &'a mut Vec<u8>,
    at: (&'static str, Option<F>),
}

impl<F: FnOnce()> Write for Hears<'_, F> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.log.extend_from_slice(bytes);
        let (word, does) = &mut self.at;
        if String::from_utf8_lossy(self.log).contains(*word)
            && let Some(does) = does.take()
        {
            does();
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl World {
    pub(crate) fn new() -> Outcome<World> {
        let top = tempfile::tempdir()?;
        let at = |name: &str| top.path().join(name);
        at("fence").script(FENCE)?;
        at("call").script(CALL)?;
        at("prepares").script("#!/bin/bash\nshift\nexec \"$@\"\n")?;
        fs::create_dir(at("clone"))?;
        fs::create_dir(at("home"))?;
        fs::write(at("events"), "oom 1\noom_kill 1\n")?;
        let own = at("home/programs").join(CO);
        fs::create_dir_all(&own)?;
        own.join("co").script(READS)?;
        fs::write(own.join("clippy"), "0123abcd\n")?;
        let server = Server {
            home: at("home"),
            fence: at("fence"),
            prepares: at("prepares"),
            program: at("home/programs").join(CO),
            foundry: at("foundry"),
            events: at("events"),
            longest: Duration::from_secs(30),
            says: Duration::from_millis(50),
        };
        let world = World { top, server };
        world
            .clone()
            .git(&["init", "--quiet", "--initial-branch=main"])?;
        world.clone().put(".gitignore", "built\n")?;
        world.clone().put("real/file", "here\n")?;
        Ok(world)
    }

    pub(crate) fn at(&self, name: &str) -> PathBuf {
        self.top.path().join(name)
    }

    fn clone(&self) -> PathBuf {
        self.at("clone")
    }

    /// The folder of a branch there, or what stands beside it.
    fn there(&self, name: &str) -> PathBuf {
        self.at("home/work/ada/loom").join(name)
    }

    /// The call to the machine, whose program answers one after another.
    pub(crate) fn call(&self) -> Outcome<Vec<String>> {
        let pipes = tempfile::tempdir_in(self.top.path())?.keep();
        for pipe in ["in", "out", "code"] {
            mkfifo(&pipes.join(pipe), Mode::S_IRWXU)?;
        }
        let words = [self.at("call"), pipes.clone()];
        let server = self.server.clone();
        thread::spawn(move || -> io::Result<()> {
            loop {
                let input = File::open(pipes.join("in"))?;
                let output = File::create(pipes.join("out"))?;
                let code = server.answers(input, output.into(), &System::default());
                fs::write(pipes.join("code"), format!("{code}\n"))?;
            }
        });
        Ok(words.map(|word| word.display().to_string()).into())
    }

    /// How the machine is called.
    fn machine(&self) -> Outcome<Machine> {
        Ok(Machine {
            call: Reach::Program(self.call()?),
            opens: Duration::from_secs(20),
            silent: Duration::from_secs(20),
            kept: 2_000_000,
        })
    }

    fn job(&self, branch: &str, command: &[&str], tree: &Sha) -> Outcome<Job> {
        Ok(Job {
            repo: "ada/loom".parse()?,
            commit: "1".repeat(40).parse()?,
            tree: tree.clone(),
            branch: branch.to_owned(),
            command: command.iter().map(|word| (*word).to_owned()).collect(),
            hosted: None,
            runners: Runners::default(),
        })
    }

    /// How `machine` ends `command` on all that stands in the clone, and the log.
    fn ends(
        &self,
        machine: &Machine,
        (branch, command): (&str, &[&str]),
        hears: (&'static str, impl FnOnce()),
    ) -> Outcome<(Result<i32, Stays>, String)> {
        let clone = self.clone();
        let tree = clone.tree()?;
        let job = self.job(branch, command, &tree)?;
        let mut log = Vec::new();
        let (word, does) = hears;
        let ended = machine.run(
            &job,
            &Tree(&clone, tree),
            &self.at("waits"),
            &mut [Part {
                command: &job.command,
                log: &mut Hears {
                    log: &mut log,
                    at: (word, Some(does)),
                },
                offers: &mut Offers::default(),
            }],
        );
        let ended = ended.and_then(|mut ends| ends.remove(0));
        let ended = ended.map(|ended| ended.code);
        Ok((ended, String::from_utf8(log)?))
    }

    fn runs(&self, branch: &str, script: &str) -> Outcome<(Result<i32, Stays>, String)> {
        let command = ["bash", "-c", script];
        self.ends(&self.machine()?, (branch, &command), ("", || {}))
    }

    /// What `script` prints on `branch`, where it passes.
    fn prints(&self, branch: &str, script: &str) -> Outcome<String> {
        let (ended, log) = self.runs(branch, script)?;
        assert_eq!(ended, Ok(0), "{log}");
        let own = log.lines().filter(|line| !line.starts_with("away: "));
        Ok(own.collect::<Vec<_>>().join(" "))
    }

    /// The branches whose runs added to what stands built in the folder of `branch`, to which this one adds itself.
    fn adds(&self, branch: &str) -> Outcome<String> {
        let script = format!("cat built 2> /dev/null; echo {branch} >> built");
        self.prints(branch, &script)
    }
}

/// Breaks: begin a new branch with nothing, with an old folder, or with one that a run has now; or lose what a branch built.
#[test]
fn a_branch_keeps_what_it_built_and_a_new_one_begins_with_the_last() -> Outcome {
    let world = World::new()?;
    assert_eq!(world.adds("main")?, "");
    assert_eq!(world.adds("one")?, "main");
    assert_eq!(world.adds("two")?, "main one");
    assert_eq!(world.adds("one")?, "main one");
    assert_eq!(world.adds("three")?, "main one one");
    let lock = File::open(world.there("three.lock"))?;
    lock.lock()?;
    assert_eq!(world.adds("four")?, "main one one");
    drop(lock);
    // A branch whose name is no folder's has one all the same.
    assert_eq!(world.adds("ada/x")?, "main one one four");
    assert!(!world.there("ada").exists());
    Ok(())
}

/// Break: copy the folder for each new branch to one place.
#[test]
fn branches_that_begin_at_once_each_get_a_whole_folder() -> Outcome {
    let world = World::new()?;
    let many = "mkdir built; for ((n = 0; n < 3000; n++)); do echo $n > built/$n; done";
    world.prints("main", many)?;
    let tree = world.clone().tree()?;
    let clone = world.clone();
    let machines = (0..4).map(|_| world.machine());
    let machines = machines.collect::<Outcome<Vec<_>>>()?;
    let jobs = (0..4).map(|n| world.job(&format!("new-{n}"), &["ls", "built"], &tree));
    let jobs = jobs.collect::<Outcome<Vec<_>>>()?;
    let counts: Vec<_> = thread::scope(|all| {
        let runs: Vec<_> = machines
            .iter()
            .zip(&jobs)
            .map(|(machine, job)| {
                let (files, waits) = (Tree(&clone, tree.clone()), world.at(&job.branch));
                all.spawn(move || {
                    let mut log = Vec::new();
                    let ended = machine.run(
                        job,
                        &files,
                        &waits,
                        &mut [Part {
                            command: &job.command,
                            log: &mut log,
                            offers: &mut Offers::default(),
                        }],
                    );
                    let own = String::from_utf8_lossy(&log).into_owned();
                    let built = own.lines().filter(|line| line.parse::<u16>().is_ok());
                    (ended.is_ok(), built.count())
                })
            })
            .collect();
        runs.into_iter().map(|run| run.join().ok()).collect()
    });
    assert_eq!(counts, vec![Some((true, 3000)); 4]);
    Ok(())
}

/// Breaks: let two runs into one folder; or be silent while one waits.
#[test]
fn a_run_waits_for_the_one_before_it_and_says_so() -> Outcome {
    let world = World::new()?;
    world.adds("main")?;
    let lock = File::open(world.there("main.lock"))?;
    lock.lock()?;
    let command = ["cat", "built"];
    let frees = ("waits for a place", move || drop(lock));
    let (ended, log) = world.ends(&world.machine()?, ("main", &command), frees)?;
    assert_eq!(ended, Ok(0));
    assert!(
        log.contains("1 before it") && log.contains("main\n"),
        "{log}"
    );
    Ok(())
}

/// Breaks: keep what an earlier run wrote, or a file that the commit no longer has; write through a link.
#[test]
fn a_run_has_the_files_of_its_commit_and_what_was_built() -> Outcome {
    let world = World::new()?;
    let clone = world.clone();
    clone.put("other/file", "here\n")?;
    world.prints(
        "main",
        "mkdir -p new/er; echo x | tee new/er/file stray built",
    )?;
    fs::remove_dir_all(clone.join("other"))?;
    symlink("real", clone.join("other"))?;
    let all = "find . -path ./.git -prune -o ! -type d -print | LC_ALL=C sort";
    let files = "./.gitignore ./built ./other ./real/file";
    assert_eq!(world.prints("main", all)?, files);
    fs::remove_file(clone.join("other"))?;
    clone.put("other/file", "again\n")?;
    assert_eq!(
        world.prints("main", "cat other/file real/file")?,
        "again here"
    );
    Ok(())
}

/// Breaks: give another code than the command's; call a limit a failure, a failure a limit, or a run that others left no memory
/// one that failed.
#[test]
fn the_end_of_a_run_says_what_ended_it() -> Outcome {
    let world = World::new()?;
    for (script, end) in [
        ("exit 3".to_owned(), Ok(3)),
        ("kill -KILL $$".to_owned(), Ok(137)),
        ("exit 253".to_owned(), Ok(254)),
        ("exit 255".to_owned(), Ok(254)),
    ] {
        assert_eq!(world.runs("main", &script)?.0, end, "{script}");
    }
    let events = world.server.events.display().to_string();
    let met = |counts: &str| format!("printf '{counts}' > '{events}'; exit 137");
    let (own, _) = world.runs("main", &met("oom 2\\noom_kill 2\\n"))?;
    assert_eq!(own, Err(Stays::Cut(Limit::Memory)));
    let (others, _) = world.runs("main", &met("oom 2\\noom_kill 3\\n"))?;
    assert!(matches!(others, Err(Stays::Lost(_))), "{others:?}");
    let short = World {
        server: Server {
            longest: Duration::from_millis(300),
            ..world.server.clone()
        },
        ..world
    };
    let (late, _) = short.runs("main", "exec sleep 60")?;
    assert_eq!(late, Err(Stays::Cut(Limit::Time)));
    Ok(())
}

/// Break: read the answers of the machine out of what the command prints.
#[test]
fn a_command_that_prints_the_machine_s_words_changes_nothing() -> Outcome {
    let world = World::new()?;
    let words = [
        "lacks the program",
        "holds nothing",
        "begins",
        "refused: no",
        "waits 1",
    ];
    let script = format!("printf '%s\\n' '{}'; exit 7", words.join("' '"));
    let (ended, log) = world.runs("main", &script)?;
    assert_eq!(ended, Ok(7));
    let own: Vec<&str> = log.lines().filter(|line| words.contains(line)).collect();
    assert_eq!(own, words);
    Ok(())
}

/// Break: let the command run on once its caller is gone.
#[test]
fn a_command_ends_with_its_caller() -> Outcome {
    let world = World::new()?;
    let lives = world.at("lives");
    mkfifo(&lives, Mode::S_IRWXU)?;
    let (ended, end) = mpsc::channel();
    let holds = lives.display().to_string();
    // It reads to its end once the command, which holds it open, is gone.
    thread::spawn(move || ended.send(fs::read(lives)));
    let machine = Machine {
        silent: Duration::from_secs(2),
        ..world.machine()?
    };
    let script = format!("exec 9> '{holds}'; exec sleep 60");
    let command = ["bash", "-c", &script];
    let (run, _) = world.ends(&machine, ("main", &command), ("", || {}))?;
    assert!(matches!(run, Err(Stays::Lost(_))), "{run:?}");
    end.recv_timeout(Duration::from_secs(20))??;
    Ok(())
}

/// Breaks: take half a pack for a whole one; or begin a new branch with the folder that it was meant for.
#[test]
fn a_connection_that_breaks_in_the_files_spoils_no_later_run() -> Outcome {
    let world = World::new()?;
    world.adds("main")?;
    world.adds("one")?;
    let order = r#"{"repo":"ada/loom","branch":"one","asks":{"run":["true"]}}"#;
    let sent = world.at("sent");
    fs::write(&sent, format!("{order}\n{} 400\nPACK", "1".repeat(40)))?;
    let output = File::create(world.at("said"))?;
    let code = world
        .server
        .answers(File::open(sent)?, output.into(), &System::default());
    assert_eq!(code, 255);
    let said = fs::read_to_string(world.at("said"))?;
    assert!(
        said.starts_with("holds ") && !said.contains("begins"),
        "{said}"
    );
    assert_eq!(world.adds("two")?, "main");
    assert_eq!(world.adds("one")?, "main one");
    Ok(())
}

/// Break: keep a folder whose repository is damaged, so that no later run of its branch begins.
#[test]
fn a_folder_that_git_does_not_open_begins_anew_at_the_next_run() -> Outcome {
    let world = World::new()?;
    world.adds("main")?;
    world.adds("one")?;
    fs::write(world.there("one/.git/HEAD"), "")?;
    assert!(world.runs("one", "true")?.0.is_err());
    assert_eq!(world.adds("one")?, "main");
    Ok(())
}

/// Break: give a branch the folder in which another one has its notes or its copy.
#[test]
fn a_branch_named_like_what_stands_beside_another_has_a_folder_of_its_own() -> Outcome {
    let world = World::new()?;
    world.adds("one")?;
    let note = world.there("one.made/note");
    fs::write(&note, "")?;
    for branch in ["one.made", "one.new", "one.lock"] {
        world.adds(branch)?;
        assert!(note.exists(), "{branch}");
        assert!(!world.there(branch).join(".git").exists(), "{branch}");
    }
    Ok(())
}

/// The folder is as the scripts leave it: a commit on `main`, by a name of their own. Breaks: bring files anew that are there, by
/// which all would be built again; or lose what the scripts built.
#[test]
fn a_folder_of_the_scripts_goes_on() -> Outcome {
    let world = World::new()?;
    let folder = world.there("main");
    fs::create_dir_all(world.there("main.made"))?;
    fs::write(world.there("main.made/begun"), "")?;
    fs::create_dir_all(&folder)?;
    folder.git(&["init", "--quiet", "--initial-branch=main"])?;
    folder.put(".gitignore", "built\n")?;
    folder.put("real/file", "here\n")?;
    folder.tree()?;
    folder.put("built", "scripts\n")?;
    let written = || fs::metadata(folder.join("real/file"))?.modified();
    let before = written()?;
    assert_eq!(world.adds("main")?, "scripts");
    assert_eq!(written()?, before);
    // The scripts commit there again, and the program takes that too.
    folder.git(&["add", "--update"])?;
    folder.git(&["commit", "--quiet", "--allow-empty", "--message=again"])?;
    assert_eq!(world.adds("main")?, "scripts main");
    assert_eq!(written()?, before);
    Ok(())
}

/// Breaks: build each folder at a path of its own, so that a copy compiles all again; let a run raise its limit, start a program
/// outside, or write what the lints read.
#[test]
fn every_folder_is_built_at_one_path_behind_the_fence() -> Outcome {
    let world = World::new()?;
    world.adds("main")?;
    let fenced = fs::read_to_string(world.at("fenced"))?;
    let home = world.server.home.display().to_string();
    for says in [
        format!("--bind {home}/work/ada/loom/main {home}/checkout "),
        format!("--ro-bind {home}/programs {home}/programs "),
        format!("--ro-bind {home}/answers {home}/answers "),
        "--ro-bind /sys /sys --tmpfs /run/user ".to_owned(),
        "--unshare-pid --die-with-parent ".to_owned(),
        format!("--setenv MADE {home}/work/ada/loom/main.made "),
        format!("--setenv CO_PROGRAM {}/co ", world.server.program.display()),
    ] {
        assert!(fenced.contains(&says), "{says}: {fenced}");
    }
    Ok(())
}

/// Break: start what the machine can't do, and call its failure the command's.
#[test]
fn an_order_that_never_runs_there_says_why() -> Outcome {
    let world = World::new()?;
    let said = |server: &Server, order: &str| -> Outcome<(u8, String)> {
        fs::write(world.at("sent"), format!("{order}\n"))?;
        let (input, output) = (
            File::open(world.at("sent"))?,
            File::create(world.at("said"))?,
        );
        let code = server.answers(input, output.into(), &System::default());
        Ok((code, fs::read_to_string(world.at("said"))?))
    };
    let order = |repo: &str, branch: &str, command: &str| {
        format!(r#"{{"repo":"{repo}","branch":"{branch}","asks":{{"run":[{command}]}}}}"#)
    };
    for (order, why) in [
        ("cargo test".to_owned(), "the order does not read"),
        (
            order(".lints/loom", "main", "\"true\""),
            "no name of a repository",
        ),
        (order("ada/loom", "", "\"true\""), "no branch or no command"),
        (order("ada/loom", "main", ""), "no branch or no command"),
    ] {
        let (code, told) = said(&world.server, &order)?;
        assert_eq!(code, 2, "{order}");
        assert!(
            told.starts_with("refused: ") && told.contains(why),
            "{told}"
        );
    }
    let bare = Server {
        prepares: world.at("none"),
        ..world.server.clone()
    };
    let (code, told) = said(&bare, &order("ada/loom", "main", "\"true\""))?;
    assert_eq!((code, told.contains("the machine has no")), (2, true));
    Ok(())
}

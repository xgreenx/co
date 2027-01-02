//! A run that the program of another machine does, called as this machine calls it: real git on both sides, and a stand-in for the
//! program that makes the fence.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Read as _,
        Write,
    },
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Mutex,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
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
    RepositoryRow,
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
  [ "$1" != --setenv ] || export "$2=$3"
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
/// The call: it has pipes of its own, whose folder it names to the server's thread, and its input and output are those of that
/// thread, which leaves its code in the third. What still listens to the end of an earlier call would take the order of this
/// one from a pipe that both had. The third is opened for both ways before a child starts: an open for reading alone waits
/// for a writer, and the end of the killed `cat` breaks that wait off in macOS's bash, which then has no code.
const CALL: &str = r#"#!/bin/bash
own=$(mktemp -d "$1/call.XXXXXX")
mkfifo "$own/in" "$own/out" "$own/code"
exec 3<> "$own/code"
echo "$own" > "$1/calls"
cat <&0 > "$own/in" &
cat "$own/out"
kill $! 2> /dev/null
read -r code <&3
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
            program: at("home/programs").join(CO),
            prepares: at("prepares"),
            tools: at("tools"),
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
        let folder = tempfile::tempdir_in(self.top.path())?.keep();
        let calls = folder.join("calls");
        mkfifo(&calls, Mode::S_IRWXU)?;
        // Open for both, it does not end between two calls.
        let calls = File::options().read(true).write(true).open(calls)?;
        let words = [self.at("call"), folder];
        let server = self.server.clone();
        thread::spawn(move || -> io::Result<()> {
            for own in BufReader::new(calls).lines() {
                let own = PathBuf::from(own?);
                let input = File::open(own.join("in"))?;
                let output = File::create(own.join("out"))?;
                let code = server.answers(input, output.into(), &System::default());
                fs::write(own.join("code"), format!("{code}\n"))?;
            }
            Ok(())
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
            row: None,
        })
    }

    /// How `machine` ends `command` on all that stands in the clone, and the log.
    fn ends(
        &self,
        machine: &Machine,
        (branch, command): (&str, &[&str]),
        hears: (&'static str, impl FnOnce()),
    ) -> Outcome<(Result<i32, Stays>, String)> {
        let job = self.job(branch, command, &self.clone().tree()?)?;
        self.does(machine, &job, hears)
    }

    /// The same of `job`, whose files stand in the clone.
    fn does(
        &self,
        machine: &Machine,
        job: &Job,
        hears: (&'static str, impl FnOnce()),
    ) -> Outcome<(Result<i32, Stays>, String)> {
        let clone = self.clone();
        let mut log = Vec::new();
        let (word, does) = hears;
        let ended = machine.run(
            job,
            &Tree(&clone, job.tree.clone()),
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
        let own = log
            .lines()
            .filter(|line| !["away: ", "== "].iter().any(|told| line.starts_with(told)));
        Ok(own.collect::<Vec<_>>().join(" "))
    }

    /// How a run of `script` by `row` ends, and what it prints.
    fn stands(
        &self,
        row: &RepositoryRow,
        script: &str,
    ) -> Outcome<(Result<i32, Stays>, String)> {
        let job = self.job("main", &["bash", "-c", script], &self.clone().tree()?)?;
        let row = Some(row.clone());
        self.does(&self.machine()?, &Job { row, ..job }, ("", || {}))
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
    let order = r#"{"repo":"ada/loom","branch":"one","asks":{"run":{"words":["true"],"row":null}}}"#;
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
        format!("--setenv MADE {home}/work/ada/loom/main.made "),
        "--ro-bind /sys /sys --tmpfs /run/user ".to_owned(),
        "--unshare-pid --die-with-parent ".to_owned(),
        format!("--setenv CO_PROGRAM {}/co ", world.server.program.display()),
    ] {
        assert!(fenced.contains(&says), "{says}: {fenced}");
    }
    Ok(())
}

/// The row of a repository, as its table has it.
fn row(text: &str) -> Outcome<RepositoryRow> {
    Ok(toml::from_str(text)?)
}

/// Breaks: put a version on the path that the row does not name; pass over its variables; or start a run whose version is not there.
#[test]
fn a_run_has_the_tools_and_the_variables_of_its_repository() -> Outcome {
    let world = World::new()?;
    for programs in ["loom/1.9.0", "loom/1.10.0", "shed/2.0"] {
        fs::create_dir_all(world.at("tools").join(programs).join("bin"))?;
    }
    let home = world.server.home.display().to_string();
    let tools = world.at("tools").display().to_string();
    let named = row(
        "toolchain = \"1.97.1\"\ntools = { loom = \"1.9.0\" }\nenv = { RUSTFLAGS = \"-D warnings\" }",
    )?;
    let says = "echo \"$PATH|$HOME|$RUSTUP_TOOLCHAIN|$RUSTFLAGS|$(umask)\"";
    let (ended, log) = world.stands(&named, says)?;
    assert_eq!(ended, Ok(0), "{log}");
    let has = format!(
        "{tools}/loom/1.9.0/bin:{home}/.cargo/bin:/usr/local/bin:/usr/bin:/bin|{home}|1.97.1|-D warnings|0022"
    );
    assert!(log.lines().any(|line| line == has), "{has}: {log}");

    let (ended, _) = world.stands(&row("tools = { loom = \"3.0\" }")?, "true")?;
    let why = "the other machine refuses the job: the machine has no loom 3.0";
    assert_eq!(ended, Err(Stays::Here(why.to_owned())));
    Ok(())
}

/// Breaks: make it at each run, or never again; go by a file that the row does not name; take what git takes away before the next
/// run, or what failed, for made; or start the command behind a failure.
#[test]
fn what_a_repository_needs_is_made_again_once_its_inputs_change() -> Outcome {
    let world = World::new()?;
    let needs = |variable: &str, run: &str| {
        row(&format!(
            "env = {{ KIND = \"{variable}\" }}\n[[made]]\nfrom = [\"real\", \"none\"]\nrun = '''{run}'''"
        ))
    };
    let made = |row: &RepositoryRow| -> Outcome<usize> {
        let (ended, log) = world.stands(row, "cat built")?;
        assert_eq!(ended, Ok(0), "{log}");
        Ok(log.lines().filter(|line| *line == "made").count())
    };
    let first = needs("a", "echo made >> built")?;
    assert_eq!(made(&first)?, 1);
    world.clone().put("other", "another file\n")?;
    assert_eq!(made(&first)?, 1);
    world.clone().put("real/file", "changed\n")?;
    assert_eq!(made(&first)?, 2);
    assert_eq!(made(&needs("b", "echo made >> built")?)?, 3);
    assert_eq!(made(&needs("b", "echo made >> built; true")?)?, 4);

    let shown = needs("b", "echo made >> built; echo x > shown")?;
    assert_eq!(made(&shown)?, 5);
    assert_eq!(made(&shown)?, 6);

    let fails = needs("b", "echo made >> built; false; true")?;
    for _ in 0..2 {
        let (ended, log) = world.stands(&fails, "echo the command")?;
        assert_eq!(ended, Ok(1));
        assert!(!log.lines().any(|line| line == "the command"), "{log}");
    }
    assert_eq!(made(&first)?, 9);

    fs::create_dir_all(world.at("tools/loom/1.0/bin"))?;
    let tool = RepositoryRow {
        tools: row("tools = { loom = \"1.0\" }")?.tools,
        ..first
    };
    assert_eq!(made(&tool)?, 10);
    assert_eq!(made(&tool)?, 10);
    let absent = row("[[made]]\nfrom = [\"none\"]\nrun = \"echo made >> built\"")?;
    assert_eq!(made(&absent)?, 10);
    Ok(())
}

/// Break: take what was made of other files, before a step that was cut off, for made of these.
#[test]
fn a_step_that_was_cut_off_leaves_nothing_that_counts() -> Outcome {
    let world = World::new()?;
    let needs = row(
        "[[made]]\nfrom = [\"real\"]\nrun = \"\"\"echo made >> built; grep -q here real/file || kill -KILL $PPID\"\"\"",
    )?;
    let made = || -> Outcome<(Result<i32, Stays>, usize)> {
        let (ended, log) = world.stands(&needs, "cat built")?;
        Ok((ended, log.lines().filter(|line| *line == "made").count()))
    };
    assert_eq!(made()?, (Ok(0), 1));
    world.clone().put("real/file", "other\n")?;
    assert_eq!(made()?.0, Ok(137));
    world.clone().put("real/file", "here\n")?;
    assert_eq!(made()?, (Ok(0), 3));
    Ok(())
}

/// The input of a caller that stays until the other end of the channel is gone.
struct Listens(mpsc::Receiver<()>);

impl io::Read for Listens {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        self.0.recv().ok();
        Ok(0)
    }
}

/// Starts git and the rest for real, and keeps what the server of the databases is asked.
struct Databases(Mutex<Vec<String>>);

impl CommandRunner for Databases {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        if command.argv()[0] != "psql" {
            return System::default().run(command);
        }
        self.0.lock().expect("whole").push(command.argv().join(" "));
        System::default().run(&command.clone().with_argv(["true".to_owned()]))
    }
}

/// Breaks: give two folders one database; keep what an earlier run left in it; or start a run whose row names no server for it.
#[test]
fn a_run_gets_an_empty_database_of_its_folder() -> Outcome {
    let world = World::new()?;
    world.adds("main")?;
    let databases = Databases(Mutex::default());
    let asks = |branch: &str, row: &str| -> Outcome<(u8, String)> {
        let order = format!(
            r#"{{"repo":"ada/loom","branch":"{branch}","asks":{{"run":{{"words":["true"],"row":{row}}}}}}}"#
        );
        let clone = world.clone();
        let pack = Tree(&clone, clone.tree()?).pack(None)?;
        let mut sent =
            format!("{order}\n{} {}\n", pack.tree, pack.bytes.len()).into_bytes();
        sent.extend(pack.bytes);
        let output = File::create(world.at("said"))?;
        let (stays, listens) = mpsc::channel();
        let input = io::Cursor::new(sent).chain(Listens(listens));
        let code = world.server.answers(input, output.into(), &databases);
        drop(stays);
        Ok((code, fs::read_to_string(world.at("said"))?))
    };
    let row = r#"{"database":"DATABASE_URL","databases":"postgres://localhost:5432/"}"#;
    let mut names = BTreeSet::new();
    for branch in ["main", "one"] {
        let (code, told) = asks(branch, row)?;
        assert_eq!(code, 0, "{told}");
        let fenced = fs::read_to_string(world.at("fenced"))?;
        let url = fenced
            .split("--setenv DATABASE_URL ")
            .nth(1)
            .ok_or("no variable")?;
        let url = url.split(' ').next().unwrap_or_default();
        let name = url
            .strip_prefix("postgres://localhost:5432/")
            .ok_or("no name")?;
        let asked = databases
            .0
            .lock()
            .expect("whole")
            .pop()
            .ok_or("not asked")?;
        let drops = format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)");
        let makes =
            format!("-c CREATE DATABASE {name} postgres://localhost:5432/postgres");
        assert!(asked.contains(&drops) && asked.ends_with(&makes), "{asked}");
        names.insert(name.to_owned());
    }
    assert_eq!(names.len(), 2);
    let (code, told) = asks("main", r#"{"database":"DATABASE_URL"}"#)?;
    assert_eq!(
        (code, told.contains("names no server for its database")),
        (2, true)
    );
    Ok(())
}

/// Breaks: let two runs hold one name; be silent while one waits for it; or count the wait to the time of the run.
#[test]
fn a_run_waits_for_the_one_that_holds_its_name() -> Outcome {
    let world = World::new()?;
    world.adds("main")?;
    let lock = File::create(world.at("home/work/port-1.alone"))?;
    lock.lock()?;
    let job = world.job("main", &["cat", "built"], &world.clone().tree()?)?;
    let row = Some(row("alone = \"port-1\"")?);
    // The time of a run begins with its fence.
    let fenced = world.at("fenced");
    fs::remove_file(&fenced)?;
    let mut began = true;
    let frees = ("waits for a place", || {
        began = fenced.exists();
        drop(lock);
    });
    let (ended, log) = world.does(&world.machine()?, &Job { row, ..job }, frees)?;
    assert_eq!(ended, Ok(0), "{log}");
    assert!(log.contains("1 before it"), "{log}");
    assert!(!began && fenced.exists());
    Ok(())
}

/// Break: start what the machine can't do, and call its failure the command's.
#[test]
fn an_order_that_never_runs_there_says_why() -> Outcome {
    let world = World::new()?;
    let said = |order: &str| -> Outcome<(u8, String)> {
        fs::write(world.at("sent"), format!("{order}\n"))?;
        let (input, output) = (
            File::open(world.at("sent"))?,
            File::create(world.at("said"))?,
        );
        let code = world
            .server
            .answers(input, output.into(), &System::default());
        Ok((code, fs::read_to_string(world.at("said"))?))
    };
    let order = |repo: &str, branch: &str, command: &str| {
        format!(
            r#"{{"repo":"{repo}","branch":"{branch}","asks":{{"run":{{"words":[{command}],"row":null}}}}}}"#
        )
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
        let (code, told) = said(&order)?;
        assert_eq!(code, 2, "{order}");
        assert!(
            told.starts_with("refused: ") && told.contains(why),
            "{told}"
        );
    }
    fs::remove_file(world.at("prepares"))?;
    let (code, told) = said(&order("ada/loom", "main", "\"true\""))?;
    assert_eq!((code, told.contains("the machine has no")), (2, true));
    Ok(())
}

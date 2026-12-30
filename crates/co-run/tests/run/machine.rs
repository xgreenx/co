//! What comes back from another machine: a stand-in for its call keeps what it is sent and says the lines of a test.

use std::{
    error::Error,
    fs,
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    process::{
        Command,
        Stdio,
    },
    slice,
    time::{
        Duration,
        Instant,
    },
};

use co_run::{
    Ended,
    Job,
    Limit,
    Machine,
    Offers,
    Part,
    Reach,
    Runners,
    Stays,
};
use tempfile::TempDir;

use super::{
    TAKES,
    Tar,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const WORD: &str = "0123456789abcdef0123456789abcdef";
const STARTED: &str = "started 7 0123456789abcdef0123456789abcdef";
const PASSED: &str = "test result: ok. 3 passed; 0 failed; 0 ignored";
const COMMIT: &str = "1111111111111111111111111111111111111111";

struct Bench {
    folder: TempDir,
    job: Job,
    kept: usize,
}

impl Bench {
    fn running(command: &[&str]) -> Outcome<Bench> {
        Ok(Bench {
            folder: tempfile::tempdir()?,
            job: Job {
                repo: "acme/tool".parse()?,
                commit: COMMIT.parse()?,
                tree: COMMIT.parse()?,
                branch: "work".to_owned(),
                hosted: None,
                runners: Runners::default(),
                command: command.iter().map(|word| (*word).to_owned()).collect(),
            },
            kept: 2_000_000,
        })
    }

    fn cargo() -> Outcome<Bench> {
        Bench::running(&["cargo", "test"])
    }

    fn waits(&self) -> PathBuf {
        self.folder.path().join("7.waits")
    }

    /// The machine whose call is this shell script.
    fn machine(&self, script: &str) -> Outcome<Machine> {
        let path = self.folder.path().join("call");
        fs::write(&path, script)?;
        Ok(Machine {
            // By the shell: macOS looks at a new program before its first start, for longer than a machine has to open.
            call: Reach::Program(vec![
                "/bin/bash".to_owned(),
                path.display().to_string(),
            ]),
            program: None,
            opens: Duration::from_secs(20),
            silent: Duration::from_secs(20),
            kept: self.kept,
        })
    }

    /// How a call ends that says these lines, `printf`'s escapes in them, and exits with `code`; and its log.
    fn says(&self, lines: &[&str], code: i32) -> Outcome<(Result<i32, Stays>, String)> {
        let folder = self.folder.path().display();
        let said: String = lines
            .iter()
            .map(|line| format!("printf '%b\\n' '{}'\n", line.replace('\'', r"'\''")))
            .collect();
        let machine = self.machine(&format!(
            "{TAKES}\n{{ printf '%s\\n' \"$order\"; head -c \"$size\"; }} > '{folder}/sent'\nenv > '{folder}/env'\n{said}exit {code}\n"
        ))?;
        self.run(&machine)
    }

    fn run(&self, machine: &Machine) -> Outcome<(Result<i32, Stays>, String)> {
        self.sends(machine, b"the files")
    }

    /// The same with `files` for what goes over.
    fn sends(
        &self,
        machine: &Machine,
        files: &[u8],
    ) -> Outcome<(Result<i32, Stays>, String)> {
        let mut log = Vec::new();
        let ended = machine.run(
            &self.job,
            &Tar(files),
            &self.waits(),
            &mut [Part {
                command: &self.job.command,
                log: &mut log,
                offers: &mut Offers::default(),
            }],
        );
        let ended = ended.and_then(|mut ends| ends.remove(0));
        let ended = ended.map(|ended| ended.code);
        Ok((ended, String::from_utf8(log)?))
    }

    /// How each of two commands ends, one of cargo's tests and a script, in a job whose call says these lines and exits with
    /// `code`; and the log of each.
    fn both(&self, lines: &[String], code: i32) -> Outcome<(Ends, [String; 2])> {
        let said: String = lines
            .iter()
            .map(|line| format!("printf '%b\\n' '{line}'\n"))
            .collect();
        let machine = self.machine(&format!("{TAKES}\n{said}exit {code}\n"))?;
        let script = ["python3".to_owned(), "check.py".to_owned()];
        let (mut first, mut second) = (Vec::new(), Vec::new());
        let ends = machine.run(
            &self.job,
            &Tar(b"the files"),
            &self.waits(),
            &mut [
                Part {
                    command: &self.job.command,
                    log: &mut first,
                    offers: &mut Offers::default(),
                },
                Part {
                    command: &script,
                    log: &mut second,
                    offers: &mut Offers::default(),
                },
            ],
        );
        let codes = |ends: Vec<Result<Ended, Stays>>| {
            let codes = ends.into_iter().map(|end| end.map(|end| end.code));
            codes.collect()
        };
        Ok((
            ends.map(codes),
            [String::from_utf8(first)?, String::from_utf8(second)?],
        ))
    }
}

/// How each command of a job ended.
type Ends = Result<Vec<Result<i32, Stays>>, Stays>;

/// What the machine's script marks of the job's commands.
fn marks(what: &str) -> String {
    format!("each on {COMMIT}: {what}")
}

/// The lines of a job whose cargo runs its tests itself and says `said` of them.
fn tested(said: &str) -> String {
    format!("report on {COMMIT}: starts cargo\\n{said}\\nreport on {COMMIT}: ended 0")
}

/// Breaks: put the lines of one command into the log of another; give one the end of another; count the tests of one for
/// another; or leave out of a log the line by which each begins.
#[test]
fn each_command_of_a_job_has_its_own_log_and_end() -> Outcome {
    let bench = Bench::cargo()?;
    let lines = [
        STARTED.to_owned(),
        marks("1 begins"),
        tested(PASSED),
        marks("1 ended 0 72"),
        marks("2 begins"),
        "a change without a line".to_owned(),
        marks("2 ended 3 1"),
        ended(1),
    ];
    let (ends, [first, second]) = bench.both(&lines, 1)?;
    assert_eq!(ends, Ok(vec![Ok(0), Ok(3)]));
    let begun = format!("away: on the other machine, commit {COMMIT}\n");
    assert_eq!(
        first,
        format!(
            "{begun}{PASSED}\naway: ended with 0; 3 tests ran, on Linux: code for macOS alone was not built; it took 72 s\n"
        )
    );
    assert_eq!(
        second,
        format!(
            "{begun}a change without a line\naway: ended with 3; how many tests ran is not known, on Linux; it took 1 s\n"
        )
    );
    Ok(())
}

/// Break: let the tests of one command stand for another that ran none.
#[test]
fn a_command_of_a_job_that_ran_no_test_did_not_pass() -> Outcome {
    let bench = Bench::cargo()?;
    let lines = [
        STARTED.to_owned(),
        marks("1 begins"),
        tested("test result: ok. 0 passed; 0 failed; 0 ignored"),
        marks("1 ended 0 2"),
        marks("2 begins"),
        PASSED.to_owned(),
        marks("2 ended 0 2"),
        ended(0),
    ];
    let (ends, _) = bench.both(&lines, 0)?;
    let none = here("no test ran on the other machine\'s Linux");
    assert_eq!(ends, Ok(vec![none, Ok(0)]));
    Ok(())
}

/// Break: call a command passed that never ended.
#[test]
fn a_job_without_the_end_of_each_command_is_lost() -> Outcome {
    let bench = Bench::cargo()?;
    let lines = [
        STARTED.to_owned(),
        marks("1 begins"),
        PASSED.to_owned(),
        marks("1 ended 0 2"),
        ended(0),
    ];
    let (ends, _) = bench.both(&lines, 0)?;
    assert_eq!(ends, Err(Stays::Lost(vec![PASSED.to_owned()])));
    Ok(())
}

/// Break: call a job lost whose script failed once each command had passed, and all of them run again.
#[test]
fn commands_that_ended_keep_their_ends_though_the_script_fails_after_them() -> Outcome {
    let bench = Bench::cargo()?;
    let lines = [
        STARTED.to_owned(),
        marks("1 begins"),
        PASSED.to_owned(),
        marks("1 ended 0 2"),
        marks("2 begins"),
        marks("2 ended 0 2"),
        ended(1),
    ];
    let (ends, _) = bench.both(&lines, 1)?;
    assert_eq!(ends, Ok(vec![Ok(0), Ok(0)]));
    Ok(())
}

/// Breaks: call such a job lost, and a push goes out unchecked; leave the script's words out of the log of a command; give a
/// command that passed the script's code; or take a machine that says "not now", or a call that broke off, for a failure.
#[test]
fn a_job_whose_own_script_fails_fails_each_command_that_never_began() -> Outcome {
    let bench = Bench::cargo()?;
    let started = STARTED.to_owned();
    let said = ["cp: no space".to_owned(), "no folder for it".to_owned()];
    let passed = [marks("1 begins"), PASSED.to_owned(), marks("1 ended 0 2")];
    let fault = "away: ended with 2 before it began, in the script of the other machine; its last lines: ";
    let before = [slice::from_ref(&started), &said[..], &[ended(2)]].concat();
    let (ends, logs) = bench.both(&before, 2)?;
    assert_eq!(ends, Ok(vec![Ok(2), Ok(2)]));
    for log in &logs {
        let why = format!("{fault}{} / {}\n", said[0], said[1]);
        assert!(log.ends_with(&why), "{log}");
    }
    let between = [
        slice::from_ref(&started),
        &passed[..],
        &said[..],
        &[ended(2)],
    ]
    .concat();
    let (ends, [first, second]) = bench.both(&between, 2)?;
    assert_eq!(ends, Ok(vec![Ok(0), Ok(2)]));
    assert!(!first.contains(fault), "{first}");
    assert!(second.contains(fault), "{second}");
    let not_now = [slice::from_ref(&started), &said[..], &[ended(75)]].concat();
    let (ends, _) = bench.both(&not_now, 75)?;
    assert_eq!(ends, Err(Stays::Lost(said.to_vec())));
    let broken = [&[started], &said[..]].concat();
    let (ends, _) = bench.both(&broken, 2)?;
    assert_eq!(ends, Err(Stays::Lost(said.to_vec())));
    Ok(())
}

fn ended(code: i32) -> String {
    format!("ended {WORD} {code} 9")
}

fn here(why: &str) -> Result<i32, Stays> {
    Err(Stays::Here(why.to_owned()))
}

fn shut(why: &str) -> Result<i32, Stays> {
    Err(Stays::Shut(why.to_owned()))
}

fn closed() -> Result<i32, Stays> {
    shut("the other machine is closed or silent")
}

fn lost(told: &[&str]) -> Result<i32, Stays> {
    let told = told.iter().map(|line| (*line).to_owned());
    Err(Stays::Lost(told.collect()))
}

#[test]
fn the_job_and_its_files_go_and_nothing_of_the_session() -> Outcome {
    let bench = Bench::cargo()?;
    let (end, _) = bench.says(&[STARTED, PASSED, &ended(0)], 0)?;
    assert_eq!(end, Ok(0));
    let sent = fs::read_to_string(bench.folder.path().join("sent"))?;
    assert_eq!(sent, "acme/tool|work|cargo|test|\nthe files");
    let env = fs::read_to_string(bench.folder.path().join("env"))?;
    // The shell of the stand-in sets some of its own.
    let own = ["PATH=/usr/bin:/bin", "HOME=/var/empty"];
    let rest = env.lines().filter(|line| {
        !["PWD=", "SHLVL=", "_="]
            .iter()
            .any(|own| line.starts_with(own))
    });
    let mut rest: Vec<&str> = rest.collect();
    rest.sort_unstable_by_key(|line| !line.starts_with("PATH"));
    assert_eq!(rest, own);
    Ok(())
}

#[test]
fn the_end_is_the_last_line_with_the_word_of_the_first() -> Outcome {
    let bench = Bench::cargo()?;
    let printed = format!("ended {WORD} 0 1");
    let (end, log) = bench.says(&[STARTED, &printed, PASSED, &ended(101)], 101)?;
    assert_eq!(end, Ok(101));
    let lines = [
        format!("away: on the other machine, commit {COMMIT}"),
        printed,
        PASSED.to_owned(),
        "away: ended with 101, on Linux: code for macOS alone was not built".to_owned(),
    ];
    assert_eq!(log.lines().collect::<Vec<_>>(), lines);
    for forged in [
        "ended 0 1",
        "ended 00000000000000000000000000000000 0 1",
        &format!("ended {WORD} 256 1"),
    ] {
        assert_eq!(
            bench.says(&[STARTED, PASSED, forged], 0)?.0,
            lost(&[PASSED, forged]),
            "{forged}"
        );
    }
    Ok(())
}

#[test]
fn an_end_that_the_call_does_not_confirm_is_none() -> Outcome {
    let bench = Bench::cargo()?;
    let end = ended(0);
    assert_eq!(
        bench.says(&[STARTED, PASSED, &end], 255)?.0,
        lost(&[PASSED, &end])
    );
    let (none, log) = bench.says(&[STARTED, "one", "two", "", "three", "four"], 0)?;
    assert_eq!(none, lost(&["two", "three", "four"]));
    assert!(log.ends_with("three\nfour\n"), "{log}");
    Ok(())
}

#[test]
fn a_run_waits_for_its_place_and_says_so_once_for_each_count() -> Outcome {
    let bench = Bench::cargo()?;
    let lines = [
        "waits 2",
        "waits 2",
        "waits 0",
        STARTED,
        PASSED,
        "waits 1",
        &ended(0),
    ];
    let (end, log) = bench.says(&lines, 0)?;
    assert_eq!(end, Ok(0));
    let told: Vec<&str> = log.lines().filter(|line| line.contains("waits")).collect();
    let waits = |before: u16| {
        format!("away: waits for a place on the other machine, {before} before it")
    };
    assert_eq!(told, [waits(2), waits(0), "waits 1".to_owned()]);
    assert!(!bench.waits().exists());
    assert_eq!(bench.says(&["waits 0"], 0)?.0, closed());
    assert!(!bench.waits().exists());
    Ok(())
}

#[test]
fn a_file_stands_while_a_run_waits_for_its_place() -> Outcome {
    let bench = Bench::cargo()?;
    let waits = bench.waits().display().to_string();
    // It goes on once the file stands, and tells whether that is gone once the job began.
    let script = format!(
        "echo 'waits 1'\nwhile [ ! -e '{waits}' ]; do :; done\necho '{STARTED}'\nwhile [ -e '{waits}' ]; do :; done\n\
         echo '{PASSED}'\necho '{}'\n",
        ended(0)
    );
    assert_eq!(bench.run(&bench.machine(&script)?)?.0, Ok(0));
    Ok(())
}

#[test]
fn a_machine_that_is_closed_or_silent_ran_nothing() -> Outcome {
    let bench = Bench::cargo()?;
    assert_eq!(bench.says(&[], 75)?.0, closed());
    assert_eq!(
        bench.says(&["started 1", PASSED, "ended 0 1"], 0)?.0,
        closed()
    );
    let silent = Machine {
        opens: Duration::from_millis(200),
        ..bench.machine("exec sleep 30\n")?
    };
    let began = Instant::now();
    assert_eq!(bench.run(&silent)?.0, closed());
    assert!(began.elapsed() < Duration::from_secs(15));
    let stops = Machine {
        silent: Duration::from_millis(200),
        ..bench.machine(&format!(
            "echo '{STARTED}'\necho Compiling\nexec sleep 30\n"
        ))?
    };
    assert_eq!(bench.run(&stops)?.0, lost(&["Compiling"]));
    Ok(())
}

/// Break: wait for the program of a call that said its last line for as long as it runs.
#[test]
fn a_call_that_stays_after_its_last_line_has_no_end() -> Outcome {
    let bench = Bench::cargo()?;
    let stays = bench.machine(&format!(
        "{TAKES}\necho '{STARTED}'\necho '{PASSED}'\necho '{}'\nexec > /dev/null\nexec sleep 60\n",
        ended(0)
    ))?;
    let began = Instant::now();
    assert_eq!(bench.run(&stays)?.0, lost(&[PASSED, &ended(0)]));
    assert!(began.elapsed() < Duration::from_secs(30));
    Ok(())
}

/// Break: drop the error of the write that sends the files.
#[test]
fn a_call_that_takes_no_files_says_why() -> Outcome {
    let bench = Bench::cargo()?;
    let machine =
        bench.machine(&format!("echo '{STARTED}'\necho Compiling\nexit 1\n"))?;
    // More than a pipe holds, so the write is under way when the call ends.
    let files = vec![b'x'; 4_000_000];
    let why = "the files did not all go over: Broken pipe (os error 32)";
    assert_eq!(bench.sends(&machine, &files)?.0, lost(&["Compiling", why]));
    Ok(())
}

/// The answers are those of `server/send.sh`, to a red run and to an order that the server does not take. Breaks: read the end
/// from another line; call a machine that refuses closed.
#[test]
fn the_server_s_own_words_are_read() -> Outcome {
    let bench = Bench::cargo()?;
    let red = "started 71011 4162e06460dee061873f94ced2ce9904\ntest result: FAILED. 3 passed; 1 failed\n\nended \
               4162e06460dee061873f94ced2ce9904 101 0";
    assert_eq!(bench.says(&[red], 101)?.0, Ok(101));
    assert_eq!(
        bench
            .says(
                &["refused: no name of a repository or a line of work: tool work"],
                1
            )?
            .0,
        here(
            "the other machine refuses the job: no name of a repository or a line of work: tool work"
        )
    );
    Ok(())
}

/// Break: give each line before the job's start the time of the first one.
#[test]
fn a_run_waits_for_its_place_longer_than_a_machine_has_to_open() -> Outcome {
    let bench = Bench::cargo()?;
    let script = format!(
        "echo 'waits 1'\nsleep 3\necho '{STARTED}'\necho '{PASSED}'\necho '{}'\n",
        ended(0)
    );
    let slow = Machine {
        opens: Duration::from_secs(2),
        ..bench.machine(&script)?
    };
    assert_eq!(bench.run(&slow)?.0, Ok(0));
    Ok(())
}

/// Breaks: call a run that the machine ended at a limit lost, failed by its own code, or one for this machine; or take the
/// machine's word for it from the job.
#[test]
fn a_job_ended_at_a_limit_says_which() -> Outcome {
    let bench = Bench::cargo()?;
    for (name, limit) in [("memory", Limit::Memory), ("time", Limit::Time)] {
        let told = format!("ended {WORD} {name} 9");
        let cut = [STARTED, "test shop::opens ... ", &told];
        assert_eq!(bench.says(&cut, 252)?.0, Err(Stays::Cut(limit)));
        let forged = format!("ended {} {name} 9", "0".repeat(32));
        let red = [STARTED, &forged, "error: it broke", &ended(101)];
        assert_eq!(bench.says(&red, 101)?.0, Ok(101));
    }
    Ok(())
}

#[test]
fn what_the_machine_cannot_answer_runs_here() -> Outcome {
    let none = || here("no test ran on the other machine's Linux");
    let cargo = Bench::cargo()?;
    let empty = tested("test result: ok. 0 passed; 0 failed; 9 filtered out");
    assert_eq!(cargo.says(&[STARTED, &empty, &ended(0)], 0)?.0, none());
    let absent = ["just: No such file or directory", &ended(127)];
    assert_eq!(
        cargo.says(&[STARTED, absent[0], absent[1]], 127)?.0,
        here("the other machine lacks a program of it")
    );
    Ok(())
}

#[test]
fn the_log_comes_cut_and_without_terminal_codes() -> Outcome {
    let bench = Bench::cargo()?;
    let coloured = r"\033[31mred\033[0m \033]0;title\007and\rback\0342\0200\0256";
    let (_, log) = bench.says(&[STARTED, coloured, PASSED, &ended(0)], 0)?;
    assert!(log.contains("\nred andback\n"), "{log}");
    let bench = Bench { kept: 100, ..bench };
    let lines: Vec<String> = (0..200).map(|line| format!("line {line}")).collect();
    let end = ended(0);
    let all: Vec<&str> = [STARTED]
        .into_iter()
        .chain(lines.iter().map(String::as_str))
        .chain([end.as_str()])
        .collect();
    let (_, log) = bench.says(&all, 0)?;
    assert!(
        log.contains("line 0\n")
            && log.contains("left out")
            && log.contains("line 199\n"),
        "{log}"
    );
    assert!(log.len() < 500, "{log}");
    Ok(())
}

#[test]
fn the_call_goes_to_an_address_and_trusts_the_pinned_key_alone() -> Outcome {
    let folder = tempfile::tempdir()?;
    let address = folder.path().join("address");
    assert_eq!(
        Machine::of(folder.path(), None),
        Err(Stays::Shut("there is no other machine".to_owned()))
    );
    for no_address in ["-oProxyCommand=x\n", "example.com\n", ""] {
        fs::write(&address, no_address)?;
        let refused =
            Stays::Here("the other machine's address is no IP address".to_owned());
        assert_eq!(
            Machine::of(folder.path(), None),
            Err(refused),
            "{no_address:?}"
        );
    }
    fs::write(&address, "192.0.2.7\n")?;
    let Reach::Program(call) = Machine::of(folder.path(), None)?.call else {
        panic!("a program makes the call");
    };
    // The program that the call starts by its name says how it was called.
    let programs = folder.path().join("programs");
    fs::create_dir(&programs)?;
    fs::write(folder.path().join("run-key"), "")?;
    let ssh = programs.join("ssh");
    fs::write(&ssh, "#!/bin/bash\n/usr/bin/ssh -G \"$@\" >&2\n")?;
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755))?;
    let called: Vec<String> = call
        .iter()
        .map(|word| {
            word.replace(
                "PATH=/usr/bin:/bin",
                &format!("PATH={}:/usr/bin:/bin", programs.display()),
            )
        })
        .collect();
    let order = b"3\nacme/tool\0work\0true\0".to_vec();
    let tar = Command::new("tar")
        .args(["-cf", "-", "-C"])
        .arg(&programs)
        .arg("ssh")
        .output()?
        .stdout;
    let mut child = Command::new(&called[0])
        .args(&called[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().ok_or("no input")?;
    input.write_all(&order)?;
    input.write_all(format!("{}\n", tar.len()).as_bytes())?;
    input.write_all(&tar)?;
    let done = child.wait_with_output()?;
    drop(input);
    let said = String::from_utf8(done.stderr)?;
    let known = format!("userknownhostsfile {}/known_hosts", folder.path().display());
    let key = format!("identityfile {}/run-key", folder.path().display());
    // The same of the call to the program there.
    let co = COMMIT.parse()?;
    let Some(Reach::Program(call)) = Machine::of(folder.path(), Some(&co))?.program
    else {
        panic!("ssh makes the call");
    };
    let line = call.last().ok_or("no words")?;
    let starts = format!("exec programs/{COMMIT}/co server run --memory 40");
    assert!(line.ends_with(&starts), "{line}");
    let known_there = Command::new(&call[0]).arg("-G").args(&call[1..]).output()?;
    let known_there = String::from_utf8(known_there.stdout)?;
    for line in [
        "user dev",
        "hostname 192.0.2.7",
        "stricthostkeychecking true",
        "hostkeyalias build-server",
        "forwardagent no",
        "forwardx11 no",
        "identitiesonly yes",
        "batchmode yes",
        known.as_str(),
        key.as_str(),
    ] {
        for said in [&said, &known_there] {
            assert!(said.lines().any(|has| has == line), "{line}: {said}");
        }
    }
    Ok(())
}

/// Breaks: call a machine without the program of this version closed; or lose the job on the way to the scripts.
#[test]
fn the_scripts_take_a_job_where_the_program_is_not_there() -> Outcome {
    let bench = Bench::cargo()?;
    let end = ended(0);
    let scripts = bench.machine(&format!(
        "{TAKES}\nhead -c \"$size\" > /dev/null\necho '{STARTED}'\necho '{PASSED}'\necho '{end}'\n"
    ))?;
    let lacks = ["/bin/echo", "lacks the program"].map(str::to_owned);
    let machine = Machine {
        program: Some(Reach::Program(lacks.into())),
        ..scripts
    };
    let (ended, log) = bench.run(&machine)?;
    assert_eq!(ended, Ok(0));
    assert_eq!(log.matches("on the other machine").count(), 1, "{log}");
    Ok(())
}

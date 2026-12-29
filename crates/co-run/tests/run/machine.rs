//! What comes back from another machine: a stand-in for its call keeps what it is sent and says the lines of a test.

use std::{
    error::Error,
    fs,
    path::PathBuf,
    process::Command,
    time::{
        Duration,
        Instant,
    },
};

use co_run::{
    Job,
    Machine,
    Offers,
    Parcel,
    Reach,
    Stays,
};
use tempfile::TempDir;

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
                shown: None,
                hosted: None,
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
            call: Reach::Program(vec!["/bin/sh".to_owned(), path.display().to_string()]),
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
            "cat > '{folder}/sent'\nenv > '{folder}/env'\n{said}exit {code}\n"
        ))?;
        self.run(&machine)
    }

    fn run(&self, machine: &Machine) -> Outcome<(Result<i32, Stays>, String)> {
        let mut log = Vec::new();
        let ended = machine.run(
            &self.job,
            |_| Ok(Parcel::Tar(b"the files".to_vec())),
            &self.waits(),
            (&mut Offers::default(), &mut log),
        );
        Ok((ended, String::from_utf8(log)?))
    }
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

fn lost() -> Result<i32, Stays> {
    shut("the other machine was lost before the end")
}

#[test]
fn the_job_and_its_files_go_and_nothing_of_the_session() -> Outcome {
    let bench = Bench::cargo()?;
    let (end, _) = bench.says(&[STARTED, PASSED, &ended(0)], 0)?;
    assert_eq!(end, Ok(0));
    let asked = format!(
        r#"{{"repository":"acme/tool","commit":"{COMMIT}","command":["cargo","test"],"send":"tar"}}"#
    );
    let sent = fs::read_to_string(bench.folder.path().join("sent"))?;
    assert_eq!(sent, format!("{asked}\nthe files"));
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
        "away: ended with 101; 3 tests ran, on Linux: code for macOS alone was not built"
            .to_owned(),
    ];
    assert_eq!(log.lines().collect::<Vec<_>>(), lines);
    for forged in [
        "ended 0 1",
        "ended 00000000000000000000000000000000 0 1",
        &format!("ended {WORD} 256 1"),
    ] {
        assert_eq!(
            bench.says(&[STARTED, PASSED, forged], 0)?.0,
            lost(),
            "{forged}"
        );
    }
    Ok(())
}

#[test]
fn an_end_that_the_call_does_not_confirm_is_none() -> Outcome {
    let bench = Bench::cargo()?;
    assert_eq!(bench.says(&[STARTED, PASSED, &ended(0)], 255)?.0, lost());
    assert_eq!(bench.says(&[STARTED, "Compiling"], 0)?.0, lost());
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
        ..bench.machine(&format!("echo '{STARTED}'\nexec sleep 30\n"))?
    };
    assert_eq!(bench.run(&stops)?.0, lost());
    Ok(())
}

/// The answers are those of `server/host/job.py`, to a red run and to an order that it does not take. Breaks: read the end
/// from another line; call a machine that refuses closed.
#[test]
fn the_server_s_own_words_are_read() -> Outcome {
    let bench = Bench::cargo()?;
    let red = "started 71011 4162e06460dee061873f94ced2ce9904\ntest result: FAILED. 3 passed; 1 failed\n\nended \
               4162e06460dee061873f94ced2ce9904 101 0";
    assert_eq!(bench.says(&[red], 101)?.0, Ok(101));
    assert_eq!(
        bench.says(&["refused: no such way of sending"], 1)?.0,
        here("the other machine refuses the job: no such way of sending")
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

/// Breaks: call the machine lost, or hear those words from a job that came to its end.
#[test]
fn a_job_that_the_machine_gives_up_runs_here_for_its_reason() -> Outcome {
    let bench = Bench::cargo()?;
    for why in [
        "the build server's image lacks what these files need",
        "the build server's machine ran out of memory",
    ] {
        assert_eq!(bench.says(&[STARTED, why], 70)?.0, here(why));
        let red = [
            STARTED,
            why,
            "test result: FAILED. 1 passed; 1 failed",
            &ended(101),
        ];
        assert_eq!(bench.says(&red, 101)?.0, Ok(101));
    }
    Ok(())
}

#[test]
fn what_the_machine_cannot_answer_runs_here() -> Outcome {
    let lacks = || here("the other machine lacks a dependency of this commit");
    let none = || here("no test ran on the other machine's Linux");
    let cargo = Bench::cargo()?;
    let empty = "test result: ok. 0 passed; 0 failed; 9 filtered out";
    assert_eq!(cargo.says(&[STARTED, empty, &ended(0)], 0)?.0, none());
    let offline = "error: no matching package, as you are offline";
    assert_eq!(
        cargo.says(&[STARTED, offline, &ended(101)], 101)?.0,
        lacks()
    );
    // A test may print the same words.
    let red = [
        STARTED,
        offline,
        "test result: FAILED. 41 passed; 1 failed",
        &ended(101),
    ];
    assert_eq!(cargo.says(&red, 101)?.0, Ok(101));
    let forge = Bench::running(&["env", "-C", "solidity", "forge", "test"])?;
    let missing = "Error: error sending request for url (https://a.b)";
    assert_eq!(forge.says(&[STARTED, missing, &ended(1)], 1)?.0, lacks());
    let no_match = "No tests match the provided pattern:";
    assert_eq!(forge.says(&[STARTED, no_match, &ended(0)], 0)?.0, none());
    let page = Bench::running(&["npx", "playwright", "test"])?;
    let unstarted = here("the browser tests did not start on the other machine");
    assert_eq!(
        page.says(&[STARTED, "Error: no such project", &ended(1)], 1)?
            .0,
        unstarted
    );
    assert_eq!(
        page.says(&[STARTED, "  2 skipped", "  0 passed", &ended(0)], 0)?
            .0,
        none()
    );
    Ok(())
}

#[test]
fn the_tests_of_each_runner_are_counted() -> Outcome {
    let cases: [(&[&str], &[&str], u32); 6] = [
        (
            &["cargo", "test"],
            &[PASSED, "test result: FAILED. 4 passed; 1 failed"],
            8,
        ),
        (
            &["cargo", "nextest"],
            &["     Summary [  81.479s] 5073 tests run: 5072 passed, 1 failed"],
            5073,
        ),
        (
            &["npx", "playwright", "test"],
            &["  1 failed", "  5 skipped", "  208 passed (6.6m)"],
            209,
        ),
        (
            &["forge", "test"],
            &[
                "Ran 2 test suites in 9.1ms (9ms CPU time): 6 tests passed, 1 failed, 0 skipped (7 total tests)",
            ],
            7,
        ),
        (
            &["pnpm", "test"],
            &["packages/popup test:       Tests  2 failed | 10 passed (12)"],
            12,
        ),
        (
            &["pnpm", "test"],
            &["      Tests  1 failed (1)", "      Tests  4 passed (4)"],
            5,
        ),
    ];
    for (command, said, tests) in cases {
        let bench = Bench::running(command)?;
        let end = ended(1);
        let lines: Vec<&str> = [STARTED]
            .iter()
            .chain(said)
            .copied()
            .chain([end.as_str()])
            .collect();
        let (end, log) = bench.says(&lines, 1)?;
        assert_eq!(end, Ok(1), "{said:?}");
        let last = log.lines().last().unwrap_or_default();
        assert!(
            last.starts_with(&format!("away: ended with 1; {tests} tests ran, on Linux")),
            "{last}"
        );
    }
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
        Machine::of(folder.path()),
        Err(Stays::Shut("there is no other machine".to_owned()))
    );
    for no_address in ["-oProxyCommand=x\n", "example.com\n", ""] {
        fs::write(&address, no_address)?;
        let refused =
            Stays::Here("the other machine's address is no IP address".to_owned());
        assert_eq!(Machine::of(folder.path()), Err(refused), "{no_address:?}");
    }
    fs::write(&address, "192.0.2.7\n")?;
    let Reach::Program(call) = Machine::of(folder.path())?.call else {
        panic!("a program makes the call");
    };
    let done = Command::new(&call[0]).arg("-G").args(&call[1..]).output()?;
    let said = String::from_utf8(done.stdout)?;
    let known = format!("userknownhostsfile {}/known_hosts", folder.path().display());
    for line in [
        "user job",
        "hostname 192.0.2.7",
        "stricthostkeychecking true",
        "hostkeyalias build-server",
        "forwardagent no",
        "clearallforwardings yes",
        "identitiesonly yes",
        "batchmode yes",
        known.as_str(),
    ] {
        assert!(said.lines().any(|has| has == line), "{line}: {said}");
    }
    Ok(())
}

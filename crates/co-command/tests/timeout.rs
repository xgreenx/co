//! The timeout shim: GNU timeout's times, signals and exit codes, and which processes it stops.

use std::{
    error::Error,
    ffi::OsStr,
    io::{
        BufRead as _,
        BufReader,
        Read as _,
        Write as _,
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

use co_command::shim::{
    Limit,
    StopSignal,
    Timeout,
};
use co_fixtures::group::{
    FORKS,
    KILLS,
};
use nix::sys::signal::Signal;

type Outcome = Result<(), Box<dyn Error>>;

/// Longer than any command here runs once it is stopped.
const LONG: Duration = Duration::from_secs(20);

/// A timeout of `limit` with GNU's SIGTERM and no kill after it.
fn after(limit: &str) -> Result<Timeout, Box<dyn Error>> {
    Ok(Timeout {
        limit: limit.parse()?,
        signal: "TERM".parse()?,
        kill_after: None,
    })
}

/// A script as a command.
trait Script {
    /// `sh -c script`.
    fn sh(script: impl AsRef<OsStr>) -> Command;
}

impl Script for Command {
    fn sh(script: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(script);
        command
    }
}

/// A limit is seconds or a number with its unit. Break: take `2m` as two seconds; it is no longer `120`.
#[test]
fn a_time_is_seconds_or_a_number_with_its_unit() -> Outcome {
    for (text, same) in [
        ("30s", "30"),
        ("2m", "120"),
        ("1.5h", "5400"),
        ("1d", "86400"),
        ("0m", "0"),
    ] {
        assert_eq!(text.parse::<Limit>()?, same.parse()?, "{text}");
    }
    assert_ne!("2m".parse::<Limit>()?, "2".parse()?);
    for text in ["", "m", "-1", "2x", "1m30s", "nan", "inf"] {
        assert!(text.parse::<Limit>().is_err(), "{text:?}");
    }
    Ok(())
}

/// A signal is a name, with or without SIG, or a number.
#[test]
fn a_signal_is_a_name_or_a_number() -> Outcome {
    for text in ["ABRT", "SIGABRT", "6"] {
        assert_eq!(
            text.parse::<StopSignal>()?,
            StopSignal(Signal::SIGABRT),
            "{text}"
        );
    }
    assert!("NOPE".parse::<StopSignal>().is_err());
    Ok(())
}

/// A command that ends within its limit answers its own code, and 128 and the signal when one ended it. A limit of 0
/// is none.
#[test]
fn a_command_within_its_limit_answers_its_own_code() -> Outcome {
    for (limit, script, code) in [
        ("20", "exit 0", 0),
        ("20", "exit 3", 3),
        ("20", "kill -ABRT $$", 134),
        ("0", "sleep 0.2; exit 4", 4),
    ] {
        assert_eq!(
            after(limit)?.run(&mut Command::sh(script))?,
            code,
            "{script}"
        );
    }
    Ok(())
}

/// At the limit the command and the processes it started are stopped: the pipe that both hold closes.
/// Break: signal the command's process alone; its `sleep` holds the pipe and the read goes on for 60 seconds.
#[test]
fn at_the_limit_the_whole_group_stops() -> Outcome {
    let (mut out, held) = std::io::pipe()?;
    let started = Instant::now();
    let mut command = Command::sh("sleep 60 & wait");
    command.stdout(held);
    assert_eq!(after("0.3")?.run(&mut command)?, 124);
    drop(command);
    out.read_to_end(&mut Vec::new())?;
    assert!(started.elapsed() < LONG, "{:?}", started.elapsed());
    Ok(())
}

/// A child that the command forks as its group is killed ends too. Break: kill the group once, and on macOS its `sleep` holds the
/// pipe for 60 seconds.
#[test]
fn a_child_that_is_forked_at_the_kill_ends_too() -> Outcome {
    for nth in 0..KILLS {
        let (mut out, held) = std::io::pipe()?;
        let started = Instant::now();
        let timeout = Timeout {
            signal: "KILL".parse()?,
            ..after("0.03")?
        };
        let mut command = Command::sh(FORKS);
        command.stdout(held);
        assert_eq!(timeout.run(&mut command)?, 137);
        drop(command);
        out.read_to_end(&mut Vec::new())?;
        assert!(started.elapsed() < LONG, "the group of kill {nth} lives on");
    }
    Ok(())
}

/// Only the command's own group is stopped: a process this test started beside it runs on.
#[test]
fn a_process_beside_the_command_runs_on() -> Outcome {
    let mut beside = Command::sh("read line; exit 7")
        .stdin(Stdio::piped())
        .spawn()?;
    assert_eq!(after("0.2")?.run(&mut Command::sh("sleep 60"))?, 124);
    assert!(beside.try_wait()?.is_none(), "it still runs");
    drop(beside.stdin.take());
    assert_eq!(beside.wait()?.code(), Some(7));
    Ok(())
}

/// A command that takes the signal and ends on its own still ran too long: 124, not its code.
#[test]
fn a_command_that_ends_itself_at_the_signal_answers_124() -> Outcome {
    let mut command = Command::sh("trap 'exit 5' TERM; sleep 60 & wait");
    assert_eq!(after("0.3")?.run(&mut command)?, 124);
    Ok(())
}

/// A command the signal does not end, as SIGURG ends none, is killed after `kill_after`, and answers 137 as under GNU's timeout.
/// Break: leave out the kill; the command runs for its 60 seconds.
#[test]
fn a_command_that_ignores_the_signal_is_killed() -> Outcome {
    let started = Instant::now();
    let timeout = Timeout {
        signal: "URG".parse()?,
        kill_after: Some("0.3".parse()?),
        ..after("0.3")?
    };
    assert_eq!(timeout.run(&mut Command::sh("sleep 60"))?, 137);
    assert!(started.elapsed() < LONG, "{:?}", started.elapsed());
    Ok(())
}

/// The command reads the shim's standard input and writes its output as it goes, not at its end.
#[test]
fn the_command_keeps_the_standard_streams() -> Outcome {
    let (out, held) = std::io::pipe()?;
    let (given, mut give) = std::io::pipe()?;
    let running = std::thread::spawn(move || {
        let mut command = Command::sh("read line; echo \"got $line\"; read line");
        command.stdin(given).stdout(held);
        after("20")
            .and_then(|timeout| Ok(timeout.run(&mut command)?))
            .ok()
    });
    give.write_all(b"one\n")?;
    let mut line = String::new();
    BufReader::new(out).read_line(&mut line)?;
    assert_eq!(line, "got one\n");
    drop(give);
    assert_eq!(
        running.join().ok().flatten(),
        Some(1),
        "`read` at the end of its input"
    );
    Ok(())
}

/// A command that is not there answers 127 and one that cannot run 126, as in a shell.
#[test]
fn a_command_that_does_not_start_answers_as_a_shell_does() -> Outcome {
    for (program, code) in [("/no/such/command", 127), ("/etc/hosts", 126)] {
        let error = after("20")?
            .run(&mut Command::new(program))
            .expect_err("no program there");
        assert_eq!(error.code(), code, "{error}");
    }
    Ok(())
}

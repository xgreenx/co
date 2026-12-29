//! The script by which another machine does several commands in one job.

use std::{
    io::Write as _,
    process::{
        Command,
        Stdio,
    },
};

use co_core::Sha;
use co_run::{
    Each,
    Mark,
};

fn each() -> Each {
    let commit: Sha = "1".repeat(40).parse().expect("a commit");
    Each::of(&commit)
}

/// What the call for `commands`, each a line of a shell, prints, and whether it passed. It gets a line as its input.
fn ran(commands: &[&str]) -> (Vec<String>, bool) {
    let shell = |line: &&str| ["bash", "-c", line].map(str::to_owned);
    let commands: Vec<[String; 3]> = commands.iter().map(shell).collect();
    let words = each().command(commands.iter().map(<[String; 3]>::as_slice));
    let mut call = Command::new(&words[0])
        .args(&words[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("bash runs");
    let mut input = call.stdin.take().expect("an input");
    input.write_all(b"of the call\n").expect("written");
    drop(input);
    let done = call.wait_with_output().expect("its end");
    let said = String::from_utf8(done.stdout).expect("text");
    (
        said.lines().map(str::to_owned).collect(),
        done.status.success(),
    )
}

/// What `said` marks: each beginning by its command's place, each end with the exit code too.
fn marked(said: &[String]) -> Vec<(usize, Option<i32>)> {
    let marks = said.iter().filter_map(|line| each().read(line));
    marks
        .map(|mark| match mark {
            Mark::Begins(at) => (at, None),
            Mark::Ended(at, ending) => (at, Some(ending.code)),
        })
        .collect()
}

/// Breaks: stop at the first command that fails; give one the end of another; lose what goes to the error output; or let the
/// job pass all the same.
#[test]
fn each_command_runs_to_its_end_whatever_became_of_the_others() {
    let (said, passed) =
        ran(&["echo one", "echo \"two words\" >&2; exit 7", "echo three"]);
    assert!(!passed);
    assert_eq!(
        marked(&said),
        [
            (0, None),
            (0, Some(0)),
            (1, None),
            (1, Some(7)),
            (2, None),
            (2, Some(0))
        ]
    );
    for word in ["one", "two words", "three"] {
        assert!(said.iter().any(|line| line == word), "{word}: {said:?}");
    }
    assert!(ran(&["true", "true"]).1);
}

/// Break: join the mark to a last line that has no end.
#[test]
fn a_last_line_without_an_end_hides_no_mark() {
    let (said, _) = ran(&["printf open; exit 3"]);
    assert_eq!(marked(&said), [(0, None), (0, Some(3))]);
    assert!(said.contains(&"open".to_owned()), "{said:?}");
}

/// Break: give a command the input of the call.
#[test]
fn a_command_that_reads_its_input_finds_it_empty() {
    let (said, passed) = ran(&["cat; echo read", "echo next"]);
    assert!(passed);
    for (word, is_said) in [("of the call", false), ("read", true), ("next", true)] {
        assert_eq!(said.iter().any(|line| line == word), is_said, "{said:?}");
    }
}

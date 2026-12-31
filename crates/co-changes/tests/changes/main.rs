//! `co-changes` as it is called: in a folder with notes and a changelog, and in a clone with an origin beside it.

mod notes;
mod number;

use std::{
    fs,
    path::Path,
    process::{
        Command,
        Output,
    },
};

/// How a call ended.
#[derive(Debug, PartialEq, Eq)]
struct Ended {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Ended {
    /// It printed `out`, and nothing else.
    fn well(out: &str) -> Self {
        Self {
            code: Some(0),
            out: out.to_owned(),
            err: String::new(),
        }
    }

    /// It printed nothing but why, on standard error.
    fn told(code: i32, why: &str) -> Self {
        Self {
            code: Some(code),
            out: String::new(),
            err: format!("{why}\n"),
        }
    }
}

impl From<Output> for Ended {
    fn from(output: Output) -> Self {
        Self {
            code: output.status.code(),
            out: String::from_utf8(output.stdout).expect("text"),
            err: String::from_utf8(output.stderr).expect("text"),
        }
    }
}

/// `co-changes` in `folder`.
fn co_changes(folder: &Path, words: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_co-changes"));
    command.args(words).current_dir(folder);
    command
}

/// Writes `file` below `root`, with the folders that it needs.
fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("a folder")).expect("its folder");
    fs::write(path, text).expect("a file");
}

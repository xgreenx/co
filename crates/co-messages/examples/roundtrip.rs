//! Reads every line of the messages log files named on the command line, writes each back through `Record::line`,
//! and prints how many came out byte-equal and the first lines that did not. It reads the files in place and writes
//! nothing beside them: `cargo run --example roundtrip -- <messages folder>/*.jsonl`.

use std::{
    fs,
    io::{
        self,
        Write,
    },
    process::ExitCode,
};

use co_messages::messages::record::Record;

/// How many lines that differ are printed in full.
const SHOWN: usize = 5;

fn main() -> ExitCode {
    let mut out = io::stdout().lock();
    let (mut lines, mut differ) = (0usize, Vec::new());
    for path in std::env::args().skip(1) {
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                let _ = writeln!(out, "{path}: {e}");
                return ExitCode::FAILURE;
            }
        };
        for (number, line) in text
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
        {
            lines += 1;
            let written =
                serde_json::from_str::<Record>(line).and_then(|record| record.line());
            if written.as_deref().ok() != Some(line) {
                differ.push(format!(
                    "{path}:{}: {line}\n  wrote {written:?}",
                    number + 1
                ));
            }
        }
    }
    let _ = writeln!(
        out,
        "{lines} lines, {} byte-equal, {} differ",
        lines - differ.len(),
        differ.len()
    );
    for shown in differ.iter().take(SHOWN) {
        let _ = writeln!(out, "{shown}");
    }
    if differ.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

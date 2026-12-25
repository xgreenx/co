//! Counts what the queue's rule refuses among the shell lines of transcripts, by first words alone.
use std::collections::{BTreeMap, HashSet};
use std::error::Error;
use std::fs::{self, File};
use std::io::{BufRead as _, BufReader};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use std::{env, iter};

use co_cli::cmd::hook::pastqueue::PastQueue;
use co_core::Build;
use co_run::Lanes;
use co_usage::shell::Ran;
use serde::Deserialize;

#[derive(Deserialize)]
struct Line {
    message: Option<Message>,
    timestamp: Option<String>,
}
#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    content: Option<Content>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Blocks(Vec<Block>),
    Other(serde::de::IgnoredAny),
}
#[derive(Deserialize)]
struct Block {
    id: Option<String>,
    name: Option<String>,
    input: Option<Input>,
}
#[derive(Deserialize)]
struct Input {
    command: Option<String>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let lanes = Lanes::of(&Build::at(PathBuf::from(args.next().ok_or("the build folder")?)))?;
    let root = PathBuf::from(args.next().ok_or("the transcripts")?);
    let clones = args.next().ok_or("a part of a clone's path")?;
    let since = SystemTime::now() - Duration::from_secs(7 * 24 * 3600);
    let mut folders = vec![root];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)?.flatten() {
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if entry.path().extension().is_some_and(|end| end == "jsonl")
                && entry.metadata()?.modified()? > since
            {
                files.push(entry.path());
            }
        }
    }
    let (mut lines, mut refused) = (0_u64, 0_u64);
    let mut seen = HashSet::new();
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for file in &files {
        for line in BufReader::new(File::open(file)?).split(b'\n').map_while(Result::ok) {
            if !line.windows(10).any(|part| part == b"\"command\":") {
                continue;
            }
            let Ok(line) = serde_json::from_slice::<Line>(&line) else { continue };
            let Some(Content::Blocks(blocks)) = line.message.and_then(|message| message.content) else { continue };
            for block in blocks {
                let (Some("Bash" | "Monitor"), Some(id)) = (block.name.as_deref(), block.id) else { continue };
                let Some(command) = block.input.and_then(|input| input.command) else { continue };
                if !seen.insert(id) {
                    continue;
                }
                lines += 1;
                if PastQueue::of(&lanes, &command).is_none() {
                    continue;
                }
                refused += 1;
                let day = line.timestamp.as_deref().and_then(|at| at.get(..10)).unwrap_or("?").to_owned();
                *counts.entry(format!("day {day}")).or_default() += 1;
                let all = Ran::all(&command);
                let first = all.iter().find(|ran| PastQueue::of(&lanes, &ran.to_string()).is_some());
                let Some(ran) = first else {
                    *counts.entry("found only in the whole line".to_owned()).or_default() += 1;
                    continue;
                };
                let kind = format!("{} {}", ran.program, ran.args.first().map_or("", |arg| if arg.len() < 14 { arg } else { "…" }));
                let recent = day.as_str() >= clones.as_str();
                let when = if recent { "new" } else { "old" };
                *counts.entry(format!("{when} kind {kind}")).or_default() += 1;
                for set in &ran.set {
                    let name = set.split('=').next().unwrap_or("");
                    *counts.entry(format!("{when} variable {name}")).or_default() += 1;
                }
                if ran.set.is_empty() && all.iter().any(|ran| ran.program == "export") {
                    *counts.entry(format!("{when} export before it")).or_default() += 1;
                }
                for option in ["--list", "--no-run", "--dry-run", "--message-format", "--check", "--fix", "--manifest-path", "--target-dir", "--fork-url"] {
                    if ran.args.iter().any(|arg| arg.starts_with(option)) {
                        *counts.entry(format!("{when} option {option}")).or_default() += 1;
                    }
                }
                let programs: Vec<&str> = all.iter().map(|ran| ran.program.as_str()).take_while(|program| *program != ran.program).collect();
                let shape = programs.iter().find(|program| !["cd", "export", "git", "mkdir", "ls", "echo", "cp", "sed", "rm", "date", "set", "source", "cat", "python3"].contains(program));
                if let Some(other) = shape.filter(|other| other.len() < 16) {
                    *counts.entry(format!("{when} behind {other}")).or_default() += 1;
                }
            }
        }
    }
    println!("{} files, {lines} shell calls, {refused} refused", files.len());
    for (what, count) in counts {
        println!("{count}\t{what}");
    }
    Ok(())
}

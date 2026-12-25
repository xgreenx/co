//! A build or a test that a line starts past the queue, though the queue starts it.

use std::fmt::{self, Display, Formatter};
use std::iter;

use co_run::Lanes;
use co_usage::shell::Ran;

use crate::cmd::hook::heard::SHELLS;

/// The programs that start the command among their arguments.
const STARTERS: [&str; 7] = ["timeout", "gtimeout", "caffeinate", "xargs", "stdbuf", "script", "sudo"];
/// Cargo's short words for what the queue starts.
const SHORT: [(&str, &str); 4] = [("t", "test"), ("b", "build"), ("c", "check"), ("r", "run")];
/// Cargo's options before its command that take the word after them.
const VALUED: [&str; 4] = ["--config", "-Z", "-C", "--color"];

/// The first command of a line that belongs into the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastQueue {
    /// Its program and arguments; none for the queue's own script, whose command stands in one of them.
    command: Option<Vec<String>>,
}

impl PastQueue {
    /// What `line` starts past the queue whose settings are `lanes`, a shell's own line in it included.
    pub fn of(lanes: &Lanes, line: &str) -> Option<PastQueue> {
        Ran::all(line).into_iter().find_map(|ran| {
            let words: Vec<String> = iter::once(ran.program).chain(ran.args).collect();
            PastQueue::started(lanes, &words)
        })
    }

    /// What the command `words` starts past the queue, itself or through a program that starts another.
    fn started(lanes: &Lanes, words: &[String]) -> Option<PastQueue> {
        let (program, args) = words.split_first()?;
        if SHELLS.contains(&program.as_str()) {
            let first = args.iter().position(|arg| !arg.starts_with('-'))?;
            let inline = args[..first].last().is_some_and(|option| option.ends_with('c'));
            // Each time it is a part of what was read before, so this ends.
            return match inline {
                true => PastQueue::of(lanes, &args[first]),
                false => PastQueue::started(lanes, &args[first..]),
            };
        }
        if STARTERS.contains(&program.as_str()) {
            return (0..args.len()).find_map(|at| PastQueue::started(lanes, &args[at..]));
        }
        let command = PastQueue::plain(words);
        lanes.queued_only(&command).then(|| PastQueue {
            command: lanes.admits(&command).is_ok().then_some(command),
        })
    }

    /// `words` as the queue's settings spell them: a program without its folder, cargo's command right behind it and in
    /// full.
    fn plain(words: &[String]) -> Vec<String> {
        let mut words = words.to_vec();
        if let Some((_, name)) = words[0].rsplit_once('/') {
            words[0] = name.to_owned();
        }
        if words[0] != "cargo" {
            return words;
        }
        words.retain(|word| !word.starts_with('+'));
        let mut verb = 1;
        while words.get(verb).is_some_and(|word| word.starts_with('-')) {
            verb += 1 + usize::from(VALUED.contains(&words[verb].as_str()));
        }
        if verb < words.len() {
            let named = words.remove(verb);
            let long = SHORT.iter().find(|(short, _)| *short == named);
            words.insert(1, long.map_or(named, |(_, long)| (*long).to_owned()));
        }
        words
    }
}

impl Display for PastQueue {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("Builds and tests go through the queue here. In the same folder: `co run add --task <task> -- ")?;
        match &self.command {
            Some(command) => f.write_str(&shlex::try_join(command.iter().map(String::as_str)).unwrap_or_default())?,
            None => f.write_str("<command>")?,
        }
        f.write_str("`. It tells you when the run has ended.")
    }
}

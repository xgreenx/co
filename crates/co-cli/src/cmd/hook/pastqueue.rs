//! A build or a test that a line starts past the queue, though the queue starts it.

use std::fmt::{self, Display, Formatter};
use std::iter;
use std::sync::LazyLock;

use co_core::pattern;
use co_run::Lanes;
use co_usage::shell::Ran;
use regex::Regex;

use crate::cmd::hook::closed::Text;
use crate::cmd::hook::heard::SHELLS;

/// A program that a line asks the shell the place of, as `"$(command -v cargo)"`.
static LOOKED_UP: LazyLock<Regex> = pattern!(r"(?:\$\(|`)\s*(?:command -v|which)\s+([\w./-]+)\s*[)`]");

/// A program that starts the command behind its own arguments.
struct Starter {
    name: &'static str,
    /// The letters of its options that take the word after them.
    valued: &'static str,
    /// Its long options that do.
    long: &'static [&'static str],
    /// How many words of its own stand before the command.
    own: usize,
}

const STARTERS: [Starter; 8] = [
    Starter::new("timeout", "ks", &["kill-after", "signal"], 1),
    Starter::new("gtimeout", "ks", &["kill-after", "signal"], 1),
    Starter::new("caffeinate", "tw", &[], 0),
    Starter::new(
        "xargs",
        "EIJLPRSns",
        &["arg-file", "delimiter", "max-args", "max-chars", "max-procs"],
        0,
    ),
    Starter::new("stdbuf", "ioe", &["error", "input", "output"], 0),
    Starter::new("script", "tT", &[], 1),
    Starter::new("rustup", "", &[], 2),
    Starter::new("sudo", "CDRTUghpu", &["chdir", "group", "host", "prompt", "user"], 0),
];
/// A shell's long options that take the word after them.
const SHELL_VALUED: [&str; 2] = ["--init-file", "--rcfile"];
/// Other spellings of what the queue starts, each with the words its settings use.
const SPELLED: [(&[&str], &[&str]); 10] = [
    (&["cargo", "t"], &["cargo", "test"]),
    (&["cargo", "b"], &["cargo", "build"]),
    (&["cargo", "c"], &["cargo", "check"]),
    (&["cargo", "r"], &["cargo", "run"]),
    (&["forge", "t"], &["forge", "test"]),
    (&["forge", "b"], &["forge", "build"]),
    (&["playwright"], &["npx", "playwright"]),
    (&["npm", "exec", "playwright"], &["npx", "playwright"]),
    (&["pnpm", "exec", "playwright"], &["npx", "playwright"]),
    (&["pnpm", "playwright"], &["npx", "playwright"]),
];
/// Cargo's options before its command that take the word after them.
const VALUED: [&str; 4] = ["--config", "-Z", "-C", "--color"];

/// The first command of a line that belongs into the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastQueue {
    /// Its program and arguments, as the queue's settings spell them.
    command: Vec<String>,
    /// The variables that the line sets for it alone.
    set: Vec<String>,
}

impl Starter {
    const fn new(name: &'static str, valued: &'static str, long: &'static [&'static str], own: usize) -> Starter {
        Starter {
            name,
            valued,
            long,
            own,
        }
    }

    /// The command that `args` start.
    fn command<'w>(&self, args: &'w [String]) -> &'w [String] {
        let mut at = 0;
        while let Some(option) = args.get(at).and_then(|word| word.strip_prefix('-')) {
            let mut letters = option.chars();
            let alone = letters.next().filter(|_| letters.next().is_none());
            let long = option.strip_prefix('-').is_some_and(|name| self.long.contains(&name));
            at += 1 + usize::from(long || alone.is_some_and(|letter| self.valued.contains(letter)));
        }
        let set = args
            .iter()
            .skip(at)
            .take_while(|word| self.name == "sudo" && word.contains('='))
            .count();
        args.get(at + self.own + set..).unwrap_or_default()
    }
}

impl PastQueue {
    /// What `line` starts past the queue whose settings are `lanes`, a shell's own line in it and what stands in a
    /// `$(…)` included.
    pub fn of(lanes: &Lanes, line: &str) -> Option<PastQueue> {
        // Read again, a heredoc's operator would open one that takes in the commands behind it.
        let line = Ran::unfed(line);
        let line = LOOKED_UP.replace_all(&line, "$1");
        let own = Ran::all(&line).into_iter().find_map(|ran| {
            let words: Vec<String> = iter::once(ran.program).chain(ran.args).collect();
            let past = PastQueue::started(lanes, &words)?;
            let set = ran.set.into_iter().chain(past.set).collect();
            Some(PastQueue { set, ..past })
        });
        own.or_else(|| {
            let inner = Text::Line.inner(&line);
            inner.into_iter().find_map(|inner| PastQueue::of(lanes, inner.line))
        })
    }

    /// What the command `words` starts past the queue, itself or through a program that starts another.
    fn started(lanes: &Lanes, words: &[String]) -> Option<PastQueue> {
        let (program, args) = words.split_first()?;
        if SHELLS.contains(&program.as_str()) {
            let (mut first, mut inline) = (0, false);
            while let Some(option) = args.get(first).filter(|arg| arg.starts_with(['-', '+'])) {
                let long = option.starts_with("--");
                inline |= !long && option.contains('c');
                first += 1 + match long {
                    true => usize::from(SHELL_VALUED.contains(&option.as_str())),
                    false => option.matches(['o', 'O']).count(),
                };
            }
            // Each time it is a part of what was read before, so this ends.
            return match inline {
                true => PastQueue::of(lanes, args.get(first)?),
                false => PastQueue::started(lanes, args.get(first..)?),
            };
        }
        if let Some(starter) = STARTERS.iter().find(|starter| starter.name == program) {
            return PastQueue::started(lanes, starter.command(args));
        }
        let command = PastQueue::plain(words);
        lanes.queued_only(&command).then(|| PastQueue {
            command,
            set: Vec::new(),
        })
    }

    /// `words` as the queue's settings spell them: a program without its folder, and cargo's command right behind it.
    fn plain(words: &[String]) -> Vec<String> {
        let mut words = words.to_vec();
        if let Some((_, name)) = words[0].rsplit_once('/') {
            words[0] = name.to_owned();
        }
        if words[0] == "cargo" {
            words.retain(|word| !word.starts_with('+'));
            let mut verb = 1;
            while words.get(verb).is_some_and(|word| word.starts_with('-')) {
                verb += 1 + usize::from(VALUED.contains(&words[verb].as_str()));
            }
            if verb < words.len() {
                words[1..=verb].rotate_right(1);
            }
        }
        if words[0] == "pnpm" {
            if let Some(folder) = words.get(1).and_then(|word| word.strip_prefix("--dir=")) {
                let folder = folder.to_owned();
                words.splice(1..2, ["-C".to_owned(), folder]);
            }
            let within = words
                .get(1)
                .is_some_and(|word| ["--dir", "-C"].contains(&word.as_str()));
            if within {
                words[1] = "-C".to_owned();
            }
            let verb = if within { 3 } else { 1 };
            if words.get(verb..verb + 2).is_some_and(|said| said == ["run", "test"]) {
                words.remove(verb);
            }
        }
        let spelled = SPELLED
            .iter()
            .find(|(said, _)| words.len() >= said.len() && words.iter().zip(*said).all(|(word, said)| word == said));
        if let Some((said, meant)) = spelled {
            words.splice(..said.len(), meant.iter().map(|word| (*word).to_owned()));
        }
        words
    }
}

impl Display for PastQueue {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("Builds and tests go through the queue here. In the same folder: `")?;
        for set in &self.set {
            // Quoted as a whole it would be a program's name.
            let (name, value) = set.split_once('=').unwrap_or((set, ""));
            write!(f, "{name}={} ", shlex::try_quote(value).unwrap_or_default())?;
        }
        f.write_str("co run add --task <task> -- ")?;
        f.write_str(&shlex::try_join(self.command.iter().map(String::as_str)).unwrap_or_default())?;
        f.write_str("`. It tells you when the run has ended.")?;
        if !self.set.is_empty() {
            f.write_str(" A variable reaches a run on this machine alone, not one that goes to another.")?;
        }
        Ok(())
    }
}

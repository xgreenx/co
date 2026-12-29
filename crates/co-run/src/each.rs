//! One job on another machine that does several commands one after another, each with an end and an output of its own.

use std::time::Duration;

use co_core::Sha;

/// What the machine runs around the commands.
const SCRIPT: &str = include_str!("each.sh");

/// The mark by which the lines of the machine's script are told from those of the commands. It names the job's commit, which
/// no output of a test on that commit holds by chance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Each(String);

/// What a line of the script says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// What follows is of the command at this place, from 0 on.
    Begins(usize),
    /// The command at this place is over.
    Ended(usize, Ending),
}

/// How one of the commands ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ending {
    /// Its exit code.
    pub code: i32,
    /// How long it took.
    pub took: Duration,
}

impl Each {
    /// The mark of a job on `commit`.
    pub fn of(commit: &Sha) -> Each {
        Each(format!("each on {commit}:"))
    }

    /// The one call that does `commands` in their order.
    pub fn command<'c>(
        &self,
        commands: impl IntoIterator<Item = &'c [String]>,
    ) -> Vec<String> {
        let mut call = ["bash", "-c", SCRIPT, "each", &self.0]
            .map(str::to_owned)
            .to_vec();
        for words in commands {
            call.push(words.len().to_string());
            call.extend(words.iter().cloned());
        }
        call
    }

    /// What `line` of the job's output marks; none for a line of a command.
    pub fn read(&self, line: &str) -> Option<Mark> {
        let mut words = line.strip_prefix(&self.0)?.split_whitespace();
        let at = words.next()?.parse::<usize>().ok()?.checked_sub(1)?;
        match words.next()? {
            "begins" => Some(Mark::Begins(at)),
            "ended" => {
                let code = words.next()?.parse().ok()?;
                let took = Duration::from_secs(words.next()?.parse().ok()?);
                Some(Mark::Ended(at, Ending { code, took }))
            }
            _ => None,
        }
    }
}

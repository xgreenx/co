//! How a tool call looks for code: with a program that searches files, or by its name with `co code`.

use crate::cmd::hook::call::ToolCall;

/// The programs that search files.
const SEARCHES: [&str; 4] = ["grep", "rg", "egrep", "ugrep"];
/// The options of these programs whose value is the next word, by their last letters or whole.
const VALUED: [&str; 6] = ["A", "B", "C", "m", "t", "g"];
const VALUED_LONG: [&str; 6] = [
    "--after-context",
    "--before-context",
    "--context",
    "--max-count",
    "--type",
    "--glob",
];
/// The options of git before its command whose value is the next word.
const GIT_VALUED: [&str; 2] = ["-C", "-c"];

/// A search of a tool call.
pub trait Searches {
    /// Whether it searches files, for whatever text. A search in what another program prints is none.
    fn searches(&self) -> bool;

    /// Whether it reads code by its name, with `co code`.
    fn reads_by_name(&self) -> bool;
}

impl Searches for ToolCall {
    fn searches(&self) -> bool {
        match &*self.tool_name {
            "Grep" => self.tool_input.pattern.is_some(),
            "Bash" => {
                let line = self.tool_input.command.as_deref().unwrap_or_default();
                let line = line.split("<<").next().unwrap_or_default();
                line.split([';', '&', '\n']).any(is_search)
            }
            _ => false,
        }
    }

    fn reads_by_name(&self) -> bool {
        let typed: Vec<&str> = self.tool_input.typed().collect();
        typed
            .windows(2)
            .any(|two| two[0].rsplit('/').next() == Some("co") && two[1] == "code")
    }
}

/// Whether `command` searches files for something; not where it searches what a program before it prints.
fn is_search(command: &str) -> bool {
    let mut words = command.split_whitespace();
    let mut program = words.next();
    if program == Some("git") {
        program = behind_options(&mut words, |word| GIT_VALUED.contains(&word));
    }
    let name = program.and_then(|program| program.rsplit('/').next());
    name.is_some_and(|name| SEARCHES.contains(&name))
        && behind_options(&mut words, is_valued).is_some()
}

/// The first of `words` that is no option, nor the value of one that `is_valued`.
fn behind_options<'w>(
    words: &mut impl Iterator<Item = &'w str>,
    is_valued: impl Fn(&str) -> bool,
) -> Option<&'w str> {
    loop {
        let word = words.next()?;
        if !word.starts_with('-') {
            return Some(word);
        }
        if is_valued(word) {
            words.next();
        }
    }
}

/// Whether the value of the option `word` of a search is the next word.
fn is_valued(word: &str) -> bool {
    let is_short = !word.starts_with("--");
    let takes = |letter: &&str| is_short && word.ends_with(*letter);
    VALUED_LONG.contains(&word) || VALUED.iter().any(takes)
}

//! The commands a Bash line runs, each a program and its arguments, for a hook that
//! looks at what a member ran. It reads
//! words, not a whole shell: quotes, escapes, comments and heredoc bodies are honoured, and a command inside a quoted
//! substitution is not seen.

use std::collections::HashMap;
use std::fmt;
use std::iter;
use std::sync::LazyLock;

use co_core::shlex::Lexer;
use regex::{Captures, Regex};

/// What ends a command; the lexer hands each run of these over as a word of its own.
const BETWEEN: &str = ";|&()\n";
/// The words that can stand before a command's program.
const BEFORE: [&str; 13] = [
    "{", "!", "if", "then", "else", "elif", "while", "until", "do", "time", "nohup", "command", "exec",
];
/// The programs that run the command after them, past options of their own.
const RUNNERS: [&str; 2] = ["nice", "env"];
/// A heredoc's operator and its end word.
static HEREDOC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?:^|[^<])<<-?\s*['"]?(\w+)['"]?"#).expect("a valid pattern"));
/// Standard error or output sent where the other goes, as in `2>&1`.
static REDIRECT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d?>&\d").expect("a valid pattern"));
/// Output and errors sent to one file, as in `&> log`, and a file written over whatever the shell's options say, as in
/// `>| log`: operators the lexer would split.
static WHOLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&>|>\|").expect("a valid pattern"));
/// A variable set before a program, as in `CI=1 cargo test`.
static SET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w+=").expect("a valid pattern"));
/// A variable set on a line, and its value.
static ASSIGNED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)(?:^|[\s;&|(])(\w+)=("[^"\n]*"|'[^'\n]*'|[^\s;&|)]*)"#).expect("a valid pattern")
});
/// A variable read, as `$NAME` or `${NAME}`.
static VARIABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\{?(\w+)\}?").expect("a valid pattern"));

/// One command of a line.
#[derive(Debug, PartialEq, Eq)]
pub struct Ran {
    /// The program's name, without its folder.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// The files its output is sent to with `>` or `>>`, as the line spells them.
    pub into: Vec<String>,
    /// What the line does after it.
    pub then: Then,
}

impl fmt::Display for Ran {
    /// The program and its arguments, one blank between them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.program)?;
        self.args.iter().try_for_each(|arg| write!(f, " {arg}"))
    }
}

/// What a line does after a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// Its output goes to the next command, and its exit code is lost.
    Pipe,
    /// The next command runs when this one passed.
    And,
    /// Anything else, the line's end included.
    Other,
}

impl Then {
    /// What the operators `between` two commands say; parentheses and line ends beside them change nothing.
    fn of(between: &str) -> Then {
        match between.replace(['(', ')', '\n'], "").as_str() {
            "|" | "|&" => Then::Pipe,
            "&&" => Then::And,
            _ => Then::Other,
        }
    }
}

impl Ran {
    /// Each command `line` runs, in order. A line whose quotes do not close reads up to there.
    pub fn all(line: &str) -> Vec<Ran> {
        let script = Ran::without_heredocs(line).replace("\\\n", " ");
        let script = REDIRECT.replace_all(&script, " ");
        let script = WHOLE.replace_all(&script, ">");
        let mut words = Lexer::punctuated(&script, BETWEEN, " \t\r")
            .map_while(Result::ok)
            .peekable();
        let between = |word: &String| !word.is_empty() && word.chars().all(|c| BETWEEN.contains(c));
        let mut all = Vec::new();
        while words.peek().is_some() {
            let command: Vec<String> = iter::from_fn(|| words.next_if(|word| !between(word))).collect();
            let operators: String = iter::from_fn(|| words.next_if(between)).collect();
            all.extend(Ran::of(&command, Then::of(&operators)));
        }
        all
    }

    /// The command `words` spell, past what can stand before a program; none when nothing is left.
    fn of(words: &[String], then: Then) -> Option<Ran> {
        let into = Ran::redirected(words);
        let mut run_by_another = false;
        let mut words = words.iter().skip_while(|word| {
            run_by_another |= RUNNERS.contains(&word.as_str());
            let option = word.starts_with('-') || word.bytes().all(|b| b.is_ascii_digit());
            BEFORE.contains(&word.as_str())
                || RUNNERS.contains(&word.as_str())
                || SET.is_match(word)
                || run_by_another && option
        });
        let program = words.next()?;
        Some(Ran {
            program: program.rsplit('/').next().unwrap_or(program).to_owned(),
            args: words.cloned().collect(),
            into,
            then,
        })
    }

    /// The files `words` send output to: each the rest of a word after its `>`, or the next word.
    fn redirected(words: &[String]) -> Vec<String> {
        let after = |(at, word): (usize, &String)| {
            let (_, file) = word.rsplit_once('>').filter(|_| !word.contains(char::is_whitespace))?;
            if file.is_empty() {
                words.get(at + 1).cloned()
            } else {
                Some(file.to_owned())
            }
        };
        words.iter().enumerate().filter_map(after).collect()
    }

    /// The files and folders the command writes to: where its output goes, each file of `tee`, and the target of `cp`
    /// and `mv`.
    pub fn written(&self) -> Vec<&str> {
        let into = self.into.iter().map(String::as_str);
        let named = self.args.iter().map(String::as_str).filter(|arg| !arg.starts_with('-'));
        match self.program.as_str() {
            "tee" => into.chain(named).collect(),
            "cp" | "mv" => {
                // Their target is the last file named before a redirect.
                let target = named.take_while(|arg| !arg.contains('>')).last();
                into.chain(target).collect()
            }
            _ => into.collect(),
        }
    }

    /// `line` with each `$NAME` and `${NAME}` it sets itself, and `home` for `$HOME`, in place; a name set twice reads
    /// as its last value from there on.
    pub fn with_variables(line: &str, home: &str) -> String {
        let script = Ran::without_heredocs(line);
        let mut values = HashMap::from([("HOME".to_owned(), home.to_owned())]);
        let mut whole = String::new();
        let mut from = 0;
        for set in ASSIGNED.captures_iter(&script) {
            let (name, value) = (&set[1], set.get(2).map_or("", |value| value.as_str()));
            let end = set.get_match().end();
            whole.push_str(&Ran::filled(&script[from..end], &values));
            values.insert(name.to_owned(), Ran::filled(value.trim_matches(['"', '\'']), &values));
            from = end;
        }
        whole.push_str(&Ran::filled(&script[from..], &values));
        whole
    }

    /// `text` with each variable `values` holds in place.
    fn filled(text: &str, values: &HashMap<String, String>) -> String {
        let value = |name: &Captures<'_>| values.get(&name[1]).cloned().unwrap_or_else(|| name[0].to_owned());
        VARIABLE.replace_all(text, value).into_owned()
    }

    /// What the program is asked to do: its first argument that is no option, past the folder of `-C` and the setting
    /// of `-c`.
    pub fn verb(&self) -> Option<&str> {
        let mut args = self.args.iter().map(String::as_str);
        while let Some(arg) = args.next() {
            match arg {
                "-C" | "-c" => {
                    args.next();
                }
                _ if arg.starts_with(['-', '+']) => {}
                _ => return Some(arg),
            }
        }
        None
    }

    /// `line` without the bodies of its heredocs and without its comment lines, whose apostrophes open no quote.
    pub fn without_heredocs(line: &str) -> String {
        let mut script = String::new();
        let mut ends: Vec<String> = Vec::new();
        for text in line.lines() {
            match ends.first() {
                Some(end) if text.trim() == end => {
                    ends.remove(0);
                }
                Some(_) => {}
                None if text.trim_start().starts_with('#') => {}
                None => {
                    ends.extend(HEREDOC.captures_iter(text).map(|found| found[1].to_owned()));
                    script.push_str(text);
                    script.push('\n');
                }
            }
        }
        script
    }
}

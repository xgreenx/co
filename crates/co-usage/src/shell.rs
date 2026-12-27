//! The commands a Bash line runs, each a program and its arguments. It reads words, not a whole shell: quotes, escapes,
//! comments and heredoc bodies are honoured, and a command inside a quoted substitution is not seen.

use std::{
    collections::{
        BTreeMap,
        HashMap,
        HashSet,
        VecDeque,
    },
    iter,
    mem,
    ptr,
    sync::LazyLock,
};

use co_core::pattern;
use co_shlex::Lexer;
use regex::{
    Captures,
    Match,
    Regex,
};

/// What ends a command; the lexer hands each run of these over as a word of its own.
const BETWEEN: &str = ";|&()\n";
/// The signs that open a file for a command.
const OPENERS: [char; 2] = ['<', '>'];
/// Stand for these signs in quotes, or behind a backslash, while a line is read: there they are text, and neither open
/// a file nor end a command, as the one that ends a `find -exec`.
const QUOTED: [(char, char); 5] = [
    (';', '\u{F8FB}'),
    ('>', '\u{F8FF}'),
    ('<', '\u{F8FE}'),
    ('(', '\u{F8FD}'),
    (')', '\u{F8FC}'),
];
/// Stands before a word that goes on right behind a closed bracket, as the `/notes` of `$(pwd)/notes`.
const JOINS: char = '\u{F8FA}';
/// The words that can stand before a command's program.
const BEFORE: [&str; 13] = [
    "{", "!", "if", "then", "else", "elif", "while", "until", "do", "time", "nohup",
    "command", "exec",
];
/// The programs that run the command after them, past options of their own.
const RUNNERS: [&str; 2] = ["nice", "env"];
/// A heredoc's operator and its end word.
static HEREDOC: LazyLock<Regex> = pattern!(r#"(?:^|[^<])(<<)-?\s*['"]?(\w+)['"]?"#);
/// Standard error or output sent where the other goes, as in `2>&1`.
static REDIRECT: LazyLock<Regex> = pattern!(r"\d?>&\d");
/// Output and errors sent to one file, as in `&> log` and `>& log`, and a file written over whatever the shell's options say, as in
/// `>| log`: operators the lexer would split.
static WHOLE: LazyLock<Regex> = pattern!(r"&>|>&|>\|");
/// A closed bracket with the first letter of a word right behind it.
static JOINED: LazyLock<Regex> = pattern!(r"\)([^\s;|&()<>])");
/// A variable set before a program, as in `CI=1 cargo test`.
static SET: LazyLock<Regex> = pattern!(r"^\w+=");
/// A variable set on a line, and its value, with what a `$(…)` in it runs.
static ASSIGNED: LazyLock<Regex> = pattern!(
    r#"(?m)(?:^|[\s;&|(])(\w+)=("[^"\n]*"|'[^'\n]*'|\((?:\$\([^()\n]*\)|[^()])*\)|(?:\$\([^()\n]*\)|[^\s;&|)])*)"#
);
/// A variable read, as `$NAME`, `${NAME}`, `${=NAME}`, or words of a list, as `${NAME[@]}` or `${NAME[1]}`: any reads
/// as all, except `${=NAME}`, which reads a scalar alone when the line does not name `IFS`.
static VARIABLE: LazyLock<Regex> =
    pattern!(r"\$(?:\{=(\w+)\}|\{?(\w+)(?:\[(?:@|\*|-?\d+)\]\})?\}?)");
/// A `for` over words, with its name and the words.
static LOOP: LazyLock<Regex> = pattern!(r"\bfor[ \t]+(\w+)[ \t]+in[ \t]+([^;\n]+)");
/// A word of a loop that the line holds itself: plain or quoted, with the names of variables in it but
/// between single quotes.
static WORD: LazyLock<Regex> = pattern!(
    r#"(?:'[^'$`\\*?,{}\n]+'|"(?:[^"$`\\*?,{}\n]|\$\w|\$\{\w+\})+"|[\w./~+@:=-]|\$\w|\$\{\w+\})+"#
);
/// Plain words that an `echo` prints into the line.
static ECHOED: LazyLock<Regex> =
    pattern!(r#"\$\(\s*echo\s+([^-\s()`$\\;|&<>"'*?\[{][^()`$\\;|&<>"'*?\[{\n]*)\)"#);
/// All words of a list in quotes, each a word of its own there.
static LISTED: LazyLock<Regex> = pattern!(r#""(\$\{\w+\[@\]\})""#);

/// The most text that a line's variables are filled in with, in bytes: `A=$A$A` doubles a value each time.
const FILLED: usize = 1 << 20;
/// The most ways to give the variables of a line their values: each is judged as a line of its own.
const MOST_WAYS: usize = 1_000;

/// One command of a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    /// The variables set for it alone, as in `CI=1 cargo test`, each with its value.
    pub set: Vec<String>,
    /// The program's name, without its folder; empty where a sign alone opens a file, as in `> notes`.
    pub program: String,
    /// The program as the line spells it.
    pub spelled: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// The files its output is sent to with `>` or `>>`, as the line spells them.
    pub into: Vec<String>,
    /// The files its input is read from with `<`, as the line spells them.
    pub from: Vec<String>,
    /// What the line does after it.
    pub then: Then,
    /// Whether nothing stands before its program: no `(` or `{`, no word such as `if` or `env`, no variable, no file.
    pub leads: bool,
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

/// How a variable reference reads its value.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadKind {
    Plain,
    Split,
}

/// Whether `${=NAME}` expands scalars in a line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WordSplit {
    Expand,
    Keep,
}

/// Replaces known variables in text within a remaining byte budget.
struct Filler {
    word_split: WordSplit,
    left: usize,
}

impl Filler {
    /// A filler for `line` and its unfed `script` with the full [`FILLED`] budget.
    fn of(line: &str, script: &str) -> Filler {
        let word_split = match line.contains("IFS") || script.contains("IFS") {
            true => WordSplit::Keep,
            false => WordSplit::Expand,
        };
        Filler {
            word_split,
            left: FILLED,
        }
    }

    /// Whether a reference of `kind` expands under this filler.
    fn expands(&self, kind: ReadKind) -> bool {
        kind == ReadKind::Plain || self.word_split == WordSplit::Expand
    }

    /// `script` with its names in place, where each of `sets` gives a name its value from its end on, until the name has
    /// the one `chosen` for it. None where that is longer than `self.left`.
    fn read_with(
        &mut self,
        script: &str,
        sets: &[(&str, Held, usize)],
        chosen: &HashMap<&str, &Held>,
    ) -> Option<String> {
        let mut now: HashMap<String, Held> = HashMap::new();
        let mut settled = HashSet::new();
        let mut whole = String::new();
        let mut from = 0;
        for (name, value, end) in sets {
            whole.push_str(&self.filled_whole(&script[from..*end], &now)?);
            if !settled.contains(name) {
                // It may be made of what the names hold here, its own among them.
                let value_now = self.filled_whole(value.text(), &now)?;
                now.insert((*name).to_owned(), value.with_text(value_now));
                if chosen.get(name).is_some_and(|chosen| *chosen == value) {
                    settled.insert(*name);
                }
            }
            from = *end;
        }
        whole.push_str(&self.filled_whole(&script[from..], &now)?);
        Some(whole)
    }

    /// `text` with each variable `values` holds in place; none where that is longer than `self.left`, which it takes from.
    fn filled_whole(
        &mut self,
        text: &str,
        values: &HashMap<String, Held>,
    ) -> Option<String> {
        let held = VARIABLE.captures_iter(text).filter_map(|found| {
            let (name, kind) = Ran::variable(&found)?;
            values.get(name)?.read(kind, self.word_split)
        });
        self.left = self
            .left
            .checked_sub(text.len() + held.map(str::len).sum::<usize>())?;
        let mut fresh = Filler {
            word_split: self.word_split,
            left: FILLED,
        };
        Some(fresh.filled(text, values))
    }

    /// `text` with each variable `values` holds in place, as long as `self.left` has room for its value.
    fn filled(&mut self, text: &str, values: &HashMap<String, Held>) -> String {
        let value = |found: &Captures<'_>| {
            let value = Ran::variable(found)
                .and_then(|(name, kind)| values.get(name)?.read(kind, self.word_split))
                .filter(|value| value.len() <= self.left);
            self.left -= value.map_or(0, str::len);
            value.map_or_else(|| found[0].to_owned(), str::to_owned)
        };
        VARIABLE.replace_all(text, value).into_owned()
    }
}

/// What a variable holds, and whether it was set as a list `NAME=(…)`.
#[derive(Clone, PartialEq, Eq)]
enum Held {
    Scalar(String),
    List(String),
}

impl Held {
    /// What a variable set to `value` reads as.
    fn of(value: &str) -> Option<Held> {
        match value.strip_prefix('(') {
            // On one line and without its brackets, which would end the command it stands in.
            Some(list) => list
                .strip_suffix(')')
                .map(|words| Held::List(words.trim().replace('\n', " "))),
            None => Some(Held::Scalar(Ran::bare(value))),
        }
    }

    /// Its text.
    fn text(&self) -> &str {
        match self {
            Held::Scalar(text) | Held::List(text) => text,
        }
    }

    /// Its text when read; `${=NAME}` reads a scalar alone when `word_split` allows it, leaving lists and `IFS` lines
    /// as written.
    fn read(&self, kind: ReadKind, word_split: WordSplit) -> Option<&str> {
        match (self, kind, word_split) {
            (Held::Scalar(text), ReadKind::Plain, _) => Some(text),
            (Held::Scalar(text), ReadKind::Split, WordSplit::Expand) => Some(text),
            (Held::List(text), ReadKind::Plain, _) => Some(text),
            (Held::Scalar(_), ReadKind::Split, WordSplit::Keep)
            | (Held::List(_), ReadKind::Split, _) => None,
        }
    }

    /// Same kind as `self` with `text`.
    fn with_text(&self, text: String) -> Held {
        match self {
            Held::Scalar(_) => Held::Scalar(text),
            Held::List(_) => Held::List(text),
        }
    }
}

impl Ran {
    /// Each command `line` runs, in order. A line whose quotes do not close reads up to there.
    pub fn all(line: &str) -> Vec<Ran> {
        let script = Ran::with_quoted(&Ran::without_heredocs(line).replace("\\\n", " "));
        let script = REDIRECT.replace_all(&script, " ");
        let script = WHOLE.replace_all(&script, ">");
        let script = JOINED.replace_all(&script, format!("){JOINS}$1"));
        let mut words = Lexer::punctuated(&script, BETWEEN, " \t\r")
            .map_while(Result::ok)
            .peekable();
        let between =
            |word: &String| !word.is_empty() && word.chars().all(|c| BETWEEN.contains(c));
        // Each command, whether a bracket opens behind it, and what it does with the next.
        let mut read: Vec<(Vec<String>, bool, Then)> = Vec::new();
        // The command that each open bracket stands among the words of, if any.
        let mut open = Vec::new();
        let mut around = None;
        while words.peek().is_some() {
            let mut command: Vec<String> =
                iter::from_fn(|| words.next_if(|word| !between(word))).collect();
            let operators: String = iter::from_fn(|| words.next_if(between)).collect();
            let joined = command.first().is_some_and(|word| word.starts_with(JOINS));
            if joined {
                command[0].remove(0);
            }
            let then = Then::of(&operators);
            let at = match around.take().filter(|_| !command.is_empty()) {
                // The words behind the bracket belong to the command that it stands in.
                Some(at) => {
                    let (words, _, next): &mut (Vec<String>, bool, Then) = &mut read[at];
                    // What `<(…)` opens has no name.
                    words.pop_if(|word| word == "<");
                    if let Some(word) = words.last_mut().filter(|_| joined) {
                        word.push_str(&command.remove(0));
                    }
                    words.append(&mut command);
                    *next = then;
                    at
                }
                None => {
                    read.push((command, operators.trim_end().ends_with('('), then));
                    read.len() - 1
                }
            };
            for (place, operator) in operators.chars().enumerate() {
                around = None;
                match operator {
                    '(' => {
                        let last = read[at].0.last().filter(|_| place == 0);
                        open.push(
                            last.is_some_and(|word| word.ends_with(['$', '<']))
                                .then_some(at),
                        );
                    }
                    ')' => around = open.pop().flatten(),
                    _ => {}
                }
            }
        }
        let mut all = Vec::new();
        let mut opened = false;
        for (command, opens, then) in read {
            let leads = !mem::replace(&mut opened, opens);
            let ran = Ran::of(&command, then);
            // One that is left out, as a bare `A=1` or `{`, stands before the next.
            opened |= ran.is_none();
            all.extend(ran.map(|ran| Ran {
                leads: leads && ran.leads,
                ..ran
            }));
        }
        all
    }

    /// `line` with what [`QUOTED`] holds for each of its signs in quotes or after a backslash.
    fn with_quoted(line: &str) -> String {
        let mut quote = None;
        let mut escaped = false;
        let mark = |c| {
            let text = escaped || quote.is_some();
            match c {
                _ if escaped => escaped = false,
                '\\' if quote != Some('\'') => escaped = true,
                '\'' | '"' if quote.is_none() => quote = Some(c),
                _ if quote == Some(c) => quote = None,
                _ => {}
            }
            if !text {
                return c;
            }
            let quoted = QUOTED.iter().find(|(sign, _)| c == *sign);
            quoted.map_or(c, |(_, stands)| *stands)
        };
        line.chars().map(mark).collect()
    }

    /// Whether `line` reads to its end: each quote closes.
    pub fn reads_whole(line: &str) -> bool {
        let script = Ran::without_heredocs(line).replace("\\\n", " ");
        Lexer::punctuated(&script, BETWEEN, " \t\r").all(|word| word.is_ok())
    }

    /// The command `words` spell, past what can stand before a program; none when it runs nothing and opens no file.
    fn of(words: &[String], then: Then) -> Option<Ran> {
        let (into, from) = (Ran::redirected(words, '>'), Ran::redirected(words, '<'));
        let mut run_by_another = false;
        let mut unsets = false;
        let mut opens = false;
        let mut set = Vec::new();
        let first = words.first();
        let mut words = words.iter().skip_while(|word| {
            if mem::take(&mut opens) {
                return true;
            }
            if word
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .starts_with(OPENERS)
            {
                // A sign alone stands before its file.
                opens = word.ends_with(OPENERS);
                return true;
            }
            if mem::replace(
                &mut unsets,
                run_by_another && ["-C", "-P", "-u", "--unset"].contains(&word.as_str()),
            ) {
                // These of `env` take the word after them.
                return true;
            }
            let sets = SET.is_match(word);
            if sets {
                set.push(Ran::unquoted(word));
            }
            run_by_another |= RUNNERS.contains(&word.as_str());
            let option =
                word.starts_with('-') || word.bytes().all(|b| b.is_ascii_digit());
            BEFORE.contains(&word.as_str())
                || RUNNERS.contains(&word.as_str())
                || sets
                || run_by_another && option
        });
        // A file can stand right on the program's name, as in `sort<notes`.
        let word = words.next();
        let leads = word
            .zip(first)
            .is_some_and(|(word, first)| ptr::eq(word, first));
        let program = word.and_then(|word| word.split(OPENERS).next());
        let program = program.map(Ran::unquoted).unwrap_or_default();
        if program.is_empty() && into.is_empty() && from.is_empty() {
            return None;
        }
        let args = words.map(|word| Ran::unquoted(word)).collect();
        Some(Ran {
            set,
            program: program.rsplit('/').next().unwrap_or(&program).to_owned(),
            spelled: program,
            args,
            into,
            from,
            then,
            leads,
        })
    }

    /// The files that stand after `sign` in `words`: each the rest of a word after it, or the next word.
    fn redirected(words: &[String], sign: char) -> Vec<String> {
        let after = |(at, word): (usize, &String)| {
            let (_, file) = word
                .rsplit_once(sign)
                .filter(|_| !word.contains(char::is_whitespace))?;
            if file.is_empty() {
                words.get(at + 1).cloned()
            } else {
                Some(file.to_owned())
            }
        };
        let files = words.iter().enumerate().filter_map(after);
        files.map(|file| Ran::unquoted(&file)).collect()
    }

    /// `word` with the signs that [`QUOTED`] stands for.
    fn unquoted(word: &str) -> String {
        let sign = |c| {
            QUOTED
                .iter()
                .find(|(_, stands)| *stands == c)
                .map_or(c, |(sign, _)| *sign)
        };
        word.chars().map(sign).collect()
    }

    /// The files and folders the command writes to: where its output goes, each file of `tee`, and the target of `cp`
    /// and `mv`.
    pub fn written(&self) -> Vec<&str> {
        let into = self.into.iter().map(String::as_str);
        let named = self
            .args
            .iter()
            .map(String::as_str)
            .filter(|arg| !arg.starts_with('-'));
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
    /// as its last value from there on. It holds no heredoc's text and no heredoc's operator, so what is read from it
    /// again opens none. A list reads as its words, except through `${=NAME}`, which reads a scalar alone and stays as
    /// written when the line names `IFS`. A name past [`FILLED`] stays as it is spelled.
    pub fn with_variables(line: &str, home: &str) -> String {
        Ran::with(line, home, Held::of)
    }

    /// The same, where a variable that holds a list or what a command prints stays as it stands.
    pub fn with_known_variables(line: &str, home: &str) -> String {
        Ran::with(line, home, |value| {
            let known =
                !value.starts_with('(') && !value.contains("$(") && !value.contains('`');
            known.then(|| Held::Scalar(Ran::bare(value)))
        })
    }

    /// A variable's value without the quotes round it.
    fn bare(value: &str) -> String {
        value.trim_matches(['"', '\'']).to_owned()
    }

    /// `line` without its heredocs, and with none of their operators, which would open one when it is read again. The
    /// words of a list stand without the quotes round them all, and what an `echo` prints into the line stands there.
    pub fn unfed(line: &str) -> String {
        let script = Ran::without_heredocs(line);
        let script = HEREDOC.replace_all(&script, |found: &Captures<'_>| {
            found[0].replacen("<<", " ", 1)
        });
        let script = LISTED.replace_all(&script, "$1");
        ECHOED
            .replace_all(&script, |found: &Captures<'_>| {
                found[1].trim_end().to_owned()
            })
            .into_owned()
    }

    /// `line` with each variable in place that `read` finds a value for in what it is set to.
    fn with(line: &str, home: &str, read: impl Fn(&str) -> Option<Held>) -> String {
        let script = Ran::unfed(line);
        let mut filler = Filler::of(line, &script);
        let mut values =
            HashMap::from([("HOME".to_owned(), Held::Scalar(home.to_owned()))]);
        let mut whole = String::new();
        let mut from = 0;
        while let Some((name, value, end)) = Ran::set_after(&script, from) {
            whole.push_str(&filler.filled(&script[from..end], &values));
            match read(value) {
                Some(held) => {
                    let filled = filler.filled(held.text(), &values);
                    values.insert(name.to_owned(), held.with_text(filled))
                }
                None => values.remove(name),
            };
            from = end;
        }
        whole.push_str(&filler.filled(&script[from..], &values));
        whole
    }

    /// The first variable that `script` sets behind `from`, its value, and where the next one may be set.
    fn set_after(script: &str, from: usize) -> Option<(&str, &str, usize)> {
        let set = ASSIGNED.captures_at(script, from)?;
        let (name, value) = (set.get(1)?.as_str(), set.get(2)?);
        // What looks like a list may be quoted text, and its `)` stand far behind: what is set in between counts.
        let end = match value.as_str().starts_with('(') {
            true => value.start() + 1,
            false => value.end(),
        };
        Some((name, value.as_str(), end))
    }

    /// `line` with the words of each `for` over known words in place of its name behind it, as a list in braces; none where
    /// no name reads so.
    pub fn with_loops(line: &str) -> Option<String> {
        let loops: Vec<(&str, &str, usize)> = LOOP
            .captures_iter(line)
            .filter_map(|found| {
                Some((
                    found.get(1)?.as_str(),
                    found.get(2)?.as_str(),
                    found.get(0)?.end(),
                ))
            })
            .collect();
        let mut left = FILLED;
        let mut read = false;
        // The quote that is open where the last name stood, and where that was.
        let (mut open, mut from) = (None, 0);
        let words = |name: &Captures<'_>| {
            let at = name.get(0).map_or(0, |name| name.start());
            open = Ran::open_quote(&line[from..at], open);
            from = at;
            let Some((read_name, _)) = Ran::variable(name) else {
                return name[0].to_owned();
            };
            let around = loops
                .iter()
                .rfind(|(set, _, end)| *set == read_name && *end <= at);
            let known = |words: &str| WORD.replace_all(words, "").trim().is_empty();
            let Some((_, words, _)) =
                around.filter(|(_, words, _)| words.len() <= left && known(words))
            else {
                return name[0].to_owned();
            };
            read = true;
            left -= words.len();
            // Between double quotes a blank ends no word; elsewhere a word with one keeps its quotes.
            let quoted = open == Some('"');
            let word = |word: Match<'_>| match word.as_str() {
                word if quoted || !word.contains(' ') => word.replace(['"', '\''], ""),
                word => word.to_owned(),
            };
            let words: Vec<String> = WORD.find_iter(words).map(word).collect();
            match &words[..] {
                [word] => word.clone(),
                _ => format!("{{{}}}", words.join(",")),
            }
        };
        let filled = VARIABLE.replace_all(line, words).into_owned();
        read.then_some(filled)
    }

    /// The quote that is open behind `text`, where `open` is at its start.
    fn open_quote(text: &str, mut open: Option<char>) -> Option<char> {
        let mut chars = text.chars();
        while let Some(char) = chars.next() {
            match (open, char) {
                (Some('\''), '\\') => {}
                (_, '\\') => drop(chars.next()),
                (None, '"' | '\'') => open = Some(char),
                (Some(quote), char) if quote == char => open = None,
                _ => {}
            }
        }
        open
    }

    /// `line`, without its heredocs, once for each way to give each name that it reads and sets to more than one value
    /// one of them: a name reads as that value from where it is set to it, and before that as the one set last. None
    /// where that is more text than [`FILLED`], or, for a line that `deletes`, more than [`MOST_WAYS`]. Any other line
    /// with more ways is read with the first values of all names, then with the second ones, and so on. What seems to
    /// set a name may be quoted text or a word of a list, so the shell may read an earlier value than the last.
    pub fn with_each_value(line: &str, deletes: bool) -> Option<Vec<String>> {
        let script = Ran::unfed(line);
        let mut filler = Filler::of(line, &script);
        let read: HashSet<&str> = VARIABLE
            .captures_iter(&script)
            .filter_map(|found| {
                let (name, kind) = Ran::variable(&found)?;
                filler.expands(kind).then_some(name)
            })
            .collect();
        let mut sets = Vec::new();
        let mut values: BTreeMap<&str, Vec<Held>> = BTreeMap::new();
        let mut from = 0;
        while let Some((name, value, end)) = Ran::set_after(&script, from) {
            if read.contains(name)
                && let Some(value) = Held::of(value)
            {
                let held = values.entry(name).or_default();
                if !held.contains(&value) {
                    held.push(value.clone());
                }
                if held.len() > 1 && held.len() * script.len() > FILLED {
                    return None;
                }
                sets.push((name, value, end));
            }
            from = end;
        }
        values.retain(|_, held| held.len() > 1);
        if values.is_empty() {
            return Some(Vec::new());
        }
        let all = values
            .values()
            .try_fold(1_usize, |ways, held| ways.checked_mul(held.len()))
            .filter(|ways| *ways <= MOST_WAYS && ways * script.len() <= FILLED);
        let most = values.values().map(Vec::len).max().filter(|_| !deletes);
        let ways = all.or(most)?;
        (0..ways)
            .map(|way| {
                let mut rest = way;
                let chosen: HashMap<&str, &Held> = values
                    .iter()
                    .map(|(name, held)| {
                        let value = match all {
                            Some(_) => &held[rest % held.len()],
                            None => &held[way.min(held.len() - 1)],
                        };
                        rest /= held.len();
                        (*name, value)
                    })
                    .collect();
                filler.read_with(&script, &sets, &chosen)
            })
            .collect()
    }

    /// The variable name `found` reads, and how it reads it.
    fn variable<'a>(found: &Captures<'a>) -> Option<(&'a str, ReadKind)> {
        if let Some(name) = found.get(1) {
            return Some((name.as_str(), ReadKind::Split));
        }
        found.get(2).map(|name| (name.as_str(), ReadKind::Plain))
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
        Script::from(line).commands
    }
}

/// A line's heredoc.
#[derive(Debug, PartialEq, Eq)]
pub struct Heredoc {
    /// The command that opens it, with each text line it stands on, one behind the heredoc's text included.
    line: String,
    /// Where on that line its operator stands.
    at: usize,
    /// Its text.
    pub body: String,
}

impl Heredoc {
    /// Whether the shell runs what `$(…)` and backticks hold in its text: its end word stands without quotes.
    pub fn runs_inner(&self) -> bool {
        let operator = self.line[self.at..]
            .split_once("<<")
            .map_or("", |(_, end)| end);
        !operator
            .trim_start_matches(['-', ' ', '\t'])
            .starts_with(['"', '\''])
    }

    /// The commands that read it: the one it is opened on, and those its pipe leads to.
    pub fn readers(&self) -> Vec<Ran> {
        let opener = Ran::all(&self.line[..self.at]).len().saturating_sub(1);
        let mut piped = true;
        Ran::all(&self.line)
            .into_iter()
            .skip(opener)
            .take_while(|ran| mem::replace(&mut piped, ran.then == Then::Pipe))
            .collect()
    }
}

/// A text line, as [`Quotes`] read it.
struct Row {
    /// Without the quotes and backslashes of a comment behind a command.
    text: String,
    /// Where the command it ends in begins, as far as a bracket tells: behind the last one still open.
    inner: Option<usize>,
    /// Where all is closed that was open before it.
    closed: usize,
    /// Whether the next line goes on with its command.
    goes_on: bool,
}

/// The quotes and brackets that are open, from one text line to the next.
#[derive(Default)]
struct Quotes {
    /// Their signs, the innermost last; `$` for a `$'`, in which a backslash counts.
    open: Vec<char>,
}

impl Quotes {
    fn read(&mut self, text: &str) -> Row {
        let mut closed = self.open.is_empty().then_some(0);
        // How many signs were open at each bracket of this line, and where it ends.
        let mut brackets = Vec::new();
        let (mut read, mut before) = (String::with_capacity(text.len()), ' ');
        let (mut escaped, mut comment) = (false, false);
        for c in text.chars() {
            // A sign behind a backslash stands for itself, so it opens nothing with the next.
            let before = mem::replace(&mut before, if escaped { '\\' } else { c });
            if comment && matches!(c, '\'' | '"' | '\\') {
                continue;
            }
            read.push(c);
            // A bracket holds commands as the line does.
            let quote = self.open.last().copied().filter(|open| *open != '(');
            match (quote, c) {
                _ if comment => {}
                _ if escaped => escaped = false,
                (None | Some('"' | '$'), '\\') => escaped = true,
                (None, '#') => {
                    comment = before.is_whitespace() || BETWEEN.contains(before)
                }
                (None, '\'') if before == '$' => self.open.push('$'),
                (None, '\'' | '"' | '(') => self.open.push(c),
                (Some('"'), '(') if before == '$' => self.open.push(c),
                (None, ')') | (Some('$'), '\'') => _ = self.open.pop(),
                (Some(open), _) if open == c => _ = self.open.pop(),
                _ => {}
            }
            while brackets
                .last()
                .is_some_and(|(open, _)| *open > self.open.len())
            {
                brackets.pop();
            }
            if c == '('
                && self.open.last() == Some(&c)
                && brackets
                    .last()
                    .is_none_or(|(open, _)| *open < self.open.len())
            {
                brackets.push((self.open.len(), read.len()));
            }
            if closed.is_none() && self.open.is_empty() {
                closed = Some(read.len());
            }
        }
        Row {
            text: read,
            inner: brackets.last().map(|(_, at)| *at),
            closed: closed.unwrap_or_default(),
            goes_on: escaped || self.open.last().is_some_and(|open| *open != '('),
        }
    }
}

/// A command line taken apart.
#[derive(Debug, Default)]
pub struct Script {
    /// Its commands, without heredocs' bodies and comment lines.
    pub commands: String,
    /// Its heredocs, in order.
    pub heredocs: Vec<Heredoc>,
    /// Whether the end word of one never comes: its operator can be a sign in a text, as in `"1 << n"`.
    pub unended: bool,
}

impl From<&str> for Script {
    fn from(line: &str) -> Script {
        let mut script = Script::default();
        let mut open: VecDeque<(String, Heredoc)> = VecDeque::new();
        let mut quotes = Quotes::default();
        // The text lines of the command that goes on.
        let mut before = String::new();
        for text in line.lines() {
            if before.is_empty()
                && let Some((end, heredoc)) = open.front_mut()
            {
                if text.trim() != end {
                    heredoc.body.push_str(text);
                    heredoc.body.push('\n');
                    continue;
                }
                script
                    .heredocs
                    .extend(open.pop_front().map(|(_, heredoc)| heredoc));
                continue;
            }
            if before.is_empty() && text.trim_start().starts_with('#') {
                continue;
            }
            let row = quotes.read(text);
            let (text, goes_on) = (row.text, row.goes_on);
            // A command in a bracket begins there, and one behind the end of an earlier one's quote behind that.
            let closed = if before.is_empty() { row.closed } else { 0 };
            let from = row.inner.unwrap_or(closed);
            let operators = HEREDOC
                .captures_iter(&text)
                .filter_map(|found| Some((found.get(1)?.start(), found[2].to_owned())));
            let operators = operators.collect::<Vec<_>>();
            // One that stands before it, or waits for its text, belongs to the command around.
            let apart =
                open.is_empty() && operators.first().is_none_or(|(at, _)| *at >= from);
            let from = if apart { from } else { 0 };
            if from > 0 {
                before.clear();
            }
            let start = before.len();
            before.push_str(&text[from..]);
            open.extend(operators.into_iter().map(|(at, end)| {
                let heredoc = Heredoc {
                    line: String::new(),
                    at: start + at - from,
                    body: String::new(),
                };
                (end, heredoc)
            }));
            script.commands.push_str(&text);
            script.commands.push('\n');
            if goes_on {
                before.push('\n');
                continue;
            }
            let ended = script.heredocs.iter_mut().rev();
            for heredoc in
                ended.take_while(|heredoc| heredoc.line.trim_end().ends_with('|'))
            {
                heredoc.line = format!("{} {before}", heredoc.line);
            }
            for (_, heredoc) in &mut open {
                heredoc.line.clone_from(&before);
            }
            before.clear();
        }
        // A command that still goes on at the end.
        for (_, heredoc) in open.iter_mut().filter(|_| !before.is_empty()) {
            heredoc.line.clone_from(&before);
        }
        script.unended = !open.is_empty();
        script
            .heredocs
            .extend(open.into_iter().map(|(_, heredoc)| heredoc));
        script
    }
}

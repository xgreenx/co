//! A shell command line with the values that it gives its own names, `H=1a2b3c4; git show "${H}:src/main.rs"`: what a reader of
//! its words has to know. Nothing is run for it, and a name whose value the line does not tell stays as it was typed.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
};

/// What parts one command from the next.
const PARTS: [char; 6] = [';', '&', '|', '(', ')', '\n'];
/// The words behind which a shell sets each name that follows.
const SETS: [&str; 5] = ["for", "read", "unset", "select", "getopts"];
/// The signs outside quotes by which a shell puts the files that fit in the place of a word.
const WIDE: [char; 4] = ['*', '?', '[', '{'];
/// The longest value that is told, as long as a path may be: a name in its own value doubles at each turn.
const LONGEST: usize = 4096;
/// The signs that a commit, a folder or a file has beside letters and digits.
const SIGNS: &str = "/._-~@^:+,=";

/// A command line whose names have their values.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Valued {
    /// The line as it was typed, with the value in the place of each name that has one.
    pub line: String,
    /// Its commands.
    pub commands: Vec<Typed>,
    /// The functions that the line writes.
    pub functions: BTreeSet<String>,
}

/// A command of a line.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Typed {
    /// Its words without their quotes, but for a redirection and for what begins or ends a block, as `then`. A name whose value
    /// the line does not tell stands as `$NAME`, however it was typed.
    pub words: Vec<String>,
    /// Those of them with a `*`, a `?`, a `[` or a `{` outside quotes, for which the shell may put files, as `src/*.rs`.
    pub wide: BTreeSet<String>,
    /// Whether it reads what the command before it prints.
    pub is_piped: bool,
}

/// What stands open in a line, with the names set in it: once it is closed, nothing tells whether it ran.
enum Open {
    Bracket(Vec<String>),
    Block(Vec<String>),
}

/// The name that `word` sets, and to what; no value for `NAME+=more`.
pub(crate) fn set_by(word: &str) -> Option<(&str, Option<&str>)> {
    let (name, value) = word.split_once('=')?;
    let (name, value) = match name.strip_suffix('+') {
        Some(name) => (name, None),
        None => (name, Some(value)),
    };
    is_name(name).then_some((name, value))
}

fn is_name(word: &str) -> bool {
    word.starts_with(|sign: char| sign.is_ascii_alphabetic() || sign == '_')
        && word.chars().all(is_of_name)
}

pub(crate) fn is_of_name(sign: char) -> bool {
    sign.is_ascii_alphanumeric() || sign == '_'
}

/// Whether `value` is one plain word: no blank, and no sign by which a shell makes another of it.
fn is_plain(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= LONGEST
        && value
            .chars()
            .all(|sign| sign.is_alphanumeric() || SIGNS.contains(sign))
}

/// What a line has told up to the sign that is read.
#[derive(Default)]
struct Reader {
    told: Valued,
    values: BTreeMap<String, String>,
    /// The words of the command that is read.
    words: Vec<String>,
    /// The word that is read, without its quotes; none between two.
    word: Option<String>,
    /// Whether that has one of [`WIDE`] outside quotes.
    is_wide: bool,
    /// The words of the command that have one.
    wide: BTreeSet<String>,
    /// The signs between the last command and this one.
    parts: String,
    open: Vec<Open>,
    /// Whether the next word is the file of a redirection.
    redirects: bool,
}

impl Reader {
    /// Takes `text`, which was typed as it is, into the word.
    fn takes(&mut self, text: &str) {
        self.told.line.push_str(text);
        self.word.get_or_insert_default().push_str(text);
    }

    /// Takes the name that `rest` begins with behind its `$`, and how long it is there; 0 for what is no name alone.
    fn takes_name(&mut self, rest: &str) -> usize {
        let braced = rest
            .strip_prefix('{')
            .and_then(|rest| rest.split_once('}'))
            .map(|(name, _)| (name, name.len() + 2));
        let bare = || {
            let end = rest.find(|sign| !is_of_name(sign)).unwrap_or(rest.len());
            rest.get(..end).map(|name| (name, end))
        };
        let value = braced
            .or_else(bare)
            .and_then(|(name, length)| Some((self.values.get(name)?.clone(), length)));
        match value {
            Some((value, length)) => {
                self.takes(&value);
                length
            }
            None => match braced.filter(|(name, _)| is_name(name)) {
                Some((name, length)) => {
                    self.told.line.push_str(&format!("${{{name}}}"));
                    let word = self.word.get_or_insert_default();
                    word.push('$');
                    word.push_str(name);
                    length
                }
                None => {
                    self.takes("$");
                    0
                }
            },
        }
    }

    /// Whether the line tells that `name` has `value` once the command is over: behind `|` it does not, nor behind `&&` where it
    /// may have kept another one.
    fn has_run(&self, name: &str, value: &str) -> bool {
        let had = self.values.get(name);
        !self.parts.contains('|')
            && (!self.parts.contains("&&") || had.is_none_or(|had| had == value))
    }

    /// Whether `word`, the first of a command, begins or ends a block or asks a condition, which it does here.
    fn turns(&mut self, word: &str) -> bool {
        match word {
            "then" | "do" | "{" | "case" => self.open.push(Open::Block(Vec::new())),
            "fi" | "done" | "}" | "esac" | "elif" => self.ends_block(),
            "else" => {
                self.ends_block();
                self.open.push(Open::Block(Vec::new()));
            }
            "if" | "while" | "until" | "!" => {}
            _ => return false,
        }
        true
    }

    fn ends_block(&mut self) {
        if let Some(Open::Block(names)) =
            self.open.pop_if(|open| matches!(open, Open::Block(_)))
        {
            self.forgets(&names);
        }
    }

    /// Reads a bracket: one behind a name alone writes a function.
    fn takes_bracket(&mut self, sign: char) {
        if sign == '(' {
            let mut words = self.words.iter().chain(&self.word);
            if let (Some(name), None) = (words.next(), words.next())
                && is_name(name)
            {
                self.told.functions.insert(name.clone());
            }
            self.ends_command();
            self.open.push(Open::Bracket(Vec::new()));
            return;
        }
        self.ends_command();
        if let Some(Open::Bracket(names)) =
            self.open.pop_if(|open| matches!(open, Open::Bracket(_)))
        {
            self.forgets(&names);
        }
    }

    fn forgets(&mut self, names: &[String]) {
        for name in names {
            self.values.remove(name);
        }
    }

    /// Ends the word, and has the name that it sets hold its value from here on.
    fn ends_word(&mut self) {
        let is_wide = mem::take(&mut self.is_wide);
        let Some(word) = self.word.take() else {
            return;
        };
        if mem::take(&mut self.redirects) {
            return;
        }
        if self.words.is_empty() && self.turns(&word) {
            return;
        }
        let is_set = |word: &String| word == "export" || set_by(word).is_some();
        let leads = self.words.iter().all(is_set);
        match set_by(&word) {
            Some((name, Some(value)))
                if leads && is_plain(value) && self.has_run(name, value) =>
            {
                self.values.insert(name.to_owned(), value.to_owned());
                if let Some(Open::Bracket(names) | Open::Block(names)) =
                    self.open.last_mut()
                {
                    names.push(name.to_owned());
                }
            }
            Some((name, _)) => {
                self.values.remove(name);
            }
            None => {
                // `NAME=value program` sets it for the program alone.
                if leads && word != "export" {
                    for (name, _) in self.words.iter().filter_map(|word| set_by(word)) {
                        self.values.remove(name);
                    }
                }
                if self.words.iter().any(|word| SETS.contains(&word.as_str())) {
                    self.values.remove(&word);
                }
            }
        }
        if is_wide {
            self.wide.insert(word.clone());
        }
        self.words.push(word);
    }

    /// Begins a redirection, whose descriptor may stand right before it, as in `2>`.
    fn begins_redirection(&mut self) {
        let is_descriptor = |word: &mut String| word.chars().all(|c| c.is_ascii_digit());
        if self.word.take_if(is_descriptor).is_none() {
            self.ends_word();
        }
        self.redirects = true;
    }

    /// Ends the command.
    fn ends_command(&mut self) {
        self.ends_word();
        self.redirects = false;
        if !self.words.is_empty() {
            self.told.commands.push(Typed {
                words: mem::take(&mut self.words),
                wide: mem::take(&mut self.wide),
                is_piped: self.parts.trim_end() == "|",
            });
            self.parts.clear();
        }
    }
}

impl Valued {
    /// That of `line`.
    pub fn of(line: &str) -> Valued {
        let mut reader = Reader::default();
        let mut quote = None;
        let mut rest = line;
        while let Some(sign) = rest.chars().next() {
            let (typed, behind) = rest.split_at(sign.len_utf8());
            rest = behind;
            match (quote, sign) {
                (Some('\''), '\'') | (Some('"'), '"') => {
                    quote = None;
                    reader.told.line.push(sign);
                }
                (Some('\''), _) => reader.takes(typed),
                (_, '$') => {
                    let length = reader.takes_name(rest);
                    rest = rest.get(length..).unwrap_or_default();
                }
                (_, '\\') => {
                    let next = rest.chars().next().map_or(0, char::len_utf8);
                    let (next, behind) = rest.split_at(next);
                    rest = behind;
                    reader.told.line.push(sign);
                    match next {
                        // The line goes on below.
                        "\n" => reader.told.line.push_str(next),
                        _ => reader.takes(next),
                    }
                }
                (Some(_), _) => reader.takes(typed),
                (None, '\'' | '"') => {
                    quote = Some(sign);
                    reader.told.line.push(sign);
                    reader.word.get_or_insert_default();
                }
                // A comment may hold one quote alone.
                (None, '#') if reader.word.is_none() => {
                    let end = rest.find('\n').unwrap_or(rest.len());
                    let (comment, behind) = rest.split_at(end);
                    rest = behind;
                    reader.told.line.push(sign);
                    reader.told.line.push_str(comment);
                }
                (None, '<' | '>') => {
                    reader.begins_redirection();
                    reader.told.line.push(sign);
                    // `2>&1`, `>>` and `>|`.
                    if let Some(behind) = rest.strip_prefix(['&', '>', '|']) {
                        let (more, _) = rest.split_at(1);
                        reader.told.line.push_str(more);
                        rest = behind;
                    }
                }
                (None, _) if PARTS.contains(&sign) => {
                    match sign {
                        '(' | ')' => reader.takes_bracket(sign),
                        _ => reader.ends_command(),
                    }
                    reader.parts.push(sign);
                    reader.told.line.push(sign);
                }
                (None, _) if sign.is_whitespace() => {
                    reader.ends_word();
                    reader.told.line.push(sign);
                }
                (None, _) => {
                    reader.is_wide |= WIDE.contains(&sign);
                    reader.takes(typed);
                }
            }
        }
        reader.ends_command();
        reader.told
    }
}

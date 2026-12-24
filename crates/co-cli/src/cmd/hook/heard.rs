//! What one step of a session says to a note's event: the commands that ran, the files
//! they wrote, what they answered, or
//! a message that came. The hook asks it at each call, and `co memory propose` over the members' last days.
//!
//! Words count in what ran alone. A here-document, a quoted message body, a pattern a
//! search looks for and the answer of
//! a command that only reads say nothing.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufRead as _, BufReader, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, SystemTime};

use co_core::{Refusal, SessionRecords, pattern};
use co_ledger::notes::{AnyOf, Event, On};
use co_store::roster::Directory;
use co_store::store::ReadStore;
use jiff::Timestamp;
use regex::Regex;
use thiserror::Error;

use crate::Company;
use crate::cmd::hook::call::ToolCall;
use crate::cmd::hook::triggers::{EXITED, Telling, Tellings, Told};
use co_usage::shell::{Ran, Script};

/// The shells whose `-c` runs a line of commands.
pub(crate) const SHELLS: [&str; 3] = ["sh", "bash", "zsh"];
/// The programs whose `-c` or `-e` is code of their own.
const INTERPRETERS: [&str; 4] = ["python3", "node", "perl", "ruby"];
/// The options that hand an interpreter its program as an argument.
const INLINE: [&str; 6] = ["-c", "-e", "-pe", "-ne", "--eval", "--print"];
/// The endings of a program's file.
const PROGRAMS: [&str; 9] = ["py", "sh", "js", "mjs", "ts", "rb", "pl", "rs", "zsh"];
/// The programs whose arguments are text or patterns, which run nothing.
const WORDY: [&str; 10] = [
    "echo", "printf", "grep", "egrep", "rg", "ugrep", "awk", "sed", "jq", "tr",
];
/// The options that take the text of a message.
pub(crate) const SAYS: [&str; 11] = [
    "-m",
    "-b",
    "-t",
    "-n",
    "--message",
    "--body",
    "--title",
    "--notes",
    "--reason",
    "--subject",
    "--description",
];
/// The programs and shell words after which an answer only shows what stood somewhere, or shows nothing.
const READERS: [&str; 34] = [
    "cat", "head", "tail", "less", "nl", "wc", "ls", "find", "sort", "uniq", "diff", "cut", "file", "stat", "cd",
    "pwd", "date", "export", "test", "[", "[[", "true", ":", "for", "in", "done", "fi", "case", "esac", "read",
    "sleep", "set", "shasum", "tree",
];
/// The same of a program with subcommands: the program and the words that follow it.
const LOOKS: [(&str, &[&str]); 3] = [
    (
        "git",
        &[
            "show", "diff", "log", "grep", "blame", "cat-file", "ls-files", "ls-tree",
        ],
    ),
    ("gh", &["api", "pr diff", "pr view", "issue view", "search"]),
    (
        "co",
        &["msg", "thread", "task", "roles", "recall", "pr diff", "knowledge"],
    ),
];
/// The commands of `co` whose words speak of other calls: a question, a message, a note, a decision.
const SPEAKS: [&str; 4] = ["recall", "msg", "memory", "decision"];
/// The options that make a `gh api` call write; a method of its own is `-X` or `--method`.
const FIELDS: [&str; 5] = ["-f", "-F", "--field", "--raw-field", "--input"];
/// How far back [`Firings`] looks.
const DAYS: Duration = Duration::from_secs(7 * 86_400);
/// The bytes [`Firings`] reads, over all sessions.
const READ: u64 = 1 << 30;
/// The threads [`Firings`] reads on.
const THREADS: usize = 8;
/// The places [`Firings`] shows.
const PLACES: usize = 5;
/// The characters of a place's text on each side of the first word.
const AROUND: usize = 120;

/// A Python call that writes a file.
static SCRIPT_WRITES: LazyLock<Regex> = pattern!(r#"open\([^)\n]*,\s*['"][wax]b?\+?['"]|\.write_(?:text|bytes)\("#);
/// A file's path or name between quotes.
static NAMED_FILE: LazyLock<Regex> = pattern!(r#"['"]([^'"\s]*[^'"\s/]\.[A-Za-z]\w{0,5})['"]"#);
/// How words are found in a text: where they stand in it.
type At = fn(&Plain, &Plain) -> Option<usize>;

/// Words as an event compares them: in lower case, any space one blank.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plain(String);

impl Plain {
    /// `text` in that form.
    fn of(text: &str) -> Plain {
        let mut plain = String::with_capacity(text.len());
        for word in text.split_whitespace() {
            if !plain.is_empty() {
                plain.push(' ');
            }
            plain.extend(word.chars().flat_map(char::to_lowercase));
        }
        Plain(plain)
    }

    /// Where `words` stand in it, whatever stands beside them; none when they do not, or hold nothing.
    fn within(&self, words: &Plain) -> Option<usize> {
        self.0.find(&words.0).filter(|_| !words.0.is_empty())
    }

    /// Where `words` stand in it as whole words; none when they do not, or hold nothing.
    fn at(&self, words: &Plain) -> Option<usize> {
        let Plain(wanted) = words;
        let joins = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-');
        let (first, last) = (wanted.chars().next()?, wanted.chars().next_back()?);
        self.0.match_indices(wanted.as_str()).map(|(at, _)| at).find(|&at| {
            let before = self.0[..at].chars().next_back();
            let after = self.0[at + wanted.len()..].chars().next();
            !(first.is_alphanumeric() && before.is_some_and(joins)
                || last.is_alphanumeric() && after.is_some_and(joins))
        })
    }

    /// Where the first of `has` stands, when one form of each stands in it, found by `at`, and none of `lacks`.
    fn holds(&self, has: &[Vec<Plain>], lacks: &[Plain], at: At) -> Option<usize> {
        let mut places = Vec::with_capacity(has.len());
        for forms in has {
            places.push(forms.iter().find_map(|words| at(self, words))?);
        }
        let lacking = !lacks.iter().any(|words| at(self, words).is_some());
        places.first().copied().filter(|_| lacking)
    }

    /// Its text around `at`, cut at characters.
    fn around(&self, at: usize) -> String {
        let from = self.0.floor_char_boundary(at.saturating_sub(AROUND));
        let to = self.0.ceil_char_boundary((at + AROUND).min(self.0.len()));
        self.0[from..to].to_owned()
    }
}

/// An event's words, ready to compare.
#[derive(Debug)]
pub struct Wanted {
    on: On,
    /// The words, each in the forms that stand for one another.
    has: Vec<Vec<Plain>>,
    lacks: Vec<Plain>,
    command: Vec<Vec<Plain>>,
}

impl From<&Event> for Wanted {
    fn from(event: &Event) -> Wanted {
        let plain = |words: &[String]| words.iter().map(|words| Plain::of(words)).collect();
        let forms = |words: &[AnyOf]| words.iter().map(|any| plain(any.forms())).collect();
        Wanted {
            on: event.on,
            has: forms(&event.has),
            lacks: plain(&event.lacks),
            command: forms(&event.command),
        }
    }
}

/// Why an event did not happen at a step.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Missed {
    /// The step is of another kind.
    #[error("the step holds no {}", .0.what())]
    Kind(On),
    /// The step's call only read or ran no command, so what it showed is another text's.
    #[error(
        "the call only read or ran no command, so what it showed is no event; quote the answer of a call that did something"
    )]
    OnlyRead,
    /// A word stands inside a longer one.
    #[error("`{0}` stands there only inside a longer word")]
    InsideAWord(String),
    /// A word is not there.
    #[error("`{0}` is not there")]
    Absent(String),
    /// A word the event excludes is there.
    #[error("`{0}`, which the event `lacks`, is there")]
    Stands(String),
    /// The words are there, in the answer of a command that is not the one the event names.
    #[error("another command than the event's was answered")]
    Command,
    /// Each word is there, but no one text holds them all.
    #[error("its words do not stand there together")]
    Apart,
}

/// What one step of a session lets words be heard in.
#[derive(Debug, Default)]
pub struct Heard {
    /// Each command that ran, or the tool's name and what it was given.
    calls: Vec<Plain>,
    /// Each command that ran and only speaks of other calls: it counts as the one that was answered, never as a call.
    speaking: Vec<Plain>,
    /// The path of each file written.
    written: Vec<Plain>,
    /// The path of a file that was not there before; a shell line that writes one tells no such thing.
    created: Option<Plain>,
    /// What the call answered; none when it only read.
    answer: Option<Plain>,
    /// The words of a message.
    message: Option<Plain>,
}

impl Heard {
    /// What `call` lets be heard, once it answered.
    pub fn call(call: &ToolCall) -> Heard {
        let given = &call.tool_input;
        let ran = given.command.as_deref().map(commands).unwrap_or_default();
        let (speaking, acting): (Vec<&Inner>, Vec<&Inner>) = ran.iter().partition(|inner| inner.ran.speaks());
        let calls = match given.command {
            Some(_) => acting.into_iter().map(Plain::from).collect(),
            None => {
                let named = [&given.file_path, &given.path, &given.skill];
                let words: Vec<&str> = [call.tool_name.as_str()]
                    .into_iter()
                    .chain(named.into_iter().flatten().map(String::as_str))
                    .collect();
                vec![Plain::of(&words.join(" "))]
            }
        };
        // A refused call showed nothing, so its refusal counts whatever it would have read.
        let refused = call.error.as_deref().is_some_and(|error| !error.starts_with(EXITED));
        let only_reads = given.command.is_some() && ran.iter().all(|inner| inner.ran.reads());
        Heard {
            calls,
            speaking: speaking.into_iter().map(Plain::from).collect(),
            written: call.files_written(&ran).iter().map(|path| Plain::of(path)).collect(),
            answer: call
                .answered()
                .filter(|_| refused || !only_reads)
                .map(|text| Plain::of(&text)),
            created: call.created().map(|path| Plain::of(&path.to_string_lossy())),
            message: None,
        }
    }

    /// What a company message or a person's prompt lets be heard.
    pub fn message(text: &str) -> Heard {
        let unquoted: Vec<&str> = text
            .lines()
            .map(|line| line.strip_prefix("> ").unwrap_or(line))
            .collect();
        Heard {
            message: Some(Plain::of(&unquoted.join("\n"))),
            ..Heard::default()
        }
    }

    /// Whether `event` happened here.
    pub fn fires(&self, event: &Event) -> bool {
        self.hears(&Wanted::from(event)).is_some()
    }

    /// Why `event` did not happen here; none when it did.
    pub fn missed(&self, event: &Event) -> Option<Missed> {
        let wanted = Wanted::from(event);
        if self.hears(&wanted).is_some() {
            return None;
        }
        let (texts, at) = self.texts(wanted.on);
        if texts.is_empty() {
            return Some(match wanted.on {
                On::Answer if self.ran().next().is_some() => Missed::OnlyRead,
                on => Missed::Kind(on),
            });
        }
        let stands = |words: &Plain, at: At| texts.iter().any(|text| at(text, words).is_some());
        for (any, forms) in event.has.iter().zip(&wanted.has) {
            if forms.iter().any(|words| stands(words, at)) {
                continue;
            }
            let word = any.forms().join("` or `");
            return Some(if forms.iter().any(|words| stands(words, Plain::within)) {
                Missed::InsideAWord(word)
            } else {
                Missed::Absent(word)
            });
        }
        let lacks = event.lacks.iter().zip(&wanted.lacks);
        let stood = lacks.into_iter().find(|(_, words)| stands(words, at));
        if let Some((word, _)) = stood {
            return Some(Missed::Stands(word.clone()));
        }
        let together = texts
            .iter()
            .any(|text| text.holds(&wanted.has, &wanted.lacks, at).is_some());
        Some(if together { Missed::Command } else { Missed::Apart })
    }

    /// The texts an event of the kind `on` is heard in, and how its words are found there.
    fn texts(&self, on: On) -> (&[Plain], At) {
        match on {
            On::Call => (&self.calls, Plain::at),
            On::Written => (&self.written, Plain::within),
            On::Created => (self.created.as_slice(), Plain::within),
            On::Message => (self.message.as_slice(), Plain::at),
            On::Answer => (self.answer.as_slice(), Plain::at),
        }
    }

    /// The text around the first of the words `wanted` names, where they were heard.
    fn hears(&self, wanted: &Wanted) -> Option<String> {
        let (texts, at) = self.texts(wanted.on);
        let mut found = texts
            .iter()
            .filter_map(|text| Some(text.around(text.holds(&wanted.has, &wanted.lacks, at)?)));
        let asked = wanted.on != On::Answer
            || wanted.command.is_empty()
            || self
                .ran()
                .any(|call| call.holds(&wanted.command, &[], Plain::at).is_some());
        found.next().filter(|_| asked)
    }

    /// Each command that ran, those that only speak of other calls among them.
    fn ran(&self) -> impl Iterator<Item = &Plain> {
        self.calls.iter().chain(&self.speaking)
    }
}

/// One step of a session's transcript: a call with its answer, or a message.
#[derive(Debug)]
pub struct Step {
    /// The uuid of the entry that holds the answer or the message; empty when it has none.
    pub entry: String,
    /// That entry's line, from 1.
    pub line: usize,
    /// Its texts as they came: the command or the path, the answer, the message.
    pub said: Vec<String>,
    /// What it lets be heard.
    pub heard: Heard,
}

impl Step {
    /// Gives `take` each step of the whole transcript at `transcript`, in order.
    pub fn each(transcript: &Path, mut take: impl FnMut(Step)) -> io::Result<()> {
        for telling in Tellings::of(BufReader::with_capacity(1 << 20, File::open(transcript)?)) {
            take(Step::from(telling?));
        }
        Ok(())
    }
}

impl From<Telling> for Step {
    fn from(telling: Telling) -> Step {
        let (heard, said) = match telling.told {
            Told::Message(text) => (Heard::message(&text), vec![text]),
            Told::Call(call) => {
                let (heard, answer) = (Heard::call(&call), call.answered());
                let given = call.tool_input;
                let said = [given.command, given.file_path, given.path, given.skill, answer];
                (heard, said.into_iter().flatten().collect())
            }
        };
        Step {
            entry: telling.entry,
            line: telling.line,
            said,
            heard,
        }
    }
}

/// A command that ran, with the words of the shell or `ssh` that ran it.
pub(crate) struct Inner {
    /// Those words; empty for a command of the line itself.
    pub within: String,
    /// The command.
    pub ran: Ran,
}

impl From<&Inner> for Plain {
    /// The words that say what the command does, after those of the shell that ran it.
    fn from(Inner { within, ran }: &Inner) -> Plain {
        Plain::of(&format!("{within}{}", ran.said()))
    }
}

/// Each command `line` runs, those a shell's `-c` or `ssh` runs among them.
pub(crate) fn commands(line: &str) -> Vec<Inner> {
    let mut all = Vec::new();
    for ran in Ran::all(line) {
        let Some(script) = ran.script() else {
            all.push(Inner {
                within: String::new(),
                ran,
            });
            continue;
        };
        let outer = format!("{} {} ", ran.program, ran.args[..script].join(" "));
        all.extend(commands(&ran.args[script]).into_iter().map(|inner| Inner {
            within: format!("{outer}{}", inner.within),
            ran: inner.ran,
        }));
    }
    all
}

/// The files a Python script of `line` names, when it writes any: which of them it only read, its text does not say.
fn scripted(line: &str, ran: &[Inner]) -> Vec<String> {
    let python = ran.iter().any(|inner| inner.ran.program.starts_with("python"));
    if !python || !SCRIPT_WRITES.is_match(line) {
        return Vec::new();
    }
    NAMED_FILE
        .captures_iter(line)
        .map(|found| found[1].to_owned())
        .collect()
}

/// Whether `path` is a program's file, by its ending.
fn is_program(path: &Path) -> bool {
    let ending = path.extension().and_then(OsStr::to_str);
    ending.is_some_and(|ending| PROGRAMS.contains(&ending))
}

impl ToolCall {
    /// The path of each file it wrote, as the call spells it: by its tool, or by the commands `ran` of its Bash line and
    /// the Python script that line holds.
    pub(crate) fn files_written(&self, ran: &[Inner]) -> Vec<String> {
        let by_tool = self.written().map(|path| path.to_string_lossy().into_owned());
        let by_shell = ran
            .iter()
            .flat_map(|Inner { ran, .. }| ran.written().into_iter().chain(ran.edited()))
            .filter(|path| !path.starts_with("/dev/"))
            .map(str::to_owned);
        let by_script = self.tool_input.command.iter().flat_map(|line| scripted(line, ran));
        by_tool.into_iter().chain(by_shell).chain(by_script).collect()
    }

    /// The text of each program it writes to a file, or hands to an interpreter in a heredoc or an argument.
    pub(crate) fn programs(&self) -> Vec<String> {
        let given = &self.tool_input;
        let by_tool = [&given.content, &given.new_string]
            .into_iter()
            .flatten()
            .filter(|_| self.written().is_some_and(is_program))
            .cloned();
        let line = given.command.as_deref().unwrap_or_default();
        let by_heredoc = Script::from(line)
            .heredocs
            .into_iter()
            .filter(|heredoc| heredoc.readers().iter().any(Ran::takes_a_program))
            .map(|heredoc| heredoc.body);
        let by_argument = commands(line).into_iter().filter_map(|Inner { ran, .. }| ran.inline());
        by_tool.chain(by_heredoc).chain(by_argument).collect()
    }

    /// What it printed or failed with; none for a tool that ran no command and did not fail, which a hook sees no text of.
    fn answered(&self) -> Option<String> {
        if let Some(error) = &self.error {
            return Some(error.clone());
        }
        let response = self
            .tool_response
            .as_ref()
            .filter(|_| self.tool_input.command.is_some())?;
        let printed: Vec<&str> = [&response.stdout, &response.stderr]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        Some(printed.join("\n"))
    }
}

/// What a hook asks of a command that ran.
pub(crate) trait Asked {
    /// The program it runs, `co` whichever build of it.
    fn name(&self) -> &str;

    /// Whether it is a command of `co` whose words only speak of other calls.
    fn speaks(&self) -> bool;

    /// Whether it runs programs in a language of their own.
    fn interprets(&self) -> bool;

    /// Whether what it reads is a program: it runs one, or writes a program's file.
    fn takes_a_program(&self) -> bool;

    /// The program it gets as an argument.
    fn inline(self) -> Option<String>;

    /// Which of its arguments is a line of commands: what a shell's `-c` or `ssh` runs.
    fn script(&self) -> Option<usize>;

    /// The words that say what it does: without the text of a message, a pattern, or code in another language.
    fn said(&self) -> String;

    /// The file `sed` or `perl` edits in place.
    fn edited(&self) -> Option<&str>;

    /// Whether it only shows what stood somewhere already, so its answer is no event.
    fn reads(&self) -> bool;

    /// Whether its arguments, those of `gh api`, ask for more than a GET: by the method they name, else by a field
    /// they send.
    fn posts(&self) -> bool;
}

/// Whether `program`, by its name alone, runs programs in a language of their own.
pub(crate) fn is_interpreter(program: &str) -> bool {
    program.starts_with("python") || INTERPRETERS.contains(&program)
}

impl Asked for Ran {
    fn name(&self) -> &str {
        match self.program.as_str() {
            "co-current" => "co",
            program => program,
        }
    }

    fn speaks(&self) -> bool {
        self.name() == "co" && self.args.first().is_some_and(|verb| SPEAKS.contains(&verb.as_str()))
    }

    fn interprets(&self) -> bool {
        is_interpreter(&self.program)
    }

    fn takes_a_program(&self) -> bool {
        let writes = || self.written().into_iter().any(|path| is_program(Path::new(path)));
        self.interprets() || SHELLS.contains(&self.program.as_str()) || writes()
    }

    fn inline(self) -> Option<String> {
        let interprets = self.interprets();
        let mut args = self.args.into_iter().skip_while(|arg| !INLINE.contains(&arg.as_str()));
        args.nth(1).filter(|_| interprets)
    }

    fn script(&self) -> Option<usize> {
        let args = &self.args;
        match self.program.as_str() {
            "ssh" => args
                .len()
                .checked_sub(1)
                .filter(|&last| args[last].contains(char::is_whitespace)),
            shell if SHELLS.contains(&shell) => args
                .iter()
                .position(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.ends_with('c'))
                .map(|flag| flag + 1)
                .filter(|&script| script < args.len()),
            _ => None,
        }
    }

    fn said(&self) -> String {
        let wordy = WORDY.contains(&self.program.as_str());
        let interprets = INTERPRETERS.contains(&self.program.as_str());
        let mut words = vec![self.program.as_str()];
        let mut before = "";
        for arg in &self.args {
            let spaced = arg.contains(char::is_whitespace);
            let text = wordy && !arg.starts_with('-')
                || spaced && SAYS.contains(&before)
                || spaced
                    && SAYS
                        .iter()
                        .any(|says| arg.strip_prefix(says).is_some_and(|rest| rest.starts_with('=')))
                || interprets && INLINE.contains(&before);
            if !text {
                words.push(arg);
            }
            before = arg;
        }
        // What `$(…)` runs is a command of its own; of the two characters that open it, its caller keeps the first.
        if let Some(last) = words.last_mut().filter(|last| **last == "$") {
            *last = "$(";
        }
        words.join(" ")
    }

    fn edited(&self) -> Option<&str> {
        let edits = matches!(self.program.as_str(), "sed" | "perl")
            && self
                .args
                .iter()
                .any(|arg| arg.starts_with("-i") || arg.starts_with("-pi"));
        let mut named = self.args.iter().map(String::as_str);
        named.rfind(|arg| !arg.starts_with(['-', '>'])).filter(|_| edits)
    }

    fn reads(&self) -> bool {
        let program = self.name();
        if READERS.contains(&program) || WORDY.contains(&program) {
            return true;
        }
        if program == "gh" && self.posts() {
            return false;
        }
        let mut verbs = Vec::new();
        let mut args = self.args.iter().map(String::as_str);
        while let Some(arg) = args.next() {
            match arg {
                "-C" | "-c" | "-R" | "--repo" => {
                    args.next();
                }
                _ if arg.starts_with('-') => {}
                _ => verbs.push(arg),
            }
        }
        let asked = verbs.into_iter().take(2).collect::<Vec<_>>().join(" ");
        LOOKS.iter().filter(|(name, _)| *name == program).any(|(_, looks)| {
            looks.iter().any(|look| {
                asked
                    .strip_prefix(look)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
            })
        })
    }

    fn posts(&self) -> bool {
        let args = &self.args;
        let method = args.iter().enumerate().find_map(|(at, arg)| match arg.as_str() {
            "-X" | "--method" => args.get(at + 1).map(String::as_str),
            arg => arg.strip_prefix("--method=").or_else(|| arg.strip_prefix("-X")),
        });
        let named = |arg: &String| {
            let option = arg.split('=').next().unwrap_or(arg);
            FIELDS.contains(&option)
        };
        match method {
            Some(method) => !method.eq_ignore_ascii_case("GET"),
            None => args.iter().any(named),
        }
    }
}

/// How often an event happened in the members' last days.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Firings {
    /// The calls looked at.
    pub steps: usize,
    /// The calls and messages it happened at.
    pub count: usize,
    /// The sessions it happened in.
    pub sessions: usize,
    /// Some of the places, spread over all of them.
    pub places: Vec<Fired>,
}

/// A place an event happened at.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fired {
    /// The session.
    pub session: String,
    /// The entry of the session's transcript, by its uuid; empty when the entry has none.
    pub entry: String,
    /// The text around the event's first word.
    pub text: String,
}

/// The end of a transcript.
pub(crate) struct Tail {
    /// The transcript.
    pub path: PathBuf,
    /// Where the reading starts: a line that began before it is skipped.
    pub from: u64,
}

/// The members' transcripts among every Claude Code session's on this machine.
pub struct Transcripts {
    /// Claude Code's folder of transcripts.
    pub projects: PathBuf,
    /// The members' conversations.
    pub members: BTreeSet<String>,
}

impl Transcripts {
    /// Those of the members `store` names.
    pub(crate) fn of(company: &Company<'_>, store: &ReadStore) -> Result<Transcripts, Refusal> {
        let home = company.records_home()?;
        let directory = Directory::load(store).map_err(|e| Refusal::new(format!("the members: {e}")))?;
        Ok(Transcripts {
            projects: home.claude_projects(),
            members: directory.conversations(&SessionRecords(home.claude_sessions()))?,
        })
    }

    /// Whether `path` is a member's transcript.
    fn holds(&self, path: &Path) -> bool {
        let session = path.file_stem().and_then(|name| name.to_str());
        path.extension().is_some_and(|kind| kind == "jsonl") && session.is_some_and(|id| self.members.contains(id))
    }
}

impl Firings {
    /// `event` over the last days of the members' `transcripts`: the end of each, at most the same length of all. A
    /// transcript that does not read is left out, logged.
    pub fn of(event: &Event, transcripts: &Transcripts) -> io::Result<Firings> {
        let since = SystemTime::now() - DAYS;
        let tails = Tail::recent(transcripts, since)?;
        let since = Timestamp::try_from(since).map_err(io::Error::other)?;
        let wanted = Wanted::from(event);
        let mut firings = Firings::default();
        let mut fired: Vec<Fired> = Vec::new();
        let share = tails.len().div_ceil(THREADS).max(1);
        let read: Vec<Vec<(usize, Vec<Fired>)>> = thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .map(|lane| {
                    let (tails, wanted) = (&tails, &wanted);
                    scope.spawn(move || {
                        let mine = tails.iter().skip(lane).step_by(THREADS);
                        let mut read = Vec::with_capacity(share);
                        for tail in mine {
                            match tail.fires(wanted, since) {
                                Ok(fires) => read.push(fires),
                                Err(error) => {
                                    tracing::warn!(%error, path = %tail.path.display(), "a transcript did not read")
                                }
                            }
                        }
                        read
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|thread| {
                    thread
                        .join()
                        .map_err(|_| io::Error::other("a reader of the transcripts panicked"))
                })
                .collect::<io::Result<_>>()
        })?;
        for (steps, places) in read.into_iter().flatten() {
            firings.steps += steps;
            firings.count += places.len();
            firings.sessions += usize::from(!places.is_empty());
            fired.extend(places);
        }
        fired.sort();
        let apart = fired.len().div_ceil(PLACES).max(1);
        firings.places = fired.into_iter().step_by(apart).collect();
        Ok(firings)
    }
}

impl Tail {
    /// The ends of the members' `transcripts` written to since `since`, together at most [`READ`] bytes.
    fn recent(transcripts: &Transcripts, since: SystemTime) -> io::Result<Vec<Tail>> {
        let mut found = Vec::new();
        for project in fs::read_dir(&transcripts.projects)? {
            let project = project?.path();
            if !project.is_dir() {
                continue;
            }
            for file in fs::read_dir(project)? {
                let path = file?.path();
                if !transcripts.holds(&path) {
                    continue;
                }
                let kept = fs::metadata(&path)?;
                if kept.modified()? >= since {
                    found.push((path, kept.len()));
                }
            }
        }
        let each = Self::share(found.iter().map(|&(_, size)| size).collect());
        let tail = |(path, size): (PathBuf, u64)| Tail {
            path,
            from: size.saturating_sub(each),
        };
        Ok(found.into_iter().map(tail).collect())
    }

    /// The most bytes to read of each file so that all of them come to [`READ`]: a file
    /// shorter than its share leaves the
    /// rest to the longer ones.
    fn share(mut sizes: Vec<u64>) -> u64 {
        sizes.sort_unstable();
        let (mut left, mut files) = (READ, sizes.len() as u64);
        for size in sizes {
            if size > left / files {
                return left / files;
            }
            left -= size;
            files -= 1;
        }
        READ
    }

    /// What it tells, oldest first.
    pub(crate) fn tellings(&self) -> io::Result<Tellings<BufReader<File>>> {
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(self.from))?;
        let mut reader = BufReader::with_capacity(1 << 20, file);
        if self.from > 0 {
            reader.skip_until(b'\n')?;
        }
        Ok(Tellings::of(reader))
    }

    /// Its calls since `since`, counted, and each place `wanted` happened at.
    fn fires(&self, wanted: &Wanted, since: Timestamp) -> io::Result<(usize, Vec<Fired>)> {
        let session = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let (mut steps, mut fired) = (0, Vec::new());
        for telling in self.tellings()? {
            let Telling { entry, at, told, .. } = telling?;
            if at.is_some_and(|at| at < since) {
                continue;
            }
            let heard = match &told {
                Told::Call(call) => {
                    steps += 1;
                    Heard::call(call)
                }
                Told::Message(text) => Heard::message(text),
            };
            fired.extend(heard.hears(wanted).map(|text| Fired {
                session: session.clone().into_owned(),
                entry,
                text,
            }));
        }
        Ok((steps, fired))
    }
}

//! What one step of a session says to a note's event: the lines of its command, the file its tool wrote, what it
//! answered, or a message that came. The hook asks it at each call, and `co memory propose` over the members' last days.
//!
//! A command says its words, without the text it carries: the pattern of a search, a message, and what it writes into a
//! file. A call that speaks, one with `co msg` or another of [`SPEAKS`], says nothing of its own.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Seek as _,
        SeekFrom,
    },
    iter,
    ops::Range,
    path::{
        Path,
        PathBuf,
    },
    thread,
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    Refusal,
    SessionRecords,
};
use co_ledger::notes::{
    AnyOf,
    Event,
    On,
};
use co_store::{
    roster::Directory,
    store::ReadStore,
};
use jiff::Timestamp;
use thiserror::Error;

use crate::{
    Company,
    cmd::hook::{
        call::ToolCall,
        closed::{
            DEEPEST,
            GIT_GREP_VALUED,
            PRINTERS,
            SPEAKERS,
            Text,
            Unsaid as _,
            searched,
        },
        triggers::{
            EXITED,
            Telling,
            Tellings,
            Told,
        },
    },
};
use co_usage::shell::{
    Ran,
    Script,
};

/// The shells whose `-c` runs a line of commands.
pub(crate) const SHELLS: [&str; 3] = ["sh", "bash", "zsh"];
/// The programs whose `-c` or `-e` is code of their own.
const INTERPRETERS: [&str; 4] = ["python3", "node", "perl", "ruby"];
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
/// The names of our own program.
const OURS: [&str; 2] = ["co", "co-current"];
/// What our own program does where it speaks of other calls: a question, a message, a note, a decision.
const SPEAKS: [&str; 5] = ["recall", "msg", "memory", "note", "decision"];
/// The programs that run the queries of a heredoc.
const QUERIES: [&str; 2] = ["psql", "sqlite3"];
/// What ends a line that goes on in the next.
const GOES_ON: &str = "\\\n";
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

/// How words are found in a text: where they stand in it.
type At = fn(&Plain, &Plain) -> Option<usize>;

/// Words as an event compares them: in lower case, any space one blank.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
        self.0
            .match_indices(wanted.as_str())
            .map(|(at, _)| at)
            .find(|&at| {
                let before = self.0[..at].chars().next_back();
                let after = self.0[at + wanted.len()..].chars().next();
                !(first.is_alphanumeric() && before.is_some_and(joins)
                    || last.is_alphanumeric() && after.is_some_and(joins))
            })
    }

    /// Where `words` stand in it, each a word of a command as a whole: `claude` stands not in `~/.claude/x`.
    fn ran(&self, words: &Plain) -> Option<usize> {
        format!(" {} ", self.0).find(&format!(" {} ", words.0))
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
        let plain =
            |words: &[String]| words.iter().map(|words| Plain::of(words)).collect();
        let forms =
            |words: &[AnyOf]| words.iter().map(|any| plain(any.forms())).collect();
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
    /// The step's call speaks of other calls or ran no command, so what it showed is another text's.
    #[error(
        "the call speaks of other calls or ran no command, so what it showed is no event; quote the answer of a call that did something"
    )]
    OnlySpoke,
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
    /// Each line of its command without the text it carries, none of one that speaks; or the tool's name and what it was
    /// given.
    calls: Vec<Plain>,
    /// Each command that ran, its variables filled in, or the tool as in `calls`: they were answered.
    ran: Vec<Plain>,
    /// The path of the file its tool wrote.
    written: Option<Plain>,
    /// That path where the file was not there before.
    created: Option<Plain>,
    /// What the call answered; none of one that speaks, but for a refusal.
    answer: Option<Plain>,
    /// The words of a message.
    message: Option<Plain>,
}

impl Heard {
    /// What `call` lets be heard, once it answered.
    pub fn call(call: &ToolCall) -> Heard {
        let given = &call.tool_input;
        let (calls, ran, speaks) = match &given.command {
            Some(command) => {
                let inner = Inner::all(command);
                let speaks = inner.iter().any(|inner| inner.ran.speaks());
                let ran = inner.iter().map(Inner::plain).collect();
                let calls = if speaks {
                    Vec::new()
                } else {
                    said(command, DEEPEST).lines().map(Plain::of).collect()
                };
                (calls, ran, speaks)
            }
            None => {
                let named = [&given.file_path, &given.path, &given.skill];
                let named = named.into_iter().flatten().map(String::as_str);
                let words: Vec<&str> =
                    iter::once(call.tool_name.as_str()).chain(named).collect();
                let tool = Plain::of(&words.join(" "));
                (vec![tool.clone()], vec![tool], false)
            }
        };
        // A refused call showed nothing, so its refusal counts whatever it would have shown.
        let refused = call
            .error
            .as_deref()
            .is_some_and(|error| !error.starts_with(EXITED));
        Heard {
            calls,
            ran,
            written: call
                .written()
                .map(|path| Plain::of(&path.to_string_lossy())),
            answer: call
                .answered()
                .filter(|_| refused || !speaks)
                .map(|text| Plain::of(&text)),
            created: call
                .created()
                .map(|path| Plain::of(&path.to_string_lossy())),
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
                On::Answer if !self.ran.is_empty() => Missed::OnlySpoke,
                on => Missed::Kind(on),
            });
        }
        let stands =
            |words: &Plain, at: At| texts.iter().any(|text| at(text, words).is_some());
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
        Some(if together {
            Missed::Command
        } else {
            Missed::Apart
        })
    }

    /// The texts an event of the kind `on` is heard in, and how its words are found there.
    fn texts(&self, on: On) -> (&[Plain], At) {
        match on {
            On::Call => (&self.calls, Plain::at),
            On::Written => (self.written.as_slice(), Plain::within),
            On::Created => (self.created.as_slice(), Plain::within),
            On::Message => (self.message.as_slice(), Plain::at),
            On::Answer => (self.answer.as_slice(), Plain::at),
        }
    }

    /// The text around the first of the words `wanted` names, where they were heard.
    fn hears(&self, wanted: &Wanted) -> Option<String> {
        let (texts, at) = self.texts(wanted.on);
        let mut found = texts.iter().filter_map(|text| {
            Some(text.around(text.holds(&wanted.has, &wanted.lacks, at)?))
        });
        let asked = wanted.on != On::Answer
            || wanted.command.is_empty()
            || self
                .ran
                .iter()
                .any(|ran| ran.holds(&wanted.command, &[], Plain::ran).is_some());
        found.next().filter(|_| asked)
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
        for telling in
            Tellings::of(BufReader::with_capacity(1 << 20, File::open(transcript)?))
        {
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
                let said = [
                    given.command,
                    given.file_path,
                    given.path,
                    given.skill,
                    answer,
                ];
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

impl Inner {
    /// Each command that a call of the shell with `command` runs, its variables filled in: those inside its quotes too, and
    /// those of a heredoc that a shell reads.
    pub(crate) fn all(command: &str) -> Vec<Inner> {
        let filled = Ran::with_known_variables(command, "~");
        let mut inner = Inner::each(&Ran::without_heredocs(&filled), DEEPEST);
        // What fills the variables in leaves the heredocs out.
        let script = Script::from(command);
        let bodies = script.run_by(is_shell);
        inner.extend(bodies.flat_map(|body| Inner::each(body, DEEPEST)));
        inner
    }

    /// Each command `line` runs, those inside its quotes too, as in `echo "$(curl x)"`, at most `deep` of them inside one
    /// another.
    fn each(line: &str, deep: usize) -> Vec<Inner> {
        let hidden = Text::hidden(line, deep).into_iter();
        let hidden = hidden.flat_map(|line| Inner::each(line, deep - 1));
        commands(line).into_iter().chain(hidden).collect()
    }

    /// Its words, the program by its name alone, without the text it carries.
    fn plain(&self) -> Plain {
        let words = iter::once(self.ran.program.as_str()).chain(self.ran.works_on());
        Plain::of(&format!(
            "{}{}",
            self.within,
            words.collect::<Vec<_>>().join(" ")
        ))
    }
}

/// Whether `program` runs the lines of a text it reads, here or on another machine.
fn is_shell(program: &str) -> bool {
    program == "ssh" || SHELLS.contains(&program)
}

/// The texts that a command line hands to programs.
trait Hands {
    /// The text of each heredoc that a program runs of which `runs` holds, also one that another starts, as in `docker run -i
    /// alpine sh`.
    fn run_by(&self, runs: fn(&str) -> bool) -> impl Iterator<Item = &str>;
}

impl Hands for Script {
    fn run_by(&self, runs: fn(&str) -> bool) -> impl Iterator<Item = &str> {
        let is_run = move |reader: &Ran| {
            runs(&reader.program) || reader.args.iter().any(|arg| runs(arg))
        };
        self.heredocs
            .iter()
            .filter(move |heredoc| heredoc.readers().iter().any(is_run))
            .map(|heredoc| heredoc.body.as_str())
    }
}

/// `command` without the text it carries. What that text has the shell run, and what a program runs of a heredoc, stand
/// on lines of their own, at most `deep` of them inside one another.
fn said(command: &str, deep: usize) -> String {
    let script = Script::from(command);
    let mut left = script.commands.replace(GOES_ON, " ");
    let mut inner = Vec::new();
    if let Some(deeper) = deep.checked_sub(1) {
        let hidden = Text::hidden(&left, deep).into_iter();
        let run = hidden.chain(script.run_by(is_shell));
        inner.extend(run.map(|line| said(line, deeper)));
    }
    let queries = script.run_by(|program| QUERIES.contains(&program));
    inner.extend(queries.map(str::to_owned));
    let mut from = 0;
    for Inner { ran, .. } in commands(command) {
        let kept = ran.works_on().into_iter().filter(|arg| !arg.is_empty());
        let mut kept = kept.peekable();
        for arg in ran.args.iter().filter(|arg| !arg.is_empty()) {
            let is_kept = kept.next_if(|kept| kept == arg).is_some();
            // One that the shell reads otherwise than it is written is passed over.
            let Some(place) = written(&left, from, arg) else {
                continue;
            };
            from = place.end;
            if !is_kept {
                from = place.start + 1;
                left.replace_range(place, " ");
            }
        }
    }
    for line in inner {
        left.push('\n');
        left.push_str(&line);
    }
    left
}

/// Where `arg` stands in `line` from `from` on; of an option whose value alone is quoted, as in `--grep='a b'`, that value.
fn written(line: &str, from: usize, arg: &str) -> Option<Range<usize>> {
    let find = |from: usize, text: &str| {
        let at = from + line[from..].find(text)?;
        Some(at..at + text.len())
    };
    find(from, arg).or_else(|| {
        let at = arg.find('=')? + 1;
        find(find(from, &arg[..at])?.end, &arg[at..])
    })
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

impl ToolCall {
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
    /// Whether it runs programs in a language of their own.
    fn interprets(&self) -> bool;

    /// Which of its arguments is a line of commands: what a shell's `-c` or `ssh` runs.
    fn script(&self) -> Option<usize>;

    /// The file `sed` or `perl` edits in place.
    fn edited(&self) -> Option<&str>;

    /// Whether our own program speaks of other calls in it.
    fn speaks(&self) -> bool;

    /// Its arguments without the text it carries.
    fn works_on(&self) -> Vec<&str>;
}

/// Whether `program`, by its name alone, runs programs in a language of their own.
pub(crate) fn is_interpreter(program: &str) -> bool {
    program.starts_with("python") || INTERPRETERS.contains(&program)
}

impl Asked for Ran {
    fn interprets(&self) -> bool {
        is_interpreter(&self.program)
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
                .position(|arg| {
                    arg.starts_with('-') && !arg.starts_with("--") && arg.ends_with('c')
                })
                .map(|flag| flag + 1)
                .filter(|&script| script < args.len()),
            _ => None,
        }
    }

    fn edited(&self) -> Option<&str> {
        let edits = matches!(self.program.as_str(), "sed" | "perl")
            && self
                .args
                .iter()
                .any(|arg| arg.starts_with("-i") || arg.starts_with("-pi"));
        let mut named = self.args.iter().map(String::as_str);
        named
            .rfind(|arg| !arg.starts_with(['-', '>']))
            .filter(|_| edits)
    }

    fn speaks(&self) -> bool {
        OURS.contains(&self.program.as_str())
            && self.verb().is_some_and(|verb| SPEAKS.contains(&verb))
    }

    fn works_on(&self) -> Vec<&str> {
        let args = || self.args.iter().map(String::as_str);
        let program = self.program.as_str();
        // Sent into a file, it is a text being written.
        if PRINTERS.contains(&program) && !self.into.is_empty() {
            return Vec::new();
        }
        let greps = args().position(|arg| arg == "grep");
        let speaks = SPEAKERS.contains(&program);
        let is_said = |arg: &str| {
            let option = arg.split_once('=').map(|(option, _)| option);
            speaks && option.is_some_and(|option| SAYS.contains(&option))
        };
        match greps.filter(|_| program == "git" && self.verb() == Some("grep")) {
            Some(at) => args()
                .take(at + 1)
                .chain(searched(args().skip(at + 1), GIT_GREP_VALUED))
                .collect(),
            None => {
                let mut args = self.unsaid();
                args.retain(|arg| !is_said(arg));
                args
            }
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
    pub(crate) fn of(
        company: &Company<'_>,
        store: &ReadStore,
    ) -> Result<Transcripts, Refusal> {
        let home = company.records_home()?;
        let directory = Directory::load(store)
            .map_err(|e| Refusal::new(format!("the members: {e}")))?;
        Ok(Transcripts {
            projects: home.claude_projects(),
            members: directory.conversations(&SessionRecords(home.claude_sessions()))?,
        })
    }

    /// Whether `path` is a member's transcript.
    fn holds(&self, path: &Path) -> bool {
        let session = path.file_stem().and_then(|name| name.to_str());
        path.extension().is_some_and(|kind| kind == "jsonl")
            && session.is_some_and(|id| self.members.contains(id))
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
                    thread.join().map_err(|_| {
                        io::Error::other("a reader of the transcripts panicked")
                    })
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
    fn fires(
        &self,
        wanted: &Wanted,
        since: Timestamp,
    ) -> io::Result<(usize, Vec<Fired>)> {
        let session = self.path.file_stem().unwrap_or_default().to_string_lossy();
        let (mut steps, mut fired) = (0, Vec::new());
        for telling in self.tellings()? {
            let Telling {
                entry, at, told, ..
            } = telling?;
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

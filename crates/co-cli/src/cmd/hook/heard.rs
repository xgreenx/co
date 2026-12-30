//! What one step of a session says to a note's event: the lines of its command, the file its tool wrote, what it
//! answered, or a message that came. The hook asks it at each call, and `co memory propose` over the members' last days.
//!
//! Words are looked for as they stand: a line that quotes a command holds its words too. A call that speaks, one with
//! `co msg` or another of [`SPEAKS`], says nothing of its own.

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
    IfThere as _,
    Refusal,
    SessionRecords,
};
use co_ledger::notes::{
    AnyOf,
    Event,
    On,
};
use co_store::{
    action::STORED,
    roster::Directory,
    store::ReadStore,
};
use jiff::Timestamp;
use thiserror::Error;

use crate::{
    Company,
    cmd::hook::{
        call::{
            ToolCall,
            ToolInput,
        },
        triggers::{
            EXITED,
            Telling,
            Tellings,
            Told,
        },
    },
};

/// The words of a call that speaks of other calls: a question, a message, a note, a decision.
const SPEAKS: [&str; 10] = [
    "co recall",
    "co msg",
    "co memory",
    "co note",
    "co decision",
    "co-current recall",
    "co-current msg",
    "co-current memory",
    "co-current note",
    "co-current decision",
];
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

    /// Where `words` stand in it as the words of a command, whose program may be named by its path: `claude` stands in
    /// `bin/claude -p`, and not in `~/.claude/x` or `claude/x`.
    fn ran(&self, words: &Plain) -> Option<usize> {
        self.0
            .match_indices(&words.0)
            .map(|(at, _)| at)
            .find(|&at| {
                let before = self.0[..at].chars().next_back();
                let after = self.0[at + words.0.len()..].chars().next();
                before.is_none_or(|c| matches!(c, ' ' | '/'))
                    && after.is_none_or(|c| c == ' ')
            })
            .filter(|_| !words.0.is_empty())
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
    /// Each line of its command, none of one that speaks; or the tool's name and what it was given.
    calls: Vec<Plain>,
    /// The words of the whole call, which was answered, without the quotes and operators of the shell.
    asked: Plain,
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
        let whole = match &given.command {
            Some(command) => command.clone(),
            None => {
                let named = [&given.file_path, &given.path, &given.skill];
                let named = named.into_iter().flatten().map(String::as_str);
                let words: Vec<&str> =
                    iter::once(call.tool_name.as_str()).chain(named).collect();
                words.join(" ")
            }
        };
        let line = Plain::of(&whole);
        let speaks = given.command.is_some()
            && SPEAKS
                .iter()
                .any(|words| line.at(&Plain::of(words)).is_some());
        let words: Vec<&str> = ToolInput::split(&whole).collect();
        let lines = whole.replace(GOES_ON, " ");
        let lines = lines.lines().filter(|_| !speaks);
        // A refused call showed nothing, so its refusal counts whatever it would have shown.
        let refused = call
            .error
            .as_deref()
            .is_some_and(|error| !error.starts_with(EXITED));
        Heard {
            calls: lines.map(Plain::of).collect(),
            asked: Plain::of(&words.join(" ")),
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
                On::Answer if !self.asked.0.is_empty() => Missed::OnlySpoke,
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
            || self.asked.holds(&wanted.command, &[], Plain::ran).is_some();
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
    /// The folder of the conversations that no chat holds, by the key of the action of each.
    pub stored: PathBuf,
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
            stored: company.state_dir()?.join(STORED),
            members: directory.conversations(&SessionRecords(home.claude_sessions()))?,
        })
    }

    /// The transcripts that no chat holds and that name any of the steps `entries`, each with those that it names. The
    /// conversation of a chat goes there once the chat goes on with something else, under the same name. It reads each of them
    /// once, and none for no step.
    pub(crate) fn of_steps<'e>(
        &self,
        entries: &BTreeSet<&'e str>,
    ) -> io::Result<Vec<(PathBuf, BTreeSet<&'e str>)>> {
        let mut found = Vec::new();
        if entries.is_empty() {
            return Ok(found);
        }
        let mut folders = vec![self.stored.clone()];
        while let Some(folder) = folders.pop() {
            for file in fs::read_dir(&folder).if_there()?.into_iter().flatten() {
                let file = file?;
                let path = file.path();
                if file.file_type()?.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|kind| kind == "jsonl") {
                    let named = Transcripts::named(&path, entries)?;
                    found.push((path, named));
                }
            }
        }
        found.retain(|(_, named)| !named.is_empty());
        Ok(found)
    }

    /// Those of `entries` that a line of the file at `path` holds.
    fn named<'e>(
        path: &Path,
        entries: &BTreeSet<&'e str>,
    ) -> io::Result<BTreeSet<&'e str>> {
        let mut named = BTreeSet::new();
        // It may have gone back to a chat meanwhile.
        let Some(file) = File::open(path).if_there()? else {
            return Ok(named);
        };
        for line in BufReader::with_capacity(1 << 20, file).lines() {
            let line = line?;
            named.extend(entries.iter().filter(|entry| line.contains(**entry)));
            if named.len() == entries.len() {
                break;
            }
        }
        Ok(named)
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

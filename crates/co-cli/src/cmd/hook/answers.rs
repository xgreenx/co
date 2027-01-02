//! The answers of `co code` on their way into a conversation. The command keeps its answer here and prints one line. The mod of
//! the session then puts the whole answer behind the call as a row of its own, by `co hook bring`. In a session without that mod
//! the hook behind the call puts it behind what the call printed, and of one that is longer than a call shows its two ends. So no
//! pipe of the call cuts it. A subagent has the variables and the processes of its session, so the command tells its call by the
//! line that its shell runs, and the hook, which hears that line too, says whose call it was.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    io::{
        self,
        Read as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    Env,
    Home,
    HookRoom,
    IfThere as _,
    Pid,
    Proc,
    Refusal,
};
use co_review::{
    kept::mark,
    reading::Printed,
};
use co_session::session::Thread;
use co_sys::OwnFolder as _;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};
use shlex::Shlex;

use crate::{
    Context,
    cmd::hook::{
        call::ToolCall,
        long::{
            Long,
            Roomy,
        },
        post::{
            Conversation,
            GAP,
            Kept,
            PostInput,
        },
        seen::Seen,
    },
};

/// The folder in the home's cache of one folder per Claude conversation: the answers that wait for a hook. The hook makes it, so
/// where it is missing no hook takes an answer.
pub(crate) const ANSWERS: &str = "co/answers";
/// The file in it of the lines that went on in the background.
const AWAITED: &str = "awaited.jsonl";
/// What the name of an answer ends with.
const FILE: &str = "json";
/// What the name of one on its way ends with, before the id of the process that brings it: the hook, or the session whose mod
/// does.
const TAKEN: &str = "taken-";
/// What the name of the file ends with that holds all of an answer which is longer than any call shows.
const WHOLE: &str = "txt";
/// What stands before the line in the text that Claude Code gives its shell.
const BEFORE: &str = " && eval ";
/// What stands behind it there.
const BEHIND: &str = "pwd -P";
/// How much later than its call ended a hook may read the clock, by which it reckons when the call began.
const LATE: Duration = Duration::from_secs(60);
/// By how much the system may tell a process's start too late.
const ROUNDED: Duration = Duration::from_secs(1);
/// How long an answer stays that nobody took, as that of a call which was cut off.
const STAYS: Duration = Duration::from_secs(24 * 60 * 60);
/// The characters of a hook's text that stay free for the line which says that an answer waits.
const RESERVE: usize = 300;

/// The variable by which the mod of a session says that it brings the answers: it holds the id of the conversation.
pub(crate) const CARRIES: &str = "CO_CARRIES";
/// The tokens of a conversation that an answer leaves free, for what stands beside it and the reply.
const FREE: usize = 30_000;
/// The most bytes of answers that one list for the mod holds: it reads 4 MiB of what a command prints.
const READ: usize = 4_000_000;

/// What stands before an answer.
const HEAD: &str = "The answer of `co code`:";

/// What `co code` prints in the place of its answer.
pub(crate) const FOLLOWS: &str = "The answer of `co code` follows whole behind this call, whatever the line cuts. A file or a \
                                  program gets it by `--whole`, and so do you where none follows.\n";

/// The mark of a line that a shell of Claude Code runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Line(String);

impl Line {
    fn of(line: &str) -> Line {
        Line(mark(line.trim()))
    }

    /// That which the process `shell` runs.
    fn of_shell(shell: &Proc) -> Option<Line> {
        let mut words = shell.argv.iter().skip_while(|word| *word != "-c");
        Line::given(words.nth(1)?)
    }

    /// The line in the `text` that Claude Code gives its shell.
    fn given(text: &str) -> Option<Line> {
        let (_, typed) = text.split_once(BEFORE)?;
        let line = Shlex::new(typed).next()?;
        typed.contains(BEHIND).then(|| Line::of(&line))
    }
}

/// A line that a shell of Claude Code ran, and since when: the same line may run again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ran {
    line: Line,
    since: Timestamp,
}

impl Ran {
    /// That of the shell which started this process; none where that is no shell of Claude Code's, such as one that runs a script.
    fn above() -> Option<Ran> {
        let own = Pid::own();
        // The parts of a pipe run in shells of their own, which began later and hold the same text.
        let shells = own.ancestors_by(|pid| {
            pid.read()
                .filter(|one| pid == own || Line::of_shell(one).is_some())
        });
        let shell = shells.get(1..)?.last()?;
        Some(Ran {
            line: Line::of_shell(shell)?,
            since: Timestamp::from_second(shell.since).ok()?,
        })
    }
}

/// Whom an answer waits for.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Whose {
    /// Whoever ran this line then.
    Ran(Ran),
    /// One whose call had no room for it.
    Owed(Thread),
}

/// The first lines of an answer.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Begins {
    /// What is the same of all that say nothing new to who has read one of them.
    pub(crate) known_as: String,
    pub(crate) text: String,
}

/// An answer that waits.
#[derive(Debug, Serialize, Deserialize)]
struct Answer {
    whose: Whose,
    /// Left out for a conversation that has read them.
    begins: Begins,
    /// The mark of the look that its reader has with it; none where it shows no code.
    look: Option<String>,
    /// What stands behind the first lines.
    text: String,
    /// The same without the code, for a conversation that has no room for it; none where all of it has room in any.
    #[serde(default)]
    essential: Option<String>,
}

impl Answer {
    /// Becomes the first of `cuts` that `put` takes, or the last one; what became of that.
    fn shrinks(&mut self, cuts: Vec<String>, mut put: impl FnMut(&str) -> Put) -> Put {
        let mut became = Put::TooLong;
        let mut text = String::new();
        for cut in cuts {
            became = put(&cut);
            text = cut;
            if became != Put::TooLong {
                break;
            }
        }
        match text.strip_prefix(&*self.begins.text) {
            // It may come a second time, with its first lines before it.
            Some(behind) => text = behind.trim_start_matches('\n').to_owned(),
            // The cut has taken a part of the first lines too.
            None => self.begins = Begins::default(),
        }
        (self.look, self.text, self.essential) = (None, text, None);
        became
    }

    /// The marks of what its reader has with it.
    fn marks(&self) -> Vec<String> {
        let known = (!self.begins.text.is_empty()).then(|| mark(&self.begins.known_as));
        self.look.iter().cloned().chain(known).collect()
    }
}

/// What became of an answer that was put behind a call.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Put {
    /// It stands there.
    In,
    /// It has no room beside what this call showed.
    Full,
    /// No call of this session has room for it, or the model can't read it beside what the conversation holds.
    TooLong,
}

/// A line that was in the background at a moment, and who reads its answers.
#[derive(Debug, Serialize, Deserialize)]
struct Awaited {
    line: Line,
    by: Thread,
    at: Timestamp,
}

impl Awaited {
    /// Whether this is what `ran`, and not the same line that somebody ran later.
    fn is(&self, ran: &Ran) -> bool {
        self.line == ran.line && ran.since <= self.at + ROUNDED
    }
}

/// The answers that wait for one conversation and its subagents.
pub(crate) struct Answers {
    folder: PathBuf,
}

impl Answers {
    pub(crate) fn of(home: &Home, conversation: &Conversation) -> Answers {
        Answers {
            folder: home.cache(ANSWERS).join(conversation.as_str()),
        }
    }

    /// The call behind which the mod of the session or a hook takes what this process answers, which has the variables `env`; none
    /// where nothing says that one does.
    pub(crate) fn call(&self, env: &Env) -> Option<Ran> {
        let is_taken = self.has_mod(env) || self.folder.is_dir();
        is_taken.then(Ran::above).flatten()
    }

    /// Whether the mod of this very session says that it brings them: a session within another one has the variables of that.
    fn has_mod(&self, env: &Env) -> bool {
        let says = env.0.get(OsStr::new(CARRIES));
        says.is_some_and(|says| Some(says.as_os_str()) == self.folder.file_name())
    }

    /// Keeps the answer to the call that `ran` at `now`: its first lines, `text` behind them, which is the `essential` with the code,
    /// and the mark of the `look` that its reader has then.
    pub(crate) fn keep(
        &self,
        ran: Ran,
        (begins, (text, essential), look): (Begins, (&str, Option<&str>), Option<String>),
        now: Timestamp,
    ) -> io::Result<()> {
        for path in self.files()? {
            if Answers::since(&path).is_some_and(|since| since + STAYS < now) {
                fs::remove_file(path).if_there()?;
            }
        }
        // In the order of their names they are in that of the calls.
        let name = format!("{:020}-{}.{FILE}", now.as_nanosecond(), Pid::own().0);
        let answer = Answer {
            whose: Whose::Ran(ran),
            begins,
            look,
            text: text.trim_matches('\n').to_owned(),
            essential: essential.map(|text| text.trim_matches('\n').to_owned()),
        };
        Answers::write(&self.folder.join(name), &answer)
    }

    /// All files there, that of a hook which was cut off as it took one too.
    fn files(&self) -> io::Result<Vec<PathBuf>> {
        let listed = fs::read_dir(&self.folder).if_there()?;
        let paths = listed.into_iter().flatten().map(|one| Ok(one?.path()));
        paths.collect()
    }

    /// The process that brings the one in `path`; none while none does.
    fn taken_by(path: &Path) -> Option<Pid> {
        let end = path.extension().and_then(OsStr::to_str)?;
        end.strip_prefix(TAKEN)?.parse().ok().map(Pid)
    }

    /// The files of those that wait, the oldest first, with those whose bringer was ended before it had brought them, and those
    /// that `by` itself took and does not hold.
    fn waiting(&self, by: Pid, held: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
        let mut paths = self.files()?;
        paths.retain(|path| match Answers::taken_by(path) {
            Some(taker) if taker == by => !held.contains(path),
            Some(taker) => taker.read().is_none(),
            None => path.extension().is_some_and(|end| end == FILE),
        });
        paths.sort();
        Ok(paths)
    }

    /// Whether the mod of the session has put one into the conversation itself that no request of the model carried yet. One that it
    /// put into a subagent's holds back nothing here.
    pub(crate) fn are_coming(&self) -> bool {
        let is_taken = |path: &PathBuf| {
            let taker = Answers::taken_by(path).filter(|taker| *taker != Pid::own());
            taker.is_some_and(|taker| taker.read().is_some())
        };
        let files = self.files().unwrap_or_default();
        let mut taken = files.iter().filter(|path| is_taken(path));
        taken.any(|path| {
            let answer = Answers::read::<Answer>(path).ok().flatten();
            answer.is_some_and(
                |answer| matches!(answer.whose, Whose::Owed(thread) if thread == Thread::Main),
            )
        })
    }

    /// When the answer in `path` was kept.
    fn since(path: &Path) -> Option<Timestamp> {
        let (since, _) = path.file_stem()?.to_str()?.split_once('-')?;
        Timestamp::from_nanosecond(since.parse().ok()?).ok()
    }

    fn write(path: &Path, answer: &Answer) -> io::Result<()> {
        let text = serde_json::to_vec(answer).map_err(io::Error::other)?;
        Kept(path).replace(&text)
    }

    /// What `path` holds; none once another hook took it.
    fn read<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
        let text = fs::read(path).if_there()?;
        let read = text.map(|text| serde_json::from_slice(&text));
        read.transpose().map_err(io::Error::other)
    }

    /// The lines from the background whose answers `thread` reads.
    fn awaited(&self, thread: &Thread) -> io::Result<Vec<Awaited>> {
        let text = fs::read_to_string(self.folder.join(AWAITED)).if_there()?;
        let text = text.unwrap_or_default();
        let lines = text
            .lines()
            .filter_map(|line| serde_json::from_str::<Awaited>(line).ok());
        Ok(lines.filter(|awaited| awaited.by == *thread).collect())
    }
}

/// A call or a prompt behind which a hook runs, and what it takes of the answers that wait.
pub(crate) struct Taker {
    answers: Answers,
    /// What the conversation has read; none for a subagent, whose reading is not the conversation's.
    seen: Option<Seen>,
    thread: Thread,
    /// The line that the call ran; none for another tool and for a prompt.
    line: Option<Line>,
    /// When the call began.
    began: Option<Timestamp>,
    /// Since when the line is in the background, where it is.
    goes_on: Option<Timestamp>,
    /// What the hook brings.
    brings: Vec<Brings>,
    /// Whether the mod of the session brings them, so that a hook takes none.
    has_mod: bool,
    /// The process in whose name it takes them: this hook, or the session whose mod brings them.
    by: Pid,
    /// Those that the mod holds already.
    held: Vec<PathBuf>,
}

/// An answer on its way: only once the hook has printed it, its file goes and it counts as read.
struct Brings {
    file: PathBuf,
    /// The marks of what its reader has with it.
    marks: Vec<String>,
}

impl Taker {
    /// That of the hook's `input` at `now`, whose tool call is `call`; none for a mod's call, which no model reads.
    pub(crate) fn of(
        (input, call): (&PostInput, Option<&ToolCall>),
        (home, env): (&Home, &Env),
        now: Timestamp,
    ) -> Option<Taker> {
        let (conversation, thread) = input.reader()?;
        let line = call.and_then(|call| call.tool_input.command.as_deref());
        let answered = call.and_then(|call| call.tool_response.as_ref());
        let answers = Answers::of(home, &conversation);
        Some(Taker {
            has_mod: answers.has_mod(env),
            answers,
            seen: (thread == Thread::Main).then(|| Seen::of(home, &conversation)),
            thread,
            line: line.map(Line::of),
            began: input.began(now),
            goes_on: answered
                .and_then(|answer| answer.background_task_id.as_ref())
                .map(|_| now),
            brings: Vec::new(),
            by: Pid::own(),
            held: Vec::new(),
        })
    }

    /// Puts each answer that waits for its reader behind the output, where `roomy` holds one, else beside the call, in their
    /// order and as far as there is room. The others come with a later call, and nobody reads one behind a call whose turn `is_over`.
    /// Of one that is longer than any call shows it stands there where its code is, else its two ends, with the path of a file that
    /// holds all.
    pub(crate) fn takes(
        &mut self,
        is_over: bool,
        (added, roomy): (&mut Vec<String>, &mut Option<Roomy>),
    ) {
        let taken = |added: &[String]| -> usize {
            let parts = added.iter().map(|part| part.encode_utf16().count());
            parts.map(|part| part + GAP.len()).sum()
        };
        let mut beside = HookRoom::hook().less(taken(added) + RESERVE);
        let mut texts = Vec::new();
        let put = |answer: &str| {
            let text = format!("{HEAD}\n{answer}");
            match roomy {
                _ if is_over => Put::Full,
                Some(roomy) if roomy.is_past_all(&text) => Put::TooLong,
                Some(roomy) => match roomy.take(text) {
                    true => Put::In,
                    false => Put::Full,
                },
                None if beside.take(&format!("{text}{GAP}")) => {
                    texts.push(text);
                    Put::In
                }
                // Behind a command there is more room than here.
                None => Put::Full,
            }
        };
        let ends = |answer: &Answer, whole: &str, path: &Path| {
            let all = path.with_extension(WHOLE);
            Kept(&all).replace(whole.as_bytes())?;
            let essential = answer.essential.as_ref().map(|essential| {
                format!(
                    "{}\nAll of it has {} characters, more than a call shows, and stands in {}. So here stands where it is, without the \
                     code: ask for what you need of it.\n\n{essential}",
                    answer.begins.text,
                    whole.chars().count(),
                    all.display()
                )
            });
            let cuts = essential.into_iter().chain([Long::ends(whole, &all)]);
            Ok(cuts.collect())
        };
        let left = self.taken(put, ends).unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook: an answer of co code stays where it waits");
            0
        });
        added.extend(texts);
        let waits = format!(
            "Answers of `co code` without room beside this call: {left}. They come whole behind your next command that goes \
             through and prints little."
        );
        // Where the messages leave no room for it, the line that the command printed says that an answer comes.
        if left > 0 && !is_over && HookRoom::hook().less(taken(added)).take(&waits) {
            added.push(waits);
        }
    }

    /// Takes those that `put` has room for; of one that is too long the first stands there that has room of what `cut` makes of it,
    /// its whole text and its path. How many it had no room for that waited for this call.
    fn taken(
        &mut self,
        mut put: impl FnMut(&str) -> Put,
        cut: impl Fn(&Answer, &str, &Path) -> io::Result<Vec<String>>,
    ) -> io::Result<usize> {
        let Answers { folder } = &self.answers;
        if !folder.is_dir() {
            folder.make_own()?;
        }
        if let (Some(at), Some(line)) = (self.goes_on, &self.line) {
            Kept(&folder.join(AWAITED)).append(&Awaited {
                line: line.clone(),
                by: self.thread.clone(),
                at,
            })?;
        }
        if self.has_mod && self.by == Pid::own() {
            return Ok(0);
        }
        let waiting = self.answers.waiting(self.by, &self.held)?;
        if waiting.is_empty() {
            return Ok(0);
        }
        let awaited = self.answers.awaited(&self.thread)?;
        let (mut left, mut is_full) = (0, false);
        let mut told = BTreeSet::new();
        for path in waiting {
            // One that does not read keeps none of the others back.
            let claimed = self.claimed(&path, &awaited).unwrap_or_else(|error| {
                tracing::warn!(path = %path.display(), %error, "co hook: an answer of co code does not read");
                None
            });
            let Some((file, mut answer)) = claimed else {
                continue;
            };
            let known_as = &answer.begins.known_as;
            if told.contains(known_as) || self.has_read(known_as) {
                answer.begins = Begins::default();
            }
            let whole = format!("{}\n{}", answer.begins.text, answer.text);
            let mut became = match is_full {
                true => Put::Full,
                false => put(&whole),
            };
            if became == Put::TooLong {
                // It would keep back all that come after it.
                let cuts = cut(&answer, &whole, &path)?;
                became = answer.shrinks(cuts, &mut put);
            }
            is_full = became != Put::In;
            if !is_full {
                if !answer.begins.text.is_empty() {
                    told.insert(answer.begins.known_as.clone());
                }
                let marks = answer.marks();
                if self.by != Pid::own() {
                    // Another process notes that it is read, and it may be a later session that brings it.
                    let whose = Whose::Owed(self.thread.clone());
                    Answers::write(&file, &Answer { whose, ..answer })?;
                }
                self.brings.push(Brings { file, marks });
                continue;
            }
            left += usize::from(matches!(answer.whose, Whose::Ran(_)));
            let owed = Answer {
                whose: Whose::Owed(self.thread.clone()),
                ..answer
            };
            Answers::write(&path.with_extension(FILE), &owed)?;
            fs::remove_file(file)?;
        }
        Ok(left)
    }

    /// Whether the conversation has read the first lines that are `known_as` this; never of a subagent, nor where it is not known.
    fn has_read(&self, known_as: &str) -> bool {
        let has = self
            .seen
            .as_ref()
            .map(|seen| seen.has(&[known_as.to_owned()]));
        has.is_some_and(|has| has.is_ok_and(|has| !has.is_empty()))
    }

    /// The answer in `path` with the file that it lies in now, where no other hook takes it while this one runs; none where it
    /// waits for somebody else.
    fn claimed(
        &self,
        path: &Path,
        awaited: &[Awaited],
    ) -> io::Result<Option<(PathBuf, Answer)>> {
        let is_own = |answer: &Answer| self.is_for(answer, awaited);
        if !Answers::read(path)?.as_ref().is_some_and(is_own) {
            return Ok(None);
        }
        // Of the hooks that run at once one alone can rename it.
        let file = path.with_extension(format!("{TAKEN}{}", self.by.0));
        if fs::rename(path, &file).if_there()?.is_none() {
            return Ok(None);
        }
        // Since it was read, another hook may have taken it and put it back for its own reader.
        match Answers::read(&file)?.filter(is_own) {
            Some(answer) => Ok(Some((file, answer))),
            None => {
                fs::rename(&file, path.with_extension(FILE))?;
                Ok(None)
            }
        }
    }

    /// Whether `answer` waits for this reader.
    fn is_for(&self, answer: &Answer, awaited: &[Awaited]) -> bool {
        match &answer.whose {
            Whose::Owed(thread) => *thread == self.thread,
            Whose::Ran(ran) if awaited.iter().any(|awaited| awaited.is(ran)) => true,
            // One from long before is of a call with the same line that was cut off.
            Whose::Ran(ran) => {
                self.line.as_ref() == Some(&ran.line)
                    && self.began.is_none_or(|began| ran.since + LATE >= began)
            }
        }
    }

    /// Notes that the hook has printed what it brings, so that its reader has it.
    pub(crate) fn printed(self) {
        for Brings { file, marks } in self.brings {
            if let Some(Err(error)) = self.seen.as_ref().map(|seen| seen.marked(marks)) {
                tracing::warn!(%error, "co hook: an answer is not noted as read, so it is told again");
            }
            if let Err(error) = fs::remove_file(&file) {
                tracing::warn!(file = %file.display(), %error, "co hook: an answer that was brought stays");
            }
        }
    }
}

/// `co hook bring`.
#[derive(Debug, Args)]
pub struct BringHook {}

/// What the mod tells beside the call, which it writes as Claude Code writes one to a hook.
#[derive(Debug, Default, Deserialize)]
struct Asks {
    /// The files of the answers that it put into the conversation and that no request carried yet.
    #[serde(default)]
    held: Vec<PathBuf>,
    /// The tokens that the conversation holds without them.
    #[serde(default)]
    used: usize,
    /// The most that it may hold; none where that is not known.
    #[serde(default)]
    window: Option<usize>,
}

impl Asks {
    /// The tokens that the conversation has room for.
    fn room(&self) -> usize {
        self.window
            .map_or(usize::MAX, |window| window.saturating_sub(self.used + FREE))
    }
}

/// A text that a model reads.
trait InTokens {
    /// The most tokens that it takes: about twice what usual code does, and no fewer than one of random signs, which whoever wrote
    /// the code may have chosen. A byte of a large letter, a digit, a mark or a sign outside ASCII counts as one, and so does a
    /// small letter of a run that is no word; those of a word count as four for five.
    fn tokens_at_most(&self) -> usize;
}

impl InTokens for str {
    fn tokens_at_most(&self) -> usize {
        /// The letters of a long word.
        const WORD: usize = 12;
        /// How many equal blanks are one token.
        const BLANKS: usize = 16;
        let runs = self.as_bytes().chunk_by(|one, next| {
            one.is_ascii_lowercase() && next.is_ascii_lowercase()
                || one.is_ascii_whitespace() && next.is_ascii_whitespace()
        });
        let mut runs = runs.peekable();
        let mut tokens = 0;
        while let Some(run) = runs.next() {
            tokens += match run {
                // It goes with a word behind it.
                b" " => {
                    let next = runs.peek().and_then(|next| next.first());
                    usize::from(!next.is_some_and(u8::is_ascii_alphabetic))
                }
                [one, ..] if one.is_ascii_lowercase() => match run.len() {
                    letters @ ..=WORD => (letters * 4).div_ceil(5),
                    letters => letters,
                },
                [one, ..] if one.is_ascii_whitespace() => {
                    let equal = run.chunk_by(|one, next| one == next);
                    let blanks: usize = equal.map(|one| 1 + one.len() / BLANKS).sum();
                    // A line's end goes with the indent behind it.
                    (blanks - 1).max(1)
                }
                _ => 1,
            };
        }
        tokens
    }
}

/// An answer that the mod puts into the conversation.
#[derive(Debug, Serialize)]
struct Brought {
    /// What it names once a request carried the text.
    file: PathBuf,
    text: String,
}

impl BringHook {
    /// Prints, as a list, each answer that waits for the reader of the call on standard input, whole.
    pub fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text).map_err(Refusal::of)?;
        let input: PostInput = serde_json::from_str(&text).map_err(Refusal::of)?;
        let asks: Asks = serde_json::from_str(&text).map_err(Refusal::of)?;
        // At the start of a turn there is no call.
        let call = serde_json::from_str::<ToolCall>(&text).ok();
        let home = Home::of_env().map_err(Refusal::of)?;
        let now = ctx.company.now();
        let env = ctx.company.env();
        let taker = Taker::of((&input, call.as_ref()), (&home, env), now);
        let room = asks.room();
        let brought = match taker {
            Some(taker) => Taker {
                by: Answers::session(),
                held: asks.held,
                ..taker
            }
            .brings_all(room)
            .map_err(Refusal::of)?,
            None => Vec::new(),
        };
        let line = serde_json::to_string(&brought).map_err(Refusal::of)?;
        writeln!(ctx.out, "{line}").map_err(Refusal::of)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl Answers {
    /// The session above this process, which its mod started.
    fn session() -> Pid {
        let above = Pid::own().ancestors();
        let mut claudes = above.iter().skip(1).filter(|one| one.is_claude());
        let session = claudes.next().or_else(|| above.get(1));
        session.map_or_else(Pid::own, |session| session.pid)
    }
}

impl Taker {
    /// The most tokens of those that the mod put into what its reader reads, and that no request carried yet.
    fn coming(&self) -> io::Result<usize> {
        let mut tokens = 0;
        for file in &self.held {
            let answer = Answers::read::<Answer>(file)?;
            let own = answer.filter(|answer| match &answer.whose {
                Whose::Owed(thread) => *thread == self.thread,
                Whose::Ran(_) => false,
            });
            tokens += own.map_or(0, |answer| {
                answer.begins.text.tokens_at_most() + answer.text.tokens_at_most()
            });
        }
        Ok(tokens)
    }

    /// Takes all that wait for its reader, each whole, where the conversation has `room` for so many tokens. One that is no longer
    /// than a command shows goes in whatever is left, as long as no other is on its way: Claude Code then shortens the conversation as
    /// it would without it.
    fn brings_all(mut self, room: usize) -> io::Result<Vec<Brought>> {
        let coming = self.coming()?;
        let mut left = room.saturating_sub(coming);
        let mut is_coming = coming > 0;
        let mut texts = Vec::new();
        let mut printed = READ;
        let put = |answer: &str| {
            let text = format!("{HEAD}\n{answer}");
            let line = serde_json::to_string(&text).map_or(usize::MAX, |line| line.len());
            let fits = left.checked_sub(text.tokens_at_most());
            let is_usual = text.len() <= Printed::MOST;
            if line > READ || (fits.is_none() && !is_usual) {
                return Put::TooLong;
            }
            match printed.checked_sub(line) {
                Some(rest) if fits.is_some() || !is_coming => {
                    printed = rest;
                    left = fits.unwrap_or_default();
                    is_coming = true;
                    texts.push(text);
                    Put::In
                }
                // It comes with the next call, once the model has read the others.
                _ => Put::Full,
            }
        };
        let waits = self.taken(put, |answer, whole, _| {
            let long = whole.chars().count();
            let essential = answer.essential.as_ref().map(|essential| {
                format!(
                    "{}\nAll of it has {long} characters, more than this conversation has room for. So here stands where it is, \
                     without the code: ask for what you need of it.\n\n{essential}",
                    answer.begins.text
                )
            });
            let error = format!(
                "co code: the output is too huge. All of it has {long} characters, and this conversation has no room even for where \
                 it stands. Ask for less at once."
            );
            Ok(essential.into_iter().chain([error]).collect())
        })?;
        if let Some(last) = texts.last_mut().filter(|_| waits > 0) {
            *last += &format!(
                "\nAnswers of `co code` without room beside these: {waits}. They come whole behind your next command."
            );
        }
        let files = self.brings.into_iter().map(|one| one.file);
        let brought = files.zip(texts);
        Ok(brought.map(|(file, text)| Brought { file, text }).collect())
    }
}

/// `co hook brought`.
#[derive(Debug, Args)]
pub struct BroughtHook {}

/// What a request of the model carried.
#[derive(Debug, Deserialize)]
struct Carried {
    /// The files by which `co hook bring` named it.
    files: Vec<PathBuf>,
}

impl BroughtHook {
    /// Notes that the conversation on standard input holds the answers that its request carried.
    pub fn run(self, _: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text).map_err(Refusal::of)?;
        let input: PostInput = serde_json::from_str(&text).map_err(Refusal::of)?;
        let Carried { files } = serde_json::from_str(&text).map_err(Refusal::of)?;
        let home = Home::of_env().map_err(Refusal::of)?;
        let Some((conversation, thread)) = input.reader() else {
            return Ok(ExitCode::SUCCESS);
        };
        let answers = Answers::of(&home, &conversation);
        let seen = (thread == Thread::Main).then(|| Seen::of(&home, &conversation));
        for file in files {
            // Only an answer of this conversation is taken away.
            if file.parent() != Some(&answers.folder)
                || Answers::taken_by(&file).is_none()
            {
                continue;
            }
            let answer = Answers::read::<Answer>(&file).map_err(Refusal::of)?;
            if let (Some(answer), Some(seen)) = (answer, &seen) {
                seen.marked(answer.marks()).map_err(Refusal::of)?;
            }
            fs::remove_file(&file).if_there().map_err(Refusal::of)?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

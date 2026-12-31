//! The answers of `co code` on their way into a conversation. The command keeps its answer here and prints one line; the hook
//! behind the call puts the answer behind what the call printed, so that no pipe of the call cuts it. A subagent has the
//! variables and the processes of its session, so the command tells its call by the line that its shell runs, and the hook, which
//! hears that line too, says whose call it was.

use std::{
    fs,
    io,
    os::unix::process::parent_id,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Home,
    HookRoom,
    IfThere as _,
    Pid,
};
use co_review::kept::mark;
use co_sys::OwnFolder as _;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};
use shlex::Shlex;

use crate::cmd::hook::{
    call::ToolCall,
    long::Roomy,
    post::{
        Conversation,
        GAP,
        Kept,
        PostInput,
    },
    seen::Seen,
};

/// The folder in the home's cache of one folder per Claude conversation: the answers that wait for a hook. The hook makes it, so
/// where it is missing no hook takes an answer.
const ANSWERS: &str = "co/answers";
/// The file in it of the lines that went on in the background.
const AWAITED: &str = "awaited.jsonl";
/// What the name of an answer ends with.
const FILE: &str = "json";
/// What stands before the line in the text that Claude Code gives its shell.
const BEFORE: &str = " && eval ";
/// What stands behind it there.
const BEHIND: &str = "pwd -P";
/// How much earlier than its call an answer may seem to be, as its hook reckons the call's begin.
const EARLIER: Duration = Duration::from_secs(2);
/// How long an answer stays that nobody took, as that of a call which was cut off.
const STAYS: Duration = Duration::from_secs(24 * 60 * 60);
/// The characters of a hook's text that stay free for the line which says that an answer waits.
const RESERVE: usize = 300;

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

    /// That of the shell which started this process; none where that is no shell of Claude Code's, such as one that runs a script.
    fn above() -> Option<Line> {
        let shell = Pid(i32::try_from(parent_id()).ok()?).read()?;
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

/// Who reads the results of a call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Thread {
    /// The conversation itself.
    Main,
    /// The subagent with this id.
    Sub(String),
}

/// Whom an answer waits for.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Whose {
    /// Whoever ran this line.
    Ran(Line),
    /// One whose call had no room for it.
    Owed(Thread),
}

/// An answer that waits.
#[derive(Debug, Serialize, Deserialize)]
struct Answer {
    whose: Whose,
    /// The marks of what its reader has with it.
    marks: Vec<String>,
    text: String,
}

/// A line that went on in the background, and who reads its answers.
#[derive(Debug, Serialize, Deserialize)]
struct Awaited {
    line: Line,
    by: Thread,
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

    /// The line behind which a hook takes what this process answers; none where nothing says that one does.
    pub(crate) fn line(&self) -> Option<Line> {
        self.folder.is_dir().then(Line::above).flatten()
    }

    /// Keeps `text`, the answer to the `line` at `now`, with the `marks` of what its reader has then.
    pub(crate) fn keep(
        &self,
        line: Line,
        (text, marks): (&str, Vec<String>),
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
            whose: Whose::Ran(line),
            marks,
            text: text.trim_matches('\n').to_owned(),
        };
        Answers::write(&self.folder.join(name), &answer)
    }

    /// All files there, that of a hook which was cut off as it took one too.
    fn files(&self) -> io::Result<Vec<PathBuf>> {
        let listed = fs::read_dir(&self.folder).if_there()?;
        let paths = listed.into_iter().flatten().map(|one| Ok(one?.path()));
        paths.collect()
    }

    /// The files of those that wait, the oldest first.
    fn waiting(&self) -> io::Result<Vec<PathBuf>> {
        let mut paths = self.files()?;
        paths.retain(|path| path.extension().is_some_and(|end| end == FILE));
        paths.sort();
        Ok(paths)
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

    /// Those of the lines that went on in the background whose answers `thread` reads.
    fn awaited(&self, thread: &Thread) -> io::Result<Vec<Line>> {
        let text = fs::read_to_string(self.folder.join(AWAITED)).if_there()?;
        let text = text.unwrap_or_default();
        let lines = text
            .lines()
            .filter_map(|line| serde_json::from_str::<Awaited>(line).ok());
        let own = lines.filter(|awaited| awaited.by == *thread);
        Ok(own.map(|awaited| awaited.line).collect())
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
    /// Whether the line goes on in the background.
    goes_on: bool,
}

impl Taker {
    /// That of the hook's `input` at `now`, whose tool call is `call`; none for a mod's call, which no model reads.
    pub(crate) fn of(
        (input, call): (&PostInput, Option<&ToolCall>),
        home: &Home,
        now: Timestamp,
    ) -> Option<Taker> {
        let (conversation, thread) = input.reader()?;
        let line = call.and_then(|call| call.tool_input.command.as_deref());
        let answered = call.and_then(|call| call.tool_response.as_ref());
        Some(Taker {
            answers: Answers::of(home, &conversation),
            seen: (thread == Thread::Main).then(|| Seen::of(home, &conversation)),
            thread,
            line: line.map(Line::of),
            began: input.began(now),
            goes_on: answered.is_some_and(|answer| answer.background_task_id.is_some()),
        })
    }

    /// Puts each answer that waits for its reader behind the output, where `roomy` holds one, else beside the call, in their
    /// order and as far as there is room. The others come with a later call, and nobody reads one behind a call whose turn `is_over`.
    pub(crate) fn takes(
        &self,
        is_over: bool,
        (added, roomy): (&mut Vec<String>, &mut Option<Roomy>),
    ) {
        let mut beside = HookRoom::hook().less(RESERVE);
        for part in added.iter() {
            beside.take(&format!("{part}{GAP}"));
        }
        let mut texts = Vec::new();
        let put = |answer: &str| {
            let text = format!("The answer of `co code`:\n{answer}");
            match roomy {
                _ if is_over => false,
                Some(roomy) => roomy.take(text),
                None => {
                    let fits = beside.take(&format!("{text}{GAP}"));
                    texts.extend(fits.then_some(text));
                    fits
                }
            }
        };
        let left = self.taken(put).unwrap_or_else(|error| {
            tracing::warn!(%error, "co hook: an answer of co code stays where it waits");
            0
        });
        added.extend(texts);
        if left > 0 {
            added.push(format!(
                "Answers of `co code` without room beside this call: {left}. They come whole behind your next command that goes \
                 through and prints little."
            ));
        }
    }

    /// Takes those that `put` has room for. How many it had none for that waited for this call.
    fn taken(&self, mut put: impl FnMut(&str) -> bool) -> io::Result<usize> {
        let Answers { folder } = &self.answers;
        if !folder.is_dir() {
            folder.make_own()?;
            return Ok(0);
        }
        if let (true, Some(line)) = (self.goes_on, &self.line) {
            Kept(&folder.join(AWAITED)).append(&Awaited {
                line: line.clone(),
                by: self.thread.clone(),
            })?;
        }
        let waiting = self.answers.waiting()?;
        if waiting.is_empty() {
            return Ok(0);
        }
        let awaited = self.answers.awaited(&self.thread)?;
        let (mut left, mut is_full) = (0, false);
        for path in waiting {
            // One that does not read keeps none of the others back.
            let claimed = self.claimed(&path, &awaited).unwrap_or_else(|error| {
                tracing::warn!(path = %path.display(), %error, "co hook: an answer of co code does not read");
                None
            });
            let Some(answer) = claimed else {
                continue;
            };
            is_full = is_full || !put(&answer.text);
            if !is_full {
                self.reads(answer.marks);
                continue;
            }
            left += usize::from(matches!(answer.whose, Whose::Ran(_)));
            let owed = Answer {
                whose: Whose::Owed(self.thread.clone()),
                ..answer
            };
            Answers::write(&path, &owed)?;
        }
        Ok(left)
    }

    /// The answer in `path`, which no other hook finds there any more; none where it waits for somebody else.
    fn claimed(&self, path: &Path, awaited: &[Line]) -> io::Result<Option<Answer>> {
        let is_own = |answer: &Answer| self.is_for(answer, Answers::since(path), awaited);
        if !Answers::read(path)?.as_ref().is_some_and(is_own) {
            return Ok(None);
        }
        // Of the hooks that run at once one alone can rename it.
        let claimed = path.with_extension(format!("taken-{}", Pid::own().0));
        if fs::rename(path, &claimed).if_there()?.is_none() {
            return Ok(None);
        }
        let answer: Option<Answer> = Answers::read(&claimed)?;
        // Since it was read, another hook may have taken it and put it back for its own reader.
        if !answer.as_ref().is_some_and(is_own) {
            fs::rename(&claimed, path)?;
            return Ok(None);
        }
        fs::remove_file(&claimed)?;
        Ok(answer)
    }

    /// Whether `answer`, kept `since` then, waits for this reader.
    fn is_for(
        &self,
        answer: &Answer,
        since: Option<Timestamp>,
        awaited: &[Line],
    ) -> bool {
        match &answer.whose {
            Whose::Owed(thread) => *thread == self.thread,
            Whose::Ran(line) if awaited.contains(line) => true,
            // One from before is of a call with the same line that was cut off.
            Whose::Ran(line) => {
                self.line.as_ref() == Some(line)
                    && self
                        .began
                        .zip(since)
                        .is_none_or(|(began, since)| since + EARLIER >= began)
            }
        }
    }

    /// Notes that the conversation has what `marks` stand for.
    fn reads(&self, marks: Vec<String>) {
        if let Some(Err(error)) = self.seen.as_ref().map(|seen| seen.marked(marks)) {
            tracing::warn!(%error, "co hook: an answer is not noted as read, so it is told again");
        }
    }
}

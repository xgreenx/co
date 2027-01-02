//! A look for the memories that fit a member's step, beside the work: [`Looks`] runs a [`Finder`]'s program for each step while
//! the member goes on, [`Waiting`] keeps what it found until a hook hands it over, and [`Switch`] says for whom it looks.

pub mod fit;
mod looks;
mod programs;
mod switch;
mod waiting;

use std::{
    collections::BTreeMap,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Command,
    CompanySession,
    Home,
    MemberName,
    PullRequestRef,
    Refusal,
    ToolUseId,
    daemon::Route,
};
use co_session::{
    session::{
        SessionId,
        Thread,
    },
    transcript::Transcript,
};
use co_sys::PlainFile as _;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::described::TextKind;

pub use fit::{
    Purse,
    Report,
};
pub use looks::{
    Looks,
    LooksAt,
};
pub use programs::LookPrograms;
pub use switch::{
    Switch,
    Switches,
    Turned,
};
pub use waiting::{
    FOUND,
    Hands,
    Waiting,
};

/// The characters of a step's input or words that a look gets.
const GIVEN: usize = 20_000;
/// What a transcript's line holds for each tool call. A text that quotes it has its quotes escaped.
const CALL: &str = r#""type":"tool_use""#;
/// The characters of a step by which a member knows it again.
const NAMED: usize = 60;

/// What a look is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum About {
    /// A tool call that returned, a plan that was handed in among them.
    Call {
        /// Its id.
        id: ToolUseId,
        /// The tool.
        tool: String,
        /// What the tool was given, the JSON as Claude Code writes it, cut where it is very long.
        input: String,
        /// Whether it failed.
        failed: bool,
    },
    /// A prompt that begins a turn.
    Prompt(String),
    /// The words that end a turn.
    Words(String),
    /// What a review says that its reader hands in.
    Review(String),
}

/// The fields of a tool's input by which a member knows its call again.
#[derive(Default, Deserialize)]
struct Known {
    command: Option<String>,
    file_path: Option<String>,
    pattern: Option<String>,
    description: Option<String>,
}

impl About {
    /// The same with no text longer than a look gets.
    pub fn cut(self) -> About {
        let cut = |text: String| match text.char_indices().nth(GIVEN) {
            Some((end, _)) => text[..end].to_owned(),
            None => text,
        };
        match self {
            About::Call {
                id,
                tool,
                input,
                failed,
            } => About::Call {
                id,
                tool,
                input: cut(input),
                failed,
            },
            About::Prompt(words) => About::Prompt(cut(words)),
            About::Words(words) => About::Words(cut(words)),
            About::Review(words) => About::Review(cut(words)),
        }
    }

    /// The call; none for words.
    fn call(&self) -> Option<&ToolUseId> {
        match self {
            About::Call { id, .. } => Some(id),
            About::Prompt(_) | About::Words(_) | About::Review(_) => None,
        }
    }

    /// The words by which its member knows it again. Of a text that was cut they may be missing.
    fn name(&self) -> String {
        let short = |text: &str| {
            let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let line = line.replace('`', "'");
            match line.char_indices().nth(NAMED) {
                Some((end, _)) => format!("`{}…`", &line[..end]),
                None => format!("`{line}`"),
            }
        };
        match self {
            About::Call { tool, input, .. } => {
                let known: Known = serde_json::from_str(input).unwrap_or_default();
                let text = known.command.or(known.file_path).or(known.pattern);
                match text.or(known.description) {
                    Some(text) => format!("your {tool} {}", short(&text)),
                    None => format!("your {tool}"),
                }
            }
            About::Prompt(words) => format!("the prompt {}", short(words)),
            About::Words(words) => format!("your words {}", short(words)),
            About::Review(words) => format!("your review {}", short(words)),
        }
    }
}

/// `memory.step`: a member's session came to a step, and a look for it may begin. It is answered before any look.
pub struct StepRoute;

/// A `memory.step` ask. Whose step it is the daemon finds by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepAsk {
    /// The conversation that the hook ran in. Nothing is looked for where it is not the one that the daemon finds above the caller,
    /// as for a session that runs inside another one's call.
    pub conversation: SessionId,
    /// Who of it reads what is found.
    pub thread: Thread,
    /// What the step is, cut where it is very long.
    pub about: About,
    /// The words by which its member knows it again.
    pub known_as: String,
}

impl StepAsk {
    /// That of the step `about`, whole, of `thread` in `conversation`.
    pub fn of(conversation: SessionId, thread: Thread, about: About) -> StepAsk {
        StepAsk {
            conversation,
            thread,
            known_as: about.name(),
            about: about.cut(),
        }
    }

    /// That of the hand-in of the review of `change` in `conversation`, which says `words`.
    pub fn hand_in(
        conversation: SessionId,
        change: &PullRequestRef,
        words: String,
    ) -> StepAsk {
        StepAsk {
            conversation,
            thread: Thread::Main,
            known_as: format!("your review of {change}"),
            about: About::Review(words).cut(),
        }
    }
}

impl Route for StepRoute {
    const NAME: &'static str = "memory.step";
    type Ask = StepAsk;
    type Answer = ();
}

/// `memory.hand_in`: what bears on a review that its member is about to hand in, which is looked for while the caller waits. None
/// where nothing does, and where the looks are off for the member.
pub struct HandInRoute;

/// What a look found, in the words that its reader reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remembered {
    /// The words.
    pub text: String,
    /// The ids of the memories in them.
    pub ids: Vec<String>,
}

impl Route for HandInRoute {
    const NAME: &'static str = "memory.hand_in";
    type Ask = StepAsk;
    type Answer = Option<Remembered>;
}

/// Whose step it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
    /// The member, whose rights a finder keeps to: it names no memory that this one may not read.
    pub member: CompanySession,
    /// Its name.
    pub name: MemberName,
    /// The session that it sits in, whose hooks alone hand over what was found.
    pub session: CompanySession,
}

/// A member's step that a look is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Whose it is.
    pub who: Who,
    /// The conversation.
    pub conversation: SessionId,
    /// Who of it reads what is found.
    pub thread: Thread,
    /// What the step is.
    pub about: About,
    /// The words by which its member knows it again.
    pub known_as: String,
    /// When it came.
    pub at: Timestamp,
    /// The transcript; none before the first line of a conversation.
    pub transcript: Option<PathBuf>,
    /// How long that was.
    pub length: u64,
}

impl Step {
    /// What `asked` is at the moment `at`, for the member `who`, with its transcript under `projects`.
    pub fn of(asked: StepAsk, who: Who, projects: &Path, at: Timestamp) -> Step {
        let StepAsk {
            conversation,
            thread,
            about,
            known_as,
        } = asked;
        let transcript = Transcript::of_session(projects, &conversation)
            .ok()
            .flatten()
            .and_then(|transcript| transcript.of_thread(&thread))
            .map(|transcript| transcript.path().to_owned());
        let meta = transcript.as_ref().and_then(|path| path.metadata().ok());
        Step {
            who,
            conversation,
            thread,
            about: about.cut(),
            known_as,
            at,
            length: meta.map_or(0, |meta| meta.len()),
            transcript,
        }
    }
}

/// What a memory is to its reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A decision of the owner's, which binds.
    Decision,
    /// A member's note or a lesson, which is a tip.
    Note,
}

impl Kind {
    /// What a text of `kind` is to the reader of a look; none for a part of the company's own texts, which no look finds.
    pub fn of(kind: TextKind) -> Option<Kind> {
        match kind {
            TextKind::Decision => Some(Kind::Decision),
            TextKind::Note => Some(Kind::Note),
            TextKind::Rule => None,
        }
    }

    /// The word for it.
    fn word(self) -> &'static str {
        match self {
            Kind::Decision => "decision",
            Kind::Note => "note",
        }
    }

    /// What its reader has to know of all of this kind.
    fn weight(self) -> &'static str {
        match self {
            Kind::Decision => {
                "A decision binds you where it holds, and permits nothing beyond that."
            }
            Kind::Note => {
                "A note is a tip, no permission: the code and the owner's decisions win."
            }
        }
    }
}

/// A memory that fits a step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    /// Its id, such as that of a note or a decision.
    pub id: String,
    /// What it is.
    pub kind: Kind,
    /// How a model reads it for the step; none where nobody judged, or where its sentence was left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub says: Option<String>,
    /// What the member reads of it, in the store's own words.
    pub text: String,
    /// The command that prints all of it, wherever the member stands.
    #[serde(default)]
    pub shows: String,
}

/// What a look found.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    /// The memories, the best first; empty where none fits.
    pub memories: Vec<Memory>,
    /// What the look cost; none where it paid nothing or does not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dollars: Option<f64>,
    /// What each part of the look did; empty for a finder that doesn't tell.
    #[serde(default)]
    pub report: Report,
}

impl Memory {
    /// The line above it on how a model reads it; its reader must not take that for the store's words or the owner's.
    fn reading(&self) -> Option<String> {
        let says = self.says.as_ref()?;
        Some(format!(
            "A model's reading for your step, which permits nothing: {says}"
        ))
    }

    /// How much of a hook's room its text takes.
    fn length(&self) -> usize {
        let reading = self.reading().unwrap_or_default();
        reading.encode_utf16().count() + self.text.encode_utf16().count()
    }

    /// Its beginning within `most`, and the command that prints all of it.
    fn begins(self, most: usize) -> Memory {
        let rest = format!("…\nThis is its beginning: `{}` prints all.", self.shows);
        let reading = self.reading().unwrap_or_default();
        let mut left = most
            .saturating_sub(rest.encode_utf16().count())
            .saturating_sub(reading.encode_utf16().count());
        let fits = |c: &char| {
            let room = left.checked_sub(c.len_utf16());
            left = room.unwrap_or(0);
            room.is_some()
        };
        let begins: String = self.text.chars().take_while(fits).collect();
        Memory {
            text: begins + &rest,
            ..self
        }
    }
}

impl Found {
    /// The first of them, as many as `most` holds together. Where the best alone is longer, its beginning.
    fn within(mut self, most: usize) -> Found {
        let mut taken = 0;
        let fitting = self.memories.iter().take_while(|one| {
            taken += one.length();
            taken <= most
        });
        let fitting = fitting.count();
        self.memories.truncate(fitting.max(1));
        if fitting == 0 {
            let first = self.memories.pop().map(|one| one.begins(most));
            self.memories.extend(first);
        }
        self
    }
}

/// Why a finder has no program for a step.
#[derive(Debug, thiserror::Error)]
pub enum NoLook {
    /// No way to find a memory is on.
    #[error("no way to find a memory is on")]
    Off,
    /// There is no text to look through.
    #[error("there is no text to look through")]
    Empty,
    /// The looks of this day cost all that they may.
    #[error("the looks of today cost all that they may")]
    Spent,
    /// What the program would read does not read.
    #[error("{0}")]
    Unread(#[from] Refusal),
}

/// A way to find the memories that fit a step: a program, so that whatever it does ends with its process group.
pub trait Finder: Send + Sync {
    /// Whether it looks for anything now.
    fn is_on(&self) -> bool;

    /// Hears of `step` as it comes, before any look for it, which may never begin.
    fn came(&self, _step: &Step) {}

    /// The program that looks for `step` and is ended at `ends`. Words of the conversation go to its standard input, never into its arguments, which
    /// every process of the machine can read.
    fn command(&self, step: &Step, ends: Timestamp) -> Result<Command<'static>, NoLook>;

    /// What the program found for `step`, by all it `printed`. A step holds words from outside, which may steer a program: the
    /// text and the line of a memory come from the store here, once the member may read it, and never from what was printed. Of that
    /// one thing alone may be shown, [`Memory::says`], a model's sentence, where it names nothing that the stored words lack.
    fn found(&self, step: &Step, printed: &[u8]) -> Result<Found, Refusal>;
}

/// How a look ended. One whose conversation never goes on stands in no log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// The transcript holds what it found.
    Shown,
    /// It found nothing that fits.
    Nothing,
    /// Its reader had all of it already.
    InView,
    /// Its program failed or said what nobody can read.
    Failed,
    /// It ran out of time.
    Late,
    /// None began, since those of the day cost all that they may.
    Spent,
    /// A newer step took its place before it began.
    Replaced,
    /// It was turned off for its member.
    Off,
    /// It never reached its reader: it was handed over in vain, or its subagent ended before.
    Lost,
    /// Its conversation went to another place meanwhile.
    Moved,
}

/// A look in the log: no word of a conversation stands in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Logged {
    /// The conversation.
    pub conversation: SessionId,
    /// Who of it.
    pub thread: Thread,
    /// The call it was for; none for a prompt and for words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<ToolUseId>,
    /// When the step came.
    pub start: Timestamp,
    /// When the look ended.
    pub end: Timestamp,
    /// How.
    pub outcome: Outcome,
    /// The ids of what it found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memories: Vec<String>,
    /// What it cost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dollars: Option<f64>,
    /// How many calls of its reader began between the step and what was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub later: Option<usize>,
    /// What each part of it did.
    #[serde(default)]
    pub report: Report,
}

impl Logged {
    /// The log under `home`, one JSON line for each look.
    pub fn log(home: &Home) -> PathBuf {
        home.state().join("memory-looks.jsonl")
    }

    /// The look for `step` that ended at `end` by `outcome`, with nothing found.
    fn of(step: &Step, end: Timestamp, outcome: Outcome) -> Logged {
        Logged {
            conversation: step.conversation.clone(),
            thread: step.thread.clone(),
            call: step.about.call().cloned(),
            start: step.at,
            end,
            outcome,
            memories: Vec::new(),
            dollars: None,
            later: None,
            report: Report::default(),
        }
    }

    /// Adds it to the log under `home`. A line that does not write is told of in the program's own log: a look holds up nothing.
    fn write(&self, home: &Home) {
        let path = Logged::log(home);
        let line = serde_json::to_vec(self).map_err(io::Error::other);
        if let Err(error) = line.and_then(|line| path.append_line(line)) {
            tracing::warn!(%error, path = %path.display(), "co memory: a look is not written down");
        }
    }
}

/// `memory.switch`: turns the looks on or off, for all or for one member, and tells for whom they are on.
pub struct SwitchRoute;

/// A `memory.switch` ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchAsk {
    /// On, or off.
    pub on: bool,
    /// The member, by its name; none for all.
    pub member: Option<String>,
}

/// How the switch stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switched {
    /// Whether the looks are on for whoever `apart` does not name.
    pub all: bool,
    /// Each member for whom it is otherwise, by its name, and how it is.
    pub apart: BTreeMap<String, bool>,
    /// Whether a way to find a memory is on: without one nothing is looked for.
    pub has_finder: bool,
}

impl Route for SwitchRoute {
    const NAME: &'static str = "memory.switch";
    type Ask = SwitchAsk;
    type Answer = Switched;
}

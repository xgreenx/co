//! A look for the memories that fit a member's step, beside the work: [`Looks`] runs a [`Finder`]'s program for each step while
//! the member goes on, [`Waiting`] keeps what it found until a hook hands it over, and [`Switch`] says for whom it looks.

mod looks;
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

pub use looks::{
    Looks,
    LooksAt,
};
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
    },
    /// A prompt that begins a turn.
    Prompt(String),
    /// The words that end a turn.
    Words(String),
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
            About::Call { id, tool, input } => About::Call {
                id,
                tool,
                input: cut(input),
            },
            About::Prompt(words) => About::Prompt(cut(words)),
            About::Words(words) => About::Words(cut(words)),
        }
    }

    /// The call; none for words.
    fn call(&self) -> Option<&ToolUseId> {
        match self {
            About::Call { id, .. } => Some(id),
            About::Prompt(_) | About::Words(_) => None,
        }
    }

    /// The words by which its member knows it again.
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
        }
    }
}

/// `memory.step`: a member's session came to a step, and a look for it may begin. It is answered before any look.
pub struct StepRoute;

/// A `memory.step` ask. Whose step it is the daemon finds by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepAsk {
    /// Who reads what is found.
    pub thread: Thread,
    /// What the step is.
    pub about: About,
}

impl Route for StepRoute {
    const NAME: &'static str = "memory.step";
    type Ask = StepAsk;
    type Answer = ();
}

/// A member's step that a look is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The member, whose rights a finder keeps to: it names no memory that this one may not read.
    pub member: CompanySession,
    /// Its name.
    pub name: MemberName,
    /// The conversation.
    pub conversation: SessionId,
    /// Who of it reads what is found.
    pub thread: Thread,
    /// What the step is.
    pub about: About,
    /// When it came.
    pub at: Timestamp,
    /// The transcript; none before the first line of a conversation.
    pub transcript: Option<PathBuf>,
    /// How long that was.
    pub length: u64,
}

impl Step {
    /// What `asked` is at the moment `at`, for the member `who` in `conversation`, whose transcript lies under `projects`.
    pub fn of(
        asked: StepAsk,
        who: (CompanySession, MemberName),
        (conversation, projects): (SessionId, &Path),
        at: Timestamp,
    ) -> Step {
        let StepAsk { thread, about } = asked;
        let (member, name) = who;
        let transcript = Transcript::of_session(projects, &conversation)
            .ok()
            .flatten()
            .and_then(|transcript| transcript.of_thread(&thread))
            .map(|transcript| transcript.path().to_owned());
        let meta = transcript.as_ref().and_then(|path| path.metadata().ok());
        Step {
            member,
            name,
            conversation,
            thread,
            about: about.cut(),
            at,
            length: meta.map_or(0, |meta| meta.len()),
            transcript,
        }
    }
}

/// A memory that fits a step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    /// Its id, such as that of a note or a decision.
    pub id: String,
    /// What the member reads of it.
    pub text: String,
}

/// What a look found.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    /// The memories, the best first; empty where none fits.
    pub memories: Vec<Memory>,
    /// What the look cost; none where it paid nothing or does not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dollars: Option<f64>,
}

/// A way to find the memories that fit a step: a program, so that whatever it does ends with its process group.
pub trait Finder: Send + Sync {
    /// The program that looks for `step`. Words of the conversation go to its standard input, never into its arguments, which
    /// every process of the machine can read. How long it may run is not its to say.
    fn command(&self, step: &Step) -> Command<'static>;

    /// What the program found, by all it `printed`.
    fn found(&self, printed: &[u8]) -> Result<Found, Refusal>;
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
    /// A newer step took its place before it began.
    Replaced,
    /// It was turned off for its member.
    Off,
    /// It was handed over and never reached the conversation.
    Lost,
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
    /// Whether this version of the daemon has a finder: without one nothing is looked for.
    pub has_finder: bool,
}

impl Route for SwitchRoute {
    const NAME: &'static str = "memory.switch";
    type Ask = SwitchAsk;
    type Answer = Switched;
}

//! A small agent: one headless claude for a narrow job a member hands it, such as searching repos, reading and
//! summarising, or researching a question on the web. It starts with a short system prompt and only the tools the job
//! needs. It loads no settings, hooks, CLAUDE.md, auto-memory, skills or MCP servers, and signs in as a wake does.

use std::{
    fmt,
    io::{
        self,
        Seek as _,
        Write as _,
    },
    os::fd::{
        AsFd as _,
        AsRawFd as _,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
    str::FromStr,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    Home,
    RunError,
    company::{
        JUDGE_MODEL,
        READ_MODEL,
        SEARCH_MODEL,
        WAKE_MODEL,
    },
};
use co_usage::{
    Fault,
    Headless,
    HeadlessEnd,
    JobSpend,
    Prompt,
    SignedIn as _,
    Tokens,
};
use jiff::Timestamp;
use serde_json::value::RawValue;
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

use crate::wake::KEPT;

/// The tools a job reads its folders with: claude lets them read inside the folders and refuses them outside.
pub(crate) const READ: [&str; 3] = ["Read", "Grep", "Glob"];
/// The tool a web job gets instead of [`READ`], so a page it finds cannot steer it to read a file and send it out. It
/// is allowed outright: claude asks before each search, and `-p` has no one to ask.
const WEB: [&str; 1] = ["WebSearch"];
/// What keeps a model from thinking before it answers.
const AT_ONCE: [(&str, &str); 2] = [
    ("MAX_THINKING_TOKENS", "0"),
    ("CLAUDE_CODE_DISABLE_ADAPTIVE_THINKING", "1"),
];
/// The model a job runs on, by what the job is: `models` under `[claude]` says which it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Model {
    /// Reading, summarising and research.
    #[default]
    Read,
    /// A plain search.
    Search,
    /// The judge of a reply; no caller of `co agent` picks it.
    Judge,
    /// The model of a member that co wakes, for a job in a member's role; no caller of `co agent` picks it.
    Member,
    /// The one with this id, which another setting names; no caller of `co agent` picks it.
    Named(&'static str),
}

impl Model {
    /// Its id in a model call, as `models` under `[claude]` sets it.
    pub fn id(self) -> &'static str {
        match self {
            Model::Read => &READ_MODEL,
            Model::Search => &SEARCH_MODEL,
            Model::Judge => &JUDGE_MODEL,
            Model::Member => &WAKE_MODEL,
            Model::Named(id) => id,
        }
    }

    /// The answer claude prints when `runner` runs `command`, which starts it on this model.
    pub(crate) fn answer(
        self,
        runner: &dyn CommandRunner,
        command: &Command<'_>,
    ) -> Result<Answer, AgentError> {
        let done = runner.run(command)?;
        let Ok(ending) =
            serde_json::from_slice::<HeadlessEnd<Box<RawValue>>>(&done.stdout)
        else {
            return Err(AgentError::Unanswered {
                code: done.code,
                said: done.said(),
            });
        };
        let spent = Spent {
            model: self,
            tokens: ending.spent(),
            searches: ending.searches(),
        };
        let fault = ending.fault();
        let structured = ending.structured_output;
        let structured = structured.map(|answer| answer.get().to_owned());
        match (ending.is_error, structured.or(ending.result)) {
            (false, Some(text)) => Ok(Answer { text, spent }),
            (_, result) => Err(AgentError::Failed {
                said: match (result, ending.errors.is_empty()) {
                    (Some(result), _) => result,
                    (None, false) => ending.errors.join("; "),
                    (None, true) => "an error with no result".to_owned(),
                },
                fault,
                spent: Box::new(spent),
            }),
        }
    }
}

impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Model::Read => "read",
            Model::Search => "search",
            Model::Judge => "judge",
            Model::Member => "member",
            Model::Named(id) => id,
        })
    }
}

/// A word that names no model of `co agent`.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("no model {0}: read or search")]
pub struct UnknownModel(String);

impl FromStr for Model {
    type Err = UnknownModel;

    fn from_str(name: &str) -> Result<Model, UnknownModel> {
        match name {
            // The second word of each is the one that callers of an earlier version pass.
            "read" | "sonnet" => Ok(Model::Read),
            "search" | "haiku" => Ok(Model::Search),
            _ => Err(UnknownModel(name.to_owned())),
        }
    }
}

/// The folders a job reads, each resolved: it runs in the first, and the others are added to what it may read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders(Vec<PathBuf>);

impl Folders {
    /// `dirs`, each resolved. A folder that does not exist is refused, and so is the home folder, a folder that holds
    /// it, or one inside a hidden folder of it, where sign-ins and keys live.
    pub fn of(dirs: &[PathBuf], home: &Home) -> Result<Folders, AgentError> {
        let home = home
            .path()
            .canonicalize()
            .unwrap_or_else(|_| home.path().to_owned());
        dirs.iter()
            .map(|dir| {
                let resolved = dir.canonicalize().map_err(|source| AgentError::Folder {
                    dir: dir.clone(),
                    source,
                })?;
                let hidden = resolved
                    .strip_prefix(&home)
                    .ok()
                    .and_then(|below| below.components().next());
                let hidden =
                    matches!(hidden, Some(Component::Normal(name)) if name.as_encoded_bytes().starts_with(b"."));
                match home.starts_with(&resolved) || hidden {
                    true => Err(AgentError::Private(resolved)),
                    false => Ok(resolved),
                }
            })
            .collect::<Result<_, _>>()
            .map(Folders)
    }

    /// The one that a job runs in; none where it names no folder.
    pub(crate) fn first(&self) -> Option<&Path> {
        self.0.first().map(PathBuf::as_path)
    }
}

/// What a job has beside its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tools {
    /// Those that read its folders.
    Folders,
    /// The web.
    Web,
    /// None.
    None,
}

impl Tools {
    /// Their names, as claude takes them.
    fn names(self) -> String {
        match self {
            Tools::Folders => READ.join(","),
            Tools::Web => WEB.join(","),
            Tools::None => String::new(),
        }
    }
}

/// One job for the agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    text: String,
    model: Model,
    tools: Tools,
    folders: Folders,
    system: System,
    within: Duration,
    most: Option<Cents>,
    /// The flags of its thinking and of its answer's form.
    flags: Vec<String>,
    /// Whether it answers without thinking first.
    at_once: bool,
}

/// A job's whole system prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
enum System {
    /// Words that stand on claude's command line.
    Words(String),
    /// Words that claude reads from a file without a name.
    Unnamed(String),
}

/// An amount in hundredths of a US dollar, at list price.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cents(pub u32);

impl fmt::Display for Cents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:02}", self.0 / 100, self.0 % 100)
    }
}

/// What the agent answered, and what it spent.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The answer's text.
    pub text: String,
    /// The tokens it spent.
    pub spent: Spent,
}

/// What a job spent over every model's requests, a web search's included, at the list price claude counts with its
/// search fee.
#[derive(Clone, Debug, PartialEq)]
pub struct Spent {
    /// The model it ran on.
    pub model: Model,
    /// Its tokens, and their cost.
    pub tokens: Tokens,
    /// Its web searches.
    pub searches: u64,
}

impl Spent {
    /// What it cost, in whole cents and never less than it was.
    pub fn cents(&self) -> Cents {
        Cents((self.tokens.usd * 100.0).ceil() as u32)
    }

    /// The line that records it, for a job that ended at `at`.
    pub fn job(&self, at: Timestamp) -> JobSpend {
        JobSpend {
            at,
            model: self.model.id().to_owned(),
            tokens: self.tokens.clone(),
            searches: self.searches,
        }
    }
}

impl fmt::Display for Spent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Tokens {
            input,
            cache_write,
            cache_read,
            output,
            usd,
            ..
        } = self.tokens;
        write!(
            f,
            "{}: {input} input, {cache_write} cache write, {cache_read} cache read, {output} output tokens, {} web \
             searches, ${usd:.4} at list price",
            self.model.id(),
            self.searches
        )
    }
}

/// Why a job has no answer.
#[derive(Debug, Error)]
pub enum AgentError {
    /// The job's text is empty.
    #[error("the job is empty")]
    Empty,
    /// A folder the job names does not resolve.
    #[error("the folder {}: {source}", dir.display())]
    Folder {
        /// The folder as named.
        dir: PathBuf,
        /// Why it does not resolve.
        source: io::Error,
    },
    /// A folder the job names is the home folder, holds it, or lies inside a hidden folder of it.
    #[error("the folder {} is the home folder, holds it, or lies inside its hidden folders, where sign-ins and keys live", .0.display())]
    Private(PathBuf),
    /// The file of its system prompt was not written.
    #[error("the file of the system prompt: {0}")]
    Unwritten(#[source] io::Error),
    /// claude did not run to its end.
    #[error("claude: {0}")]
    Run(#[from] RunError),
    /// claude printed no result.
    #[error("claude exited {code:?} with no result: {said}")]
    Unanswered {
        /// Its exit code; none when a signal ended it.
        code: Option<i32>,
        /// What it wrote to standard error.
        said: String,
    },
    /// claude's result is an error.
    #[error("claude: {said}")]
    Failed {
        /// What it says.
        said: String,
        /// What kept it from an answer.
        fault: Fault,
        /// What the job spent until then.
        spent: Box<Spent>,
    },
}

impl AgentError {
    /// What the job spent before it failed; none where claude printed no result.
    pub fn spent(&self) -> Option<&Spent> {
        match self {
            AgentError::Failed { spent, .. } => Some(spent),
            AgentError::Empty
            | AgentError::Folder { .. }
            | AgentError::Private(_)
            | AgentError::Unwritten(_)
            | AgentError::Run(_)
            | AgentError::Unanswered { .. } => None,
        }
    }

    /// What a job that ended so counts as, which might spend `most`: what it told, or all of that where its time was over
    /// before it told.
    pub fn cents(&self, most: Cents) -> Cents {
        match self {
            AgentError::Run(RunError::Timeout { .. }) => most,
            error => error.spent().map_or(Cents(0), Spent::cents),
        }
    }
}

impl Job {
    /// How long a job may run before it is ended, where its caller sets no other time.
    pub const WITHIN: Duration = Duration::from_secs(20 * 60);
    /// The agent's whole system prompt, where its caller sets no other.
    pub const SYSTEM: &str = "You do one job for a member of an engineering company and answer it in one reply. \
Read and search before you answer, and never guess a fact you can read. Name each fact's source as file:line or URL. \
Answer in short plain sentences, with no preamble and no account of your steps. When the tools you have cannot \
answer the job, say what is missing.";

    /// The job `text` on `model`, given the web or `folders` to read; an empty text is refused.
    pub fn of(
        text: String,
        model: Model,
        web: bool,
        folders: Folders,
    ) -> Result<Job, AgentError> {
        if text.trim().is_empty() {
            return Err(AgentError::Empty);
        }
        Ok(Job {
            text,
            model,
            tools: match web {
                true => Tools::Web,
                false => Tools::Folders,
            },
            folders,
            system: System::Words(Job::SYSTEM.to_owned()),
            within: Job::WITHIN,
            most: None,
            flags: Vec::new(),
            at_once: false,
        })
    }

    /// The job `text` on `model`, which has no tool and no folder: it answers from its text alone.
    pub fn of_text(text: String, model: Model) -> Result<Job, AgentError> {
        let job = Job::of(text, model, false, Folders(Vec::new()))?;
        Ok(Job {
            tools: Tools::None,
            ..job
        })
    }

    /// The same job with `system` as its whole system prompt.
    pub fn system(self, system: String) -> Job {
        Job {
            system: System::Words(system),
            ..self
        }
    }

    /// The same job with `system` as its whole system prompt, which no other process can read: neither off a command line nor in
    /// a folder. Each conversation of claude's is of one sign-in, and so is what its cache holds: a later job with the same words
    /// reads them from there, so their digest names the conversation.
    pub fn unnamed_system(mut self, system: String) -> Job {
        let digest = Sha256::digest([self.model.id(), "\0", &system].concat());
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        let conversation = [
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32],
        ];
        self.flags
            .extend(["--session-id".to_owned(), conversation.join("-")]);
        self.system = System::Unnamed(system);
        self
    }

    /// The same job with `effort` of claude's for its thinking.
    pub fn effort(mut self, effort: &str) -> Job {
        self.flags
            .extend(["--effort".to_owned(), effort.to_owned()]);
        self
    }

    /// The same job, answered without thinking first.
    pub fn at_once(self) -> Job {
        Job {
            at_once: true,
            ..self
        }
    }

    /// The same job, answered as a JSON document of this `schema`.
    pub fn schema(mut self, schema: &str) -> Job {
        self.flags
            .extend(["--json-schema".to_owned(), schema.trim().to_owned()]);
        self
    }

    /// The same job, ended after `within`.
    pub fn within(self, within: Duration) -> Job {
        Job { within, ..self }
    }

    /// The same job, which claude ends with an error once it spent `most`.
    pub fn at_most(self, most: Cents) -> Job {
        Job {
            most: Some(most),
            ..self
        }
    }

    /// The answer the agent printed, run by `runner` for the caller whose home is `home` and whose environment is
    /// `parent`.
    pub fn answer(
        &self,
        runner: &dyn CommandRunner,
        home: &Home,
        parent: &Env,
    ) -> Result<Answer, AgentError> {
        let System::Unnamed(words) = &self.system else {
            let argv = self.argv(home, None);
            return self.model.answer(runner, &self.command(argv, parent));
        };
        let mut file = tempfile::tempfile().map_err(AgentError::Unwritten)?;
        file.write_all(words.as_bytes())
            .and_then(|()| file.rewind())
            .map_err(AgentError::Unwritten)?;
        // claude opens the file by the number that it holds it at.
        let path = PathBuf::from(format!("/dev/fd/{}", file.as_raw_fd()));
        let argv = self.argv(home, Some(&path));
        let command = self.command(argv, parent).hold(file.as_fd());
        self.model.answer(runner, &command)
    }

    fn command<'f>(&self, argv: Vec<String>, parent: &Env) -> Command<'f> {
        let mut env = Headless::env(parent, &KEPT).signed_in();
        if self.at_once {
            for (name, value) in AT_ONCE {
                env.0.insert(name.into(), value.into());
            }
        }
        let command = Command::new(argv, self.within)
            .env(env)
            .input(self.text.clone());
        match self.folders.first() {
            Some(dir) => command.cwd(dir),
            None => command,
        }
    }

    /// Its command line, with the file `unnamed` for a system prompt that stands in one.
    fn argv(&self, home: &Home, unnamed: Option<&Path>) -> Vec<String> {
        let tools = self.tools.names();
        let claude = home.claude();
        let session = Headless {
            program: &claude,
            model: self.model.id(),
            prompt: match (&self.system, unnamed) {
                (System::Words(words), _) => words.as_str().into(),
                (System::Unnamed(_), path) => Prompt::File(path.unwrap_or(Path::new(""))),
            },
            tools: &tools,
        };
        let mut argv = session.argv(&["--output-format", "json"]);
        if let Some(most) = self.most {
            argv.extend(["--max-budget-usd".to_owned(), most.to_string()]);
        }
        if self.tools == Tools::Web {
            argv.extend(["--allowedTools".to_owned(), tools]);
        }
        argv.extend(self.flags.iter().cloned());
        for dir in self.folders.0.iter().skip(1) {
            argv.extend(["--add-dir".to_owned(), dir.display().to_string()]);
        }
        argv
    }
}

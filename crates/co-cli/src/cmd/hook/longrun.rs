//! The question after a long run. `co hook post` keeps each command that goes to the background. Once it has ended by
//! itself, the conversation's next hook asks what took so long. A command that waits, or may, is asked about nothing.

use std::{
    cmp::Reverse,
    collections::{
        BTreeSet,
        HashSet,
    },
    ffi::OsStr,
    fmt,
    fs,
    io,
    iter,
    path::{
        Path,
        PathBuf,
    },
    sync::LazyLock,
    time::Duration,
};

use co_core::{
    Beginning as _,
    Build,
    Home,
    HookRoom,
    IfThere as _,
    OneLine as _,
    Own,
    Pid,
    Proc,
    Refusal,
    SessionRecord,
    ToolUseId,
    daemon::{
        Daemon,
        Route,
        ask,
    },
    pattern,
};
use co_session::session::SessionId;
use jiff::{
    SignedDuration,
    Timestamp,
};
use regex::{
    NoExpand,
    Regex,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::cmd::{
    hook::{
        call::{
            ToolCall,
            ToolInput,
        },
        post::{
            Conversation,
            GAP,
            Kept,
        },
        triggers::{
            LongRun,
            Table,
        },
        write::at,
    },
    msg::Wait,
};

/// The folder in the home's cache of the commands in the background: a folder per conversation, a file per call.
const BEHIND: &str = "co/long-run";
/// The tool whose command watches in the background.
const MONITOR: &str = "Monitor";
/// The tool that stops a command in the background. No message tells the conversation of that end.
const TASK_STOP: &str = "TaskStop";
/// The most characters of a command that a text names.
const NAMED: usize = 100;
/// The longest script that is read, in bytes.
const LONGEST: u64 = 1 << 20;
/// How many seconds before the start in its record a command's process may have begun: the hook that writes it comes later.
const EARLIER: i64 = 3;
/// How many after it.
const LATER: i64 = 1;
/// What stands in the transcript's line of a message that Claude Code brings to a conversation.
const QUEUED: &str = r#""operation":"enqueue""#;

/// The call and the status in the message that tells the end of a background command.
static ENDED: LazyLock<Regex> = pattern!(
    r"(?s)<tool-use-id>(toolu_[A-Za-z0-9_]+)</tool-use-id>.*?<status>([a-z]+)</status>"
);
/// What a command or a script holds that waits for somebody else, serves, or keeps the machine awake.
static WAITS: LazyLock<Regex> = pattern!(
    r#"(?ix)
      \bmsg\ wait\b | \bgit\b[^|;&\n]*\ push\b | \bco\ pr\ (?:wait|state|join|design)\b | \bgh\ (?:run|pr\ checks|workflow|api)\b
    | \bwatch | \btail\b[^|;&\n]*\ -(?:[a-z]*f\b|-follow)
    | \bsleep\ ["']?(?:\$|[5-9]\b|\d{2,}) | \bsleep\(\s*(?:[a-z_]|[5-9]\b|\d{2,})
    | \b(?:flock|lockf|kqueue|serve|port-forward|caffeinate)\b | \bwait_for_\w+\(
    | \bemulator\b.*\ -avd\b | \bdocker\ (?:logs\ -f|wait)\b"#
);
/// The home folder as a line names it.
static HOME: LazyLock<Regex> = pattern!(r"\$(?:HOME\b|\{HOME\})");
/// A script's file.
static SCRIPT: LazyLock<Regex> = pattern!(r"([~$\w{}./+-]+\.(?:sh|py|mjs|js|ts|zsh))\b");
/// A script's file where a command starts it.
static STARTED: LazyLock<Regex> = pattern!(
    r#"(?:^|[;&|({\n]|\b(?:python[\d.]*|sh|bash|zsh|node|exec|nohup)["']?(?:\s+-\S+)*)\s*["']?([~$\w{}./+-]+\.(?:sh|py|mjs|js|ts|zsh))\b"#
);
/// A script that waits, by its name.
static WAITER: LazyLock<Regex> = pattern!(r"(?i)(?:watch|wait|poll|until)[\w.-]*$");
/// The folder that a line goes into.
static MOVED: LazyLock<Regex> = pattern!(r#"\bcd ["']?([^\s;&"']+)"#);
/// The step into a folder at a line's start.
static MOVE: LazyLock<Regex> = pattern!(r"^\s*cd [^;&\n]+(?:&&|;|\n)");

/// The end of a command in the background.
pub struct Ended {
    /// The call that started it.
    call: ToolUseId,
    at: Timestamp,
    /// Whether it ended by itself: nobody stopped it.
    by_itself: bool,
}

impl Ended {
    /// The end that the transcript's `line` tells; none for any other line.
    pub(crate) fn of(line: &str) -> Option<Ended> {
        let queued = line
            .contains(QUEUED)
            .then(|| serde_json::from_str::<Queued>(line).ok())??;
        let ended = ENDED.captures(queued.content.as_deref()?)?;
        Some(Ended {
            call: ToolUseId(ended[1].to_owned()),
            at: queued.timestamp,
            by_itself: ["completed", "failed"].contains(&&ended[2]),
        })
    }
}

/// The transcript's line of a message brought to a conversation.
#[derive(Deserialize)]
struct Queued {
    timestamp: Timestamp,
    #[serde(default)]
    content: Option<String>,
}

/// A command in the background.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Behind {
    command: String,
    /// The folder that the session stood in.
    folder: PathBuf,
    start: Timestamp,
    /// The id that Claude Code stops it by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task: Option<String>,
    /// Whether a Monitor runs it, which watches for as long as it takes.
    #[serde(default)]
    watches: bool,
}

/// A command that runs in the background of a chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InBackground {
    /// Its line.
    pub command: String,
    /// When it began.
    pub start: Timestamp,
    /// The id that Claude Code stops it by; none for one that `co` kept before it wrote that down.
    pub task: Option<String>,
}

impl fmt::Display for InBackground {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let command = Behind::named(&self.command);
        let start = self.start.strftime("%d %B, %H:%MZ");
        write!(f, "- `{command}`, since {start}")?;
        match &self.task {
            Some(task) => write!(f, ": TaskStop with task_id `{task}` stops it"),
            None => Ok(()),
        }
    }
}

/// A task that a chat has in flight as its turn ends, as Claude Code tells its Stop hook.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct InFlight {
    /// The id that Claude Code stops it by.
    pub id: String,
    /// What it is, such as `subagent` or `monitor`.
    #[serde(rename = "type")]
    pub kind: String,
    /// What it was started for.
    #[serde(default)]
    pub description: String,
    /// The line of one that runs a command.
    #[serde(default)]
    pub command: Option<String>,
}

impl fmt::Display for InFlight {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, id) = (&self.kind, &self.id);
        let named = Behind::named(&self.description);
        write!(
            f,
            "- {kind} `{named}`: TaskStop with task_id `{id}` stops it"
        )
    }
}

/// `chat.behind`: what runs in the background of the caller's chat and keeps it from the conversation of its next piece, or
/// wakes the caller at rest; none for any other caller whose conversation is not exchanged.
pub struct BehindRoute;

impl Route for BehindRoute {
    const NAME: &'static str = "chat.behind";
    type Ask = ();
    type Answer = KeepsChat;
    const WRITES: bool = false;
}

/// The commands that keep a chat as it is, or wake its member at rest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeepsChat {
    /// The commands.
    pub commands: Vec<InBackground>,
    /// Whether the member of the chat was put to rest.
    pub rests: bool,
}

impl KeepsChat {
    /// What the caller reads of its own; none where nothing runs, or the daemon did not say.
    pub(crate) fn told_by(daemon: &dyn Daemon, within: Duration) -> Option<String> {
        KeepsChat::told_beside(daemon, within, &[])
    }

    /// The same at the end of a turn that leaves `tasks` in flight.
    pub(crate) fn told_beside(
        daemon: &dyn Daemon,
        within: Duration,
        tasks: &[InFlight],
    ) -> Option<String> {
        KeepsChat::asked(daemon, within)?.told(tasks)
    }

    /// The same for a caller at rest; none for any other.
    pub(crate) fn told_at_rest(
        daemon: &dyn Daemon,
        within: Duration,
        tasks: &[InFlight],
    ) -> Option<String> {
        let keeps = KeepsChat::asked(daemon, within)?;
        keeps.rests.then(|| keeps.told(tasks))?
    }

    fn asked(daemon: &dyn Daemon, within: Duration) -> Option<KeepsChat> {
        ask::<BehindRoute>(daemon, &(), within)
            .inspect_err(|error| tracing::warn!(%error, "what runs in the background of the chat was not read"))
            .ok()
    }

    /// What the member reads of them and of those of `tasks` that run no command, which no process tells; none where nothing runs.
    pub fn told(&self, tasks: &[InFlight]) -> Option<String> {
        let others = tasks.iter().filter(|task| task.command.is_none());
        let commands: Vec<String> = self
            .commands
            .iter()
            .map(InBackground::to_string)
            .chain(others.map(InFlight::to_string))
            .collect();
        (!commands.is_empty()).then(|| {
            if self.rests {
                return format!(
                    "You rest, and what runs in the background of this chat wakes you. Still running:\n{}\nStop each \
                     that no open request or owed answer of yours needs, start no other, and end your turn.",
                    commands.join("\n")
                );
            }
            format!(
                "This chat goes on with its next piece only once nothing runs in its background. Still running:\n{}\nStop each \
                 that you need no more before you end your turn. One whose result you need may run on: the chat goes on after \
                 its end.",
                commands.join("\n")
            )
        })
    }
}

impl Behind {
    /// Those that `folder` holds, each with its file.
    fn kept_in(folder: &Path) -> Result<Vec<(PathBuf, Behind)>, Refusal> {
        let mut kept = Vec::new();
        let entries = fs::read_dir(folder).if_there().map_err(Refusal::of)?;
        for entry in entries.into_iter().flatten() {
            let entry = entry.map_err(Refusal::of)?;
            // One that a hook began to write and never put in its place.
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let path = entry.path();
            let unread = |why: &dyn fmt::Display| {
                Refusal::new(format!("{} does not read: {why}", path.display()))
            };
            let text = fs::read(&path).if_there().map_err(|why| unread(&why))?;
            let Some(text) = text else {
                continue;
            };
            let behind = serde_json::from_slice(&text).map_err(|why| unread(&why))?;
            kept.push((path, behind));
        }
        Ok(kept)
    }

    /// How many seconds lie between its start and that of `process`, one right below the chat's; none where they lie too far
    /// apart for it to run there.
    fn apart(&self, process: &Proc) -> Option<u64> {
        let start = self.start.as_second();
        (start - EARLIER..=start + LATER)
            .contains(&process.since)
            .then(|| start.abs_diff(process.since))
    }

    /// Those of `kept` that one of `processes` runs, by their start: as many as can have a process of their own, and of the ways to
    /// give them out the one that puts them nearest to each other. To name one that was stopped costs a word; to leave out one
    /// that runs costs its work.
    fn run_by(mut kept: Vec<Behind>, mut processes: Vec<Proc>) -> Vec<Behind> {
        kept.sort_by_key(|behind| behind.start);
        processes.sort_by_key(|process| process.since);
        // For the first so many processes the best way so far: how many commands have one, how far apart they are, and which.
        // Each window has one length, so that no two pairs need to cross.
        let mut best = vec![(Reverse(0), 0, Vec::new()); processes.len() + 1];
        for (at, behind) in kept.iter().enumerate() {
            let before = best.clone();
            for (own, process) in processes.iter().enumerate() {
                let mut ways = vec![before[own + 1].clone(), best[own].clone()];
                if let Some(apart) = behind.apart(process) {
                    let (Reverse(count), far, mut run) = before[own].clone();
                    run.push(at);
                    ways.push((Reverse(count + 1), far + apart, run));
                }
                best[own + 1] = ways.into_iter().min().unwrap_or_default();
            }
        }
        let (_, _, run) = best.pop().unwrap_or_default();
        let kept = kept.into_iter().enumerate();
        kept.filter_map(|(at, behind)| run.contains(&at).then_some(behind))
            .collect()
    }

    /// The line `command` as a member reads it: without the step into a folder, by its beginning.
    fn named(command: &str) -> String {
        MOVE.replace(command, "").one_line().beginning(NAMED)
    }

    /// Whether it does nothing but wait for the member's messages: `co msg wait`, whatever folder it goes into first.
    fn is_message_wait(&self) -> bool {
        let mut waits = false;
        for part in self.command.split([';', '|', '&', '\n']) {
            let words: Vec<&str> = ToolInput::split(part)
                .filter(|word| !word.is_empty())
                .collect();
            let words = words.strip_prefix(&["exec"]).unwrap_or(&words);
            match words {
                [] | ["cd", _] => {}
                [program, "msg", "wait", rest @ ..]
                    if Path::new(program).file_name() == Some(OsStr::new("co")) =>
                {
                    match rest {
                        [] | ["/dev/null"] => waits = true,
                        ["--stop"] => {}
                        _ => return false,
                    }
                }
                _ => return false,
            }
        }
        waits
    }

    /// Whether it waits, or may: its own words or those of a script it names say so, or a script that it starts is no
    /// longer there to read.
    fn waits(&self, home: &Path) -> bool {
        let line = HOME.replace_all(&self.command, NoExpand(&home.to_string_lossy()));
        let folder = match MOVED.captures(&line) {
            Some(moved) => at(home, &self.folder, &moved[1]),
            None => self.folder.clone(),
        };
        let started: Vec<&str> = STARTED
            .captures_iter(&line)
            .filter_map(|found| Some(found.get(1)?.as_str()))
            .collect();
        let waits = |script: &str| {
            WAITER.is_match(script)
                || match Behind::script(&at(home, &folder, script)) {
                    Some(text) => WAITS.is_match(&text),
                    None => started.contains(&script),
                }
        };
        WAITS.is_match(&self.command)
            || SCRIPT.find_iter(&line).any(|script| waits(script.as_str()))
    }

    /// What the script at `path` holds; none where it is no plain file of a script's length.
    fn script(path: &Path) -> Option<String> {
        // A pipe would keep the call waiting.
        let found = fs::metadata(path).ok()?;
        let reads = found.is_file() && found.len() <= LONGEST;
        reads.then(|| fs::read_to_string(path).ok())?
    }

    /// The question about it, `ran` long, with `say` at its end.
    fn question(&self, ran: SignedDuration, say: &str) -> String {
        let command = Behind::named(&self.command);
        let start = self.start.strftime("%H:%MZ");
        let minutes = ran.as_mins();
        format!(
            "Your command `{command}`, started at {start}, ran for {minutes} minutes. {say}"
        )
    }
}

/// The commands that one conversation has in the background.
pub struct LongRuns {
    folder: PathBuf,
    home: PathBuf,
}

impl LongRuns {
    /// Those of `conversation` under `home`.
    pub fn of(home: &Home, conversation: &Conversation) -> LongRuns {
        LongRuns {
            folder: home.cache(BEHIND).join(conversation.as_str()),
            home: home.path().to_owned(),
        }
    }

    /// Those of the chat of `session`, whose processes are `live` and which `left` other conversations for an empty one; none
    /// where a process does not say what it runs.
    pub(crate) fn of_chat(
        home: &Home,
        (session, live): (&str, &[SessionRecord]),
        left: &BTreeSet<String>,
    ) -> Result<Option<Vec<InBackground>>, Refusal> {
        let wait = Wait::own(home, session);
        let mut behind = Vec::new();
        for record in live {
            let (Some(_), Some(pid)) = (&record.session_id, record.pid) else {
                return Ok(None);
            };
            let ran = record
                .conversations()
                .chain(left.iter().map(String::as_str));
            let ran: HashSet<SessionId> = ran
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(Refusal::of)?;
            behind.extend(LongRuns::running(home, &ran, Pid(pid), &wait)?);
        }
        Ok(Some(behind))
    }

    /// Those that run below a chat's process `claude`, by the records under `home` of each of its `conversations`: a `/clear`
    /// ends none. The process alone tells the end of one that still has a record: [`LongRuns::stop`] takes away that of one
    /// that was stopped, whose start another process of the chat may share. A wait for messages is none: the chat has nothing
    /// under way in it, and starts it anew. The process of the one that `wait` records, or the shell above it, stands for no
    /// command that began beside it.
    fn running(
        home: &Home,
        conversations: &HashSet<SessionId>,
        claude: Pid,
        wait: &Own,
    ) -> Result<Vec<InBackground>, Refusal> {
        let mut kept = Vec::new();
        for conversation in conversations {
            let folder = home.cache(BEHIND).join(conversation.to_string());
            let of_one = Behind::kept_in(&folder)?.into_iter();
            kept.extend(of_one.map(|(_, behind)| behind));
        }
        let (waits, others): (Vec<_>, Vec<_>) =
            kept.into_iter().partition(Behind::is_message_wait);
        if others.is_empty() {
            return Ok(Vec::new());
        }
        let wait = wait.running().map_err(Refusal::of)?;
        let above = wait.map(Pid::ancestors).unwrap_or_default();
        // The recorded wait may be a part of a command that does more, whose process counts.
        let is_wait = |process: &Proc| {
            above.iter().any(|one| one.pid == process.pid)
                && waits.iter().any(|wait| wait.apart(process).is_some())
        };
        let every = Proc::every().into_iter();
        let below = every
            .filter(|process| process.ppid == claude && !is_wait(process))
            .collect();
        let kept = Behind::run_by(others, below);
        let running = kept.into_iter().map(|behind| InBackground {
            command: behind.command,
            start: behind.start,
            task: behind.task,
        });
        Ok(running.collect())
    }

    /// Keeps the command of `call`, made as `id` from `folder`, when it went to the background or is a Monitor's: it began
    /// `before` ago. A Monitor on a WebSocket has no command, and no process below the chat that would tell its end: it is not
    /// kept. A file that does not write is logged, and its command is asked about nothing.
    pub(crate) fn keep(
        &self,
        id: &ToolUseId,
        call: &ToolCall,
        folder: &str,
        before: Duration,
    ) {
        let (Some(answer), Some(command)) =
            (&call.tool_response, &call.tool_input.command)
        else {
            return;
        };
        let watches = call.tool_name == MONITOR;
        let task = match watches {
            true => &answer.task_id,
            false => &answer.background_task_id,
        };
        if task.is_none() {
            return;
        }
        let behind = Behind {
            command: command.clone(),
            folder: folder.into(),
            start: Timestamp::now() - before,
            task: task.clone(),
            watches,
        };
        let kept = serde_json::to_vec(&behind).map_err(io::Error::other);
        if let Err(error) =
            kept.and_then(|text| Kept(&self.folder.join(&id.0)).replace(&text))
        {
            tracing::warn!(%error, "co hook: a command in the background was not kept");
        }
    }

    /// Takes away the record of the command that `call` stopped, where it is a TaskStop that went through. It lies with another
    /// conversation where the command began before a `/clear`.
    pub(crate) fn stop(&self, call: &ToolCall) {
        let answer = call.tool_response.as_ref();
        let Some(stopped) = answer
            .and_then(|answer| answer.stopped_task.as_ref())
            .filter(|_| call.tool_name == TASK_STOP)
        else {
            return;
        };
        let every = self.folder.parent().map(fs::read_dir);
        let others = every.into_iter().flatten().flatten().flatten();
        let others = others.map(|entry| entry.path());
        iter::once(self.folder.clone())
            .chain(others.filter(|folder| *folder != self.folder))
            .any(|folder| LongRuns::forgets(&folder, stopped));
    }

    /// Whether the record of the task `stopped` lay in `folder`, which then holds it no more. One that stays is logged.
    fn forgets(folder: &Path, stopped: &str) -> bool {
        let taken = || -> Result<bool, Refusal> {
            let kept = Behind::kept_in(folder)?.into_iter();
            let mut of_it =
                kept.filter(|(_, behind)| behind.task.as_deref() == Some(stopped));
            let Some((file, _)) = of_it.next() else {
                return Ok(false);
            };
            fs::remove_file(file).if_there().map_err(Refusal::of)?;
            Ok(true)
        };
        taken()
            .inspect_err(|error| tracing::warn!(%error, %stopped, "co hook: a stopped command was not looked for"))
            .unwrap_or_default()
    }

    /// The questions about those of `ended` that ran long by themselves, as far as `room` holds them. Each end is asked
    /// about once, by the hook that takes the command's file away. Settings that do not read ask nothing, logged.
    pub fn questions(
        &self,
        build: &Build,
        ended: &[Ended],
        mut room: HookRoom,
    ) -> Vec<String> {
        let ran: Vec<(Behind, SignedDuration)> =
            ended.iter().filter_map(|ended| self.take(ended)).collect();
        if ran.is_empty() {
            return Vec::new();
        }
        let table = Table::of(build).inspect_err(
            |error| tracing::warn!(%error, "co hook: the trigger rules did not read"),
        );
        let Some(LongRun { after, say }) = table.ok().and_then(Table::long_run) else {
            return Vec::new();
        };
        ran.into_iter()
            .filter(|(behind, ran)| {
                *ran >= after && !behind.watches && !behind.waits(&self.home)
            })
            .map(|(behind, ran)| behind.question(ran, &say))
            .filter(|question| room.take(&format!("{question}{GAP}")))
            .collect()
    }

    /// The command that `ended`, with how long it ran; none for one that was stopped, is not kept, or that another hook
    /// took.
    fn take(&self, ended: &Ended) -> Option<(Behind, SignedDuration)> {
        let file = self.folder.join(&ended.call.0);
        let taken = || -> io::Result<Option<Behind>> {
            let Some(text) = fs::read(&file).if_there()? else {
                return Ok(None);
            };
            let taken = fs::remove_file(&file).if_there()?;
            Ok(taken.map(|()| serde_json::from_slice(&text)).transpose()?)
        };
        let behind = taken()
            .inspect_err(|error| tracing::warn!(%error, "co hook: a command in the background did not read"))
            .ok()??;
        let ran = ended.at.duration_since(behind.start);
        ended.by_itself.then_some((behind, ran))
    }
}

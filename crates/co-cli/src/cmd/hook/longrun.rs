//! The question after a long run. `co hook post` keeps each command that goes to the background. Once it has ended by
//! itself, the conversation's next hook asks what took so long. A command that waits, or may, is asked about nothing.

use std::{
    ffi::OsStr,
    fs,
    io,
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
    Pid,
    Proc,
    Refusal,
    SessionRecords,
    ToolUseId,
    pattern,
};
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

use crate::cmd::hook::{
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
};

/// The folder in the home's cache of the commands in the background: a folder per conversation, a file per call.
const BEHIND: &str = "co/long-run";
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
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Behind {
    pub(crate) command: String,
    /// The folder that the session stood in.
    folder: PathBuf,
    pub(crate) start: Timestamp,
}

impl Behind {
    /// Whether `process`, one right below the chat's, runs it: they began together, as far as the record tells.
    fn is_run_by(&self, process: &Proc) -> bool {
        let start = self.start.as_second();
        (start - EARLIER..=start + LATER).contains(&process.since)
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

    /// What a text calls it: its line without the step into a folder, cut to [`NAMED`].
    pub(crate) fn named(&self) -> String {
        MOVE.replace(&self.command, "").one_line().beginning(NAMED)
    }

    /// The question about it, `ran` long, with `say` at its end.
    fn question(&self, ran: SignedDuration, say: &str) -> String {
        let command = self.named();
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

    /// Those that `conversation` started and that run below its process `claude`, by the records under `home`, the oldest
    /// first. The process alone tells its end: the transcript names none that a member stopped. A wait for messages is none:
    /// the chat has nothing under way in it, and starts it anew.
    pub(crate) fn running(
        home: &Home,
        conversation: &str,
        claude: Pid,
    ) -> io::Result<Vec<Behind>> {
        let folder = home.cache(BEHIND).join(conversation);
        let Some(entries) = fs::read_dir(folder).if_there()? else {
            return Ok(Vec::new());
        };
        let mut kept = Vec::new();
        for entry in entries {
            let Some(text) = fs::read(entry?.path()).if_there()? else {
                continue;
            };
            let behind: Behind = serde_json::from_slice(&text)?;
            if !behind.is_message_wait() {
                kept.push(behind);
            }
        }
        if kept.is_empty() {
            return Ok(kept);
        }
        let every = Proc::every().into_iter();
        let below: Vec<Proc> = every.filter(|process| process.ppid == claude).collect();
        kept.retain(|behind| below.iter().any(|process| behind.is_run_by(process)));
        kept.sort_by_key(|behind| behind.start);
        Ok(kept)
    }

    /// The same of each process that runs for the chat of `session`.
    pub(crate) fn of_chat(home: &Home, session: &str) -> Result<Vec<Behind>, Refusal> {
        let records = SessionRecords(home.claude_sessions()).all()?.0;
        let mut running = Vec::new();
        for record in records
            .iter()
            .filter(|record| record.runs_for(session) && record.alive())
        {
            if let (Some(conversation), Some(pid)) = (&record.session_id, record.pid) {
                running.extend(
                    LongRuns::running(home, conversation, Pid(pid))
                        .map_err(Refusal::of)?,
                );
            }
        }
        Ok(running)
    }

    /// Keeps the command of `call`, made as `id` from `folder`, when it went to the background: it began `before` ago. A
    /// file that does not write is logged, and its command is asked about nothing.
    pub(crate) fn keep(
        &self,
        id: &ToolUseId,
        call: &ToolCall,
        folder: &str,
        before: Duration,
    ) {
        let behind = call
            .tool_response
            .as_ref()
            .and_then(|answer| answer.background_task_id.as_ref());
        let (Some(_), Some(command)) = (behind, &call.tool_input.command) else {
            return;
        };
        let behind = Behind {
            command: command.clone(),
            folder: folder.into(),
            start: Timestamp::now() - before,
        };
        let kept = serde_json::to_vec(&behind).map_err(io::Error::other);
        if let Err(error) =
            kept.and_then(|text| Kept(&self.folder.join(&id.0)).replace(&text))
        {
            tracing::warn!(%error, "co hook: a command in the background was not kept");
        }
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
            .filter(|(behind, ran)| *ran >= after && !behind.waits(&self.home))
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

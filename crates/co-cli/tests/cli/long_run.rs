//! The question after a command that ran long in the background: which runs are asked about, and how often.

use std::{
    cell::Cell,
    error::Error,
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    path::PathBuf,
};

use co_cli::cmd::hook::triggers::Table;
use co_core::Build;
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::lines::Desk;

type Tested = Result<(), Box<dyn Error>>;

/// A conversation whose commands go to the background.
struct Session {
    desk: Desk,
    transcript: PathBuf,
    calls: Cell<usize>,
}

impl Session {
    fn open() -> Result<Session, Box<dyn Error>> {
        let desk = Desk::open(Table::of(&Build::compiled())?);
        Ok(Session {
            transcript: desk.home.path().join("5f1c-a7.jsonl"),
            desk,
            calls: Cell::new(0),
        })
    }

    /// What the hook `hook` adds, `more` the fields of its input beside the conversation's.
    fn hook(&self, hook: &str, more: &str) -> Result<String, Box<dyn Error>> {
        self.hook_in("5f1c-a7", hook, more)
    }

    /// The same in `conversation`.
    fn hook_in(
        &self,
        conversation: &str,
        hook: &str,
        more: &str,
    ) -> Result<String, Box<dyn Error>> {
        let (transcript, folder) =
            (self.transcript.display(), self.desk.home.path().display());
        let input = format!(
            r#"{{"session_id":"{conversation}","transcript_path":"{transcript}","cwd":"{folder}",{more}}}"#
        );
        self.desk.hook(hook, &input)
    }

    /// Starts `command` in the background as `task`, by a call that took `took` milliseconds.
    fn starts(
        &self,
        command: &str,
        task: &str,
        took: u64,
    ) -> Result<String, Box<dyn Error>> {
        self.calls.set(self.calls.get() + 1);
        let id = format!("toolu_{}", self.calls.get());
        let command = serde_json::to_string(command)?;
        self.hook(
            "post",
            &format!(
                r#""hook_event_name":"PostToolUse","tool_name":"Bash","tool_use_id":"{id}","duration_ms":{took},"tool_input":{{"command":{command},"run_in_background":true}},"tool_response":{{"stdout":"","backgroundTaskId":"{task}"}}"#
            ),
        )?;
        Ok(id)
    }

    /// Writes the line of the end of `call` at `at`.
    fn ends(&self, call: &str, status: &str, at: Timestamp) -> Tested {
        let told = format!(
            "<task-notification>\n<task-id>b1</task-id>\n<tool-use-id>{call}</tool-use-id>\n<status>{status}</status>\n</task-notification>"
        );
        let told = serde_json::to_string(&told)?;
        let line = format!(
            r#"{{"type":"queue-operation","operation":"enqueue","timestamp":"{at}","sessionId":"5f1c-a7","content":{told}}}"#
        );
        let mut transcript = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.transcript)?;
        Ok(writeln!(transcript, "{line}")?)
    }

    /// What the hook adds to the next prompt.
    fn prompt(&self) -> Result<String, Box<dyn Error>> {
        self.hook(
            "prompt",
            r#""hook_event_name":"UserPromptSubmit","prompt":"go on""#,
        )
    }

    /// What the next prompt gets after `command` ran for 52 minutes.
    fn ran(&self, command: &str) -> Result<String, Box<dyn Error>> {
        let call = self.starts(command, "b1", 0)?;
        self.ends(&call, "completed", minutes(52))?;
        self.prompt()
    }

    /// Writes the script `name` into the session's folder.
    fn script(&self, name: &str, text: &str) -> Tested {
        Ok(fs::write(self.desk.home.path().join(name), text)?)
    }
}

/// That many minutes from now.
fn minutes(minutes: i64) -> Timestamp {
    Timestamp::now() + SignedDuration::from_mins(minutes)
}

/// Break: leave the command's file; the second end, which a copied transcript holds, asks again. Break: keep the `cd`.
#[test]
fn a_long_run_is_asked_about_once_at_the_next_hook() -> Tested {
    let session = Session::open()?;
    let call = session.starts("cd ~/site && make all", "b1", 0)?;
    assert_eq!(session.prompt()?, "", "it still runs");
    let start = Timestamp::now();
    session.ends(&call, "completed", minutes(52))?;
    let asked = session.prompt()?;
    let question = "ran for 52 minutes. What took so long, and can it be made faster?";
    assert!(
        asked.contains("Your command `make all`, started at "),
        "{asked}"
    );
    assert!(asked.contains(question), "{asked} at {start}");
    session.ends(&call, "completed", minutes(53))?;
    assert_eq!(session.prompt()?, "", "once");

    let call = session.starts("make all", "b1", 0)?;
    session.ends(&call, "failed", minutes(52))?;
    let failed = r#""hook_event_name":"PostToolUseFailure","tool_name":"Bash","tool_use_id":"toolu_f","tool_input":{"command":"ls"},"error":"Exit code 1""#;
    let asked = session.hook("failed", failed)?;
    assert!(asked.contains(question), "beside a failed call: {asked}");
    Ok(())
}

/// Break: ask from more than 20 minutes on; count from the end of the call that started it.
#[test]
fn a_run_is_long_from_the_length_that_the_table_names() -> Tested {
    let session = Session::open()?;
    let end = minutes(20);
    let call = session.starts("make all", "b1", 0)?;
    session.ends(&call, "completed", end)?;
    assert_eq!(session.prompt()?, "", "a moment less than 20 minutes");
    let call = session.starts("make all", "b1", 0)?;
    session.ends(&call, "completed", minutes(20))?;
    assert!(session.prompt()?.contains("ran for 20 minutes"));
    let call = session.starts("make all", "b1", 600_000)?;
    session.ends(&call, "completed", minutes(11))?;
    assert!(
        session.prompt()?.contains("ran for 21 minutes"),
        "ten of them in the foreground"
    );
    Ok(())
}

/// Break: search the command for no wait; look for a small `f` alone behind `tail`.
#[test]
fn a_command_that_waits_is_not_asked_about() -> Tested {
    let session = Session::open()?;
    for command in [
        "co msg wait",
        "gh run watch 12 --exit-status",
        "gh pr checks 7 --watch",
        "until test -e done; do sleep 30; done",
        "tail -f build.log",
        "tail -n 0 -F $LOG | grep -m 1 done",
        "python3 -c 'import select; select.kqueue().control([], 1)'",
        "docker wait tests",
        "git push",
        "co pr join https://github.com/ada/engine/pull/9 --row Bread",
        "co pr design T-0001 Bread",
        "git -C work/engine push -u origin HEAD 2>&1",
        "npx serve site",
        "cat > poll.sh <<'E'\nmake\nE\nsh poll.sh",
    ] {
        assert_eq!(session.ran(command)?, "", "{command}");
    }
    let asked = session.ran("tail -n 5 notes | grep -f words && sleep 2 && make all")?;
    assert!(asked.contains("`tail -n 5"), "{asked}");
    Ok(())
}

/// Break: take every end for one by itself.
#[test]
fn a_command_that_was_stopped_is_not_asked_about() -> Tested {
    let session = Session::open()?;
    for status in ["killed", "stopped"] {
        let call = session.starts("make all", "b1", 0)?;
        session.ends(&call, status, minutes(52))?;
        assert_eq!(session.prompt()?, "", "{status}");
    }
    Ok(())
}

/// Breaks: keep a command that TaskStop ended, and its chat waits for it as long as another process that began beside it runs; or
/// lose one that runs on, or one whose stop was refused.
#[test]
fn a_command_that_was_stopped_is_kept_no_more() -> Tested {
    let session = Session::open()?;
    let folder = session.desk.home.path().join(".cache/co/long-run/5f1c-a7");
    let stopped = session.starts("make all", "b1", 0)?;
    let other = session.starts("make docs", "b2", 0)?;
    let stops = |answer: &str| {
        session.hook(
            "post",
            &format!(
                r#""hook_event_name":"PostToolUse","tool_name":"TaskStop","tool_use_id":"toolu_s","tool_input":{{"task_id":"b1"}},"tool_response":{answer}"#
            ),
        )
    };
    stops(r#"{"message":"No task"}"#)?;
    assert!(folder.join(&stopped).exists(), "nothing was stopped");
    stops(
        r#"{"message":"Stopped","task_id":"b1","task_type":"local_bash","command":"make all"}"#,
    )?;
    assert!(!folder.join(&stopped).exists());
    assert!(folder.join(&other).exists(), "it runs on");
    Ok(())
}

/// Breaks: look for the record in the conversation of the stop alone: a `/clear` ends no command; or take one of another task.
#[test]
fn a_command_from_before_a_clear_is_kept_no_more_once_stopped() -> Tested {
    let session = Session::open()?;
    let folder = session.desk.home.path().join(".cache/co/long-run/5f1c-a7");
    let stopped = session.starts("make all", "b1", 0)?;
    let other = session.starts("make docs", "b2", 0)?;
    session.hook_in(
        "6a2d-b8",
        "post",
        r#""hook_event_name":"PostToolUse","tool_name":"TaskStop","tool_use_id":"toolu_s","tool_input":{"task_id":"b1"},"tool_response":{"message":"Stopped","task_id":"b1"}"#,
    )?;
    assert!(!folder.join(&stopped).exists());
    assert!(folder.join(&other).exists(), "it runs on");
    Ok(())
}

/// Break: read no script; ask about one that is gone.
#[test]
fn a_script_is_read_for_what_it_does() -> Tested {
    let session = Session::open()?;
    session.script("all.sh", "make all\n")?;
    session.script("ready.sh", "while ! test -e done; do sleep 30; done\n")?;
    for (command, asked) in [
        ("sh all.sh", true),
        ("S=all.sh; sh $S", true),
        ("sh ready.sh", false),
        ("cd ~ && ./ready.sh", false),
        ("bash gone.sh", false),
        ("grep make gone.sh; make all", true),
    ] {
        assert_eq!(!session.ran(command)?.is_empty(), asked, "{command}");
    }
    Ok(())
}

/// Breaks: keep nothing of a Monitor, and its chat is ended over it; lose the task that stops it; or ask what took one so long.
#[test]
fn a_monitor_is_kept_and_asked_about_nothing() -> Tested {
    let session = Session::open()?;
    session.hook(
        "post",
        r#""hook_event_name":"PostToolUse","tool_name":"Monitor","tool_use_id":"toolu_m","tool_input":{"command":"make all"},"tool_response":{"taskId":"b1","timeoutMs":60000,"persistent":false}"#,
    )?;
    let folder = session.desk.home.path().join(".cache/co/long-run/5f1c-a7");
    let kept = fs::read_to_string(folder.join("toolu_m"))?;
    assert!(kept.contains(r#""task":"b1""#), "{kept}");
    session.ends("toolu_m", "completed", minutes(52))?;
    assert_eq!(session.prompt()?, "");
    Ok(())
}

/// Break: hold the prompt's hook on a kept command that does not read.
#[test]
fn what_does_not_read_asks_nothing_and_holds_no_prompt() -> Tested {
    let session = Session::open()?;
    let call = session.starts("make all", "b1", 0)?;
    let kept = session
        .desk
        .home
        .path()
        .join(".cache/co/long-run/5f1c-a7")
        .join(&call);
    fs::write(&kept, "{")?;
    session.ends(&call, "completed", minutes(52))?;
    assert_eq!(session.prompt()?, "", "a kept command that does not read");
    session.ends("toolu_other", "completed", minutes(52))?;
    assert_eq!(session.prompt()?, "", "a call that nobody kept");
    for input in ["", "{}", r#"{"transcript_path":"/nowhere/at/all.jsonl"}"#] {
        assert_eq!(session.desk.hook("prompt", input)?, "", "{input}");
    }
    Ok(())
}

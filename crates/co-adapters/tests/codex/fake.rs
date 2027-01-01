//! The Codex CLI 0.177.4 as the launcher runs it, for tests: `codex --version`, `codex login status` and `codex exec --json`, each
//! answered with what the real release printed (`RECORDING.md` beside this file), and `codex app-server`, which answers
//! `account/rateLimits/read` with the plan's limits after a notice. A sign-in is a file
//! `$CODEX_HOME/auth.json`, and the threads it started are listed in `$CODEX_HOME/threads`, one id per line.

use std::{
    env,
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        BufRead,
        Read,
        Write,
    },
    path::PathBuf,
    process::ExitCode,
};

use serde::Deserialize;

const VERSION: &str = include_str!("version.stdout");
const NEW_THREAD: &str = include_str!("new-thread.jsonl");
const RESUMED: &str = include_str!("resume.jsonl");
const LIMITED: &str = include_str!("limit.jsonl");
const LOST: &str = include_str!("lost.stderr");
const SIGNED_IN: &str = include_str!("signed-in.stderr");
const SIGNED_OUT: &str = include_str!("signed-out.stderr");
const RATE_LIMITS: &str = include_str!("rate-limits.json");
/// A notice the server prints between answers.
const NOTICE: &str = r#"{"method":"account/rateLimits/updated","params":{}}"#;
/// The thread id `lost.stderr` was recorded with.
const LOST_THREAD: &str = "0199aaaa-0000-7000-8000-000000000000";
/// What a prompt holds for the recording's model to answer with its usage limit.
const HIT_LIMIT: &str = "hit-limit";

/// The first line of a recorded turn.
#[derive(Deserialize)]
struct ThreadStarted {
    thread_id: String,
}

/// What the launcher asked for.
enum Asked {
    Version,
    Status,
    Exec {
        resume: Option<String>,
        prompt: String,
    },
    AppServer,
}

impl Asked {
    fn of(args: &[String]) -> Asked {
        // The switches that stand before the subcommand.
        let switches = args.chunks(2).take_while(|pair| pair[0] == "-c").count();
        match &args[2 * switches..] {
            [version] if version == "--version" => Asked::Version,
            [login, status, ..] if login == "login" && status == "status" => {
                Asked::Status
            }
            [exec, rest @ ..]
                if exec == "exec" && rest.iter().any(|arg| arg == "--json") =>
            {
                let resume = rest
                    .iter()
                    .position(|arg| arg == "resume")
                    .map(|at| rest[at + 1].clone());
                let last = rest.last().expect("a prompt, or `-` for stdin");
                let prompt = match last.as_str() {
                    "-" => {
                        let mut text = String::new();
                        io::stdin()
                            .read_to_string(&mut text)
                            .expect("the prompt on stdin");
                        text
                    }
                    text => text.to_owned(),
                };
                Asked::Exec { resume, prompt }
            }
            [server, ..] if server == "app-server" => Asked::AppServer,
            _ => panic!(
                "the fake codex serves `--version`, `login status`, `exec --json` and `app-server`, not {args:?}"
            ),
        }
    }
}

/// `$CODEX_HOME`, which the fake reads its sign-in and threads from.
struct Home(PathBuf);

impl Home {
    fn signed_in(&self) -> bool {
        self.0.join("auth.json").is_file()
    }

    fn knows(&self, thread: &str) -> bool {
        fs::read_to_string(self.0.join("threads"))
            .is_ok_and(|threads| threads.lines().any(|line| line == thread))
    }

    fn keep(&self, thread: &str) {
        let mut threads = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.0.join("threads"))
            .expect("threads");
        writeln!(threads, "{thread}").expect("a thread kept");
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let home = Home(env::var_os("CODEX_HOME").expect("CODEX_HOME").into());
    let (stdout, stderr, code) = match Asked::of(&args) {
        Asked::Version => (VERSION.to_owned(), String::new(), 0),
        Asked::Status if home.signed_in() => (String::new(), SIGNED_IN.to_owned(), 0),
        Asked::Status => (String::new(), SIGNED_OUT.to_owned(), 1),
        Asked::AppServer => {
            let asked = io::stdin()
                .lock()
                .lines()
                .map_while(Result::ok)
                .any(|line| line.contains("\"account/rateLimits/read\""));
            match asked && home.signed_in() {
                true => (format!("{NOTICE}\n{RATE_LIMITS}"), String::new(), 0),
                false => (String::new(), SIGNED_OUT.to_owned(), 1),
            }
        }
        Asked::Exec {
            resume: Some(thread),
            ..
        } if !home.knows(&thread) => {
            (String::new(), LOST.replace(LOST_THREAD, &thread), 1)
        }
        Asked::Exec { resume, prompt } => {
            let first = NEW_THREAD.lines().next().expect("a recorded line");
            let started: ThreadStarted =
                serde_json::from_str(first).expect("thread.started");
            if resume.is_none() {
                home.keep(&started.thread_id);
            }
            match (prompt.contains(HIT_LIMIT), resume) {
                (true, _) => (LIMITED.to_owned(), String::new(), 1),
                (false, None) => (NEW_THREAD.to_owned(), String::new(), 0),
                (false, Some(_)) => (RESUMED.to_owned(), String::new(), 0),
            }
        }
    };
    io::stdout().write_all(stdout.as_bytes()).expect("stdout");
    io::stderr().write_all(stderr.as_bytes()).expect("stderr");
    ExitCode::from(code)
}

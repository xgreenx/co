//! The looks for memories on their whole way: the hooks tell the daemon of a member's steps, it looks with a finder made up for the
//! test, and a later hook hands over what was found.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    io::Write as _,
    process::{
        Command,
        Stdio,
    },
    sync::Arc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_cli::cmd::daemon::memory::MemorySteps;
use co_core::{
    Command as Program,
    Home,
    Refusal,
    SystemClock,
    daemon::{
        Caller,
        Handler as _,
        Reply,
        Request,
        Socket,
        StoreId,
        ask,
    },
};
use co_fixtures::tasks::TaskFolder;
use co_ledger::times::Waits;
use co_memory::finder::{
    About,
    FOUND,
    Finder,
    Found,
    HandInAsk,
    HandInRoute,
    Kind,
    Logged,
    LookPrograms,
    Looks,
    LooksAt,
    Memory,
    NoLook,
    Outcome as Ended,
    Remembered,
    Step,
    Switch,
};
use co_messages::{
    answer::{
        Asking,
        Identify,
    },
    members::KeptStaff,
};
use co_store::{
    action::Act,
    roster::Roster,
};
use co_watch::calls::{
    CallBoard,
    Followed,
    OpenSeat,
};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::value::RawValue;
use tempfile::TempDir;

use crate::{
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
    writes::CALLER,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const CONVERSATION: &str = "5f1c0000-0000-4000-8000-0000000000a7";
const URL: &str = "https://github.com/ada/shop/pull/9";
/// Longer than any look here takes.
const SOON: Duration = Duration::from_secs(20);

/// The member `dry-developer` in its conversation, or the team lead; the processes of a test name neither.
struct Sits(&'static str);

impl Identify for Sits {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Ok(Asking {
            name: format!("dry-{}", self.0).parse().map_err(Refusal::of)?,
            member: format!("local_{}", self.0).parse().map_err(Refusal::of)?,
            session: format!("local_{}", self.0).parse().map_err(Refusal::of)?,
        })
    }

    fn conversation(&self, _: &Caller, _: &Roster) -> Option<String> {
        Some(CONVERSATION.to_owned())
    }
}

/// Finds one memory for each step, which repeats the words that it got on its standard input.
struct Repeats;

impl Finder for Repeats {
    fn is_on(&self) -> bool {
        true
    }

    fn command(&self, step: &Step, _: Timestamp) -> Result<Program<'static>, NoLook> {
        let given = match &step.about {
            About::Call {
                tool,
                input,
                failed,
                ..
            } => format!("{tool} {input} {}", if *failed { "failed" } else { "went" }),
            About::Prompt(words) => format!("prompt {words}"),
            About::Words(words) => format!("words {words}"),
        };
        Ok(Program::new(["/bin/cat".to_owned()], Duration::MAX).input(given))
    }

    fn found(&self, _: &Step, printed: &[u8]) -> Result<Found, Refusal> {
        let text = String::from_utf8_lossy(printed).into_owned();
        Ok(Found {
            memories: vec![Memory {
                id: format!("N-{}", text.len()),
                kind: Kind::Note,
                text,
                shows: String::new(),
            }],
            dollars: None,
            ..Found::default()
        })
    }
}

/// A company whose daemon answers the steps of `dry-developer`.
struct Desk {
    home: TempDir,
    folder: TaskFolder,
    /// The session whose hooks run.
    session: String,
    /// The review seats.
    board: CallBoard,
}

impl Desk {
    /// The same, with the daemon's answers for the member `who`.
    fn open(who: &'static str) -> Outcome<Desk> {
        let desk = Desk::begun(who)?;
        desk.reads(None)?;
        Ok(desk)
    }

    /// The same before the daemon knows who has a review seat.
    fn begun(who: &'static str) -> Outcome<Desk> {
        let desk = Desk {
            home: short_home(),
            folder: TaskFolder::open(),
            session: format!("local_{who}"),
            board: CallBoard::of(Waits::default().into()),
        };
        desk.folder.staffed();
        let home = Home::at(desk.home.path());
        let switch = Arc::new(Switch::of(&home, &StoreId::of(desk.folder.root())?));
        let store = desk.folder.shared().reading();
        let steps = MemorySteps {
            looks: Looks::start(LooksAt {
                finder: Arc::new(Repeats),
                home: home.clone(),
                switch: Arc::clone(&switch),
                within: SOON,
                running: LookPrograms::below(desk.home.path()),
            })?,
            switch,
            store: Arc::clone(store),
            staff: Arc::new(KeptStaff::of(Arc::clone(store))),
            identify: Arc::new(Sits(who)),
            board: desk.board.clone(),
            home,
            clock: SystemClock,
        };
        StandIn {
            home: desk.home.path(),
            tasks: desk.folder.root(),
        }
        .serve(move |asked: Request<Box<RawValue>>| {
            let route = asked.route.as_str();
            if !steps.routes().contains(&route) {
                return Answer::refused("no such route");
            }
            match steps.handle(&CALLER, route, &asked.ask) {
                Reply::Answer(answer) => Answer::of(&answer),
                Reply::Refused(why) => Answer::refused(&why),
            }
        });
        Ok(desk)
    }

    /// The member has the review seat of `url`, and nobody another one.
    fn reads(&self, url: Option<&str>) -> Outcome {
        let mut followed = BTreeMap::new();
        if let Some(url) = url {
            let seat = r#"{"group":["developer"],"name":null,"since":"2026-12-20T10:00:00+00:00"}"#;
            let mut seat: OpenSeat = serde_json::from_str(seat)?;
            seat.to = Some(self.session.clone());
            seat.act = Some(Act::Review {
                change: url.parse()?,
                seat: None,
            });
            let one = Followed {
                seats: vec![seat],
                ..Followed::default()
            };
            followed.insert(url.parse()?, one);
        }
        self.board.show(followed, BTreeMap::new());
        Ok(())
    }

    /// What the daemon tells the member of its review of `url`, which says `words`.
    fn review(&self, url: &str, words: &str) -> Outcome<Option<Remembered>> {
        let socket =
            Home::at(self.home.path()).daemon_socket(&StoreId::of(self.folder.root())?);
        let asked = HandInAsk::of(CONVERSATION.parse()?, url.parse()?, words.to_owned());
        Ok(ask::<HandInRoute>(&Socket::at(socket)?, &asked, SOON)?)
    }

    /// Runs `co` with `args` in the member's session: whether it went through, and what it printed.
    fn co(&self, args: &[&str], input: &str) -> Outcome<(bool, String)> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(args)
            .env("HOME", self.home.path())
            .env("CO_STORE", self.folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", &self.session)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().ok_or("no standard input")?;
        stdin.write_all(input.as_bytes())?;
        drop(stdin);
        let ended = child.wait_with_output()?;
        let said = [ended.stdout, ended.stderr].concat();
        Ok((ended.status.success(), String::from_utf8(said)?))
    }

    /// What `hook` adds for an input with the fields `more`.
    fn hook(&self, hook: &str, event: &str, more: &str) -> Outcome<String> {
        self.hook_in(CONVERSATION, (hook, event), more)
    }

    /// The same in `conversation`.
    fn hook_in(
        &self,
        conversation: &str,
        (hook, event): (&str, &str),
        more: &str,
    ) -> Outcome<String> {
        let input = format!(
            r#"{{"session_id":"{conversation}","hook_event_name":"{event}",{more}}}"#
        );
        let (went, said) = self.co(&["hook", hook], &input)?;
        assert!(went, "{said}");
        let line = said.lines().find(|line| line.starts_with('{'));
        let Some(line) = line else {
            return Ok(String::new());
        };
        let added: Added = serde_json::from_str(line)?;
        Ok(added
            .output
            .and_then(|output| output.text)
            .unwrap_or_default())
    }

    /// What `hook post` adds behind `command`, called by the subagent `agent` or on the main thread.
    fn call(&self, id: &str, command: &str, agent: Option<&str>) -> Outcome<String> {
        let agent = agent.map_or_else(String::new, |id| format!(r#""agent_id":"{id}","#));
        let more = format!(
            r#"{agent}"tool_name":"Bash","tool_use_id":"{id}","tool_input":{{"command":"{command}"}},"tool_response":{{"stdout":"done"}}"#
        );
        self.hook("post", "PostToolUse", &more)
    }

    /// Returns once `files` answers wait. Nothing announces one, so the folder is read again until then.
    fn waits(&self, files: usize) -> Outcome {
        let folder = Home::at(self.home.path()).cache(FOUND).join(CONVERSATION);
        let until = Instant::now() + SOON;
        while fs::read_dir(&folder).map_or(0, |listed| {
            let names = listed.flatten().map(|one| one.file_name());
            names
                .filter(|name| name.to_string_lossy().ends_with("json"))
                .count()
        }) < files
        {
            if Instant::now() > until {
                return Err(format!("no {files} answers wait").into());
            }
            #[expect(clippy::disallowed_methods, reason = "nothing announces a file")]
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    fn log(&self) -> Outcome<String> {
        let path = Logged::log(&Home::at(self.home.path()));
        Ok(fs::read_to_string(path).unwrap_or_default())
    }
}

/// What a hook prints for Claude Code.
#[derive(Deserialize)]
struct Added {
    #[serde(rename = "hookSpecificOutput")]
    output: Option<Output>,
}

#[derive(Deserialize)]
struct Output {
    #[serde(rename = "additionalContext")]
    text: Option<String>,
}

/// A call, a prompt and the last words are each told, and the next hook hands over what was found, once, to the reader whose step it
/// was. Breaks: tell of calls alone, or not of one that failed; bring a subagent what is the conversation's; bring it twice; or tell the daemon while it is off.
#[test]
fn what_a_look_found_comes_with_a_later_step() -> Outcome {
    let desk = Desk::open("team-lead")?;
    assert_eq!(desk.call("toolu_0", "true", None)?, "");
    let (went, said) = desk.co(&["memory", "on", "dry-team-lead"], "")?;
    assert!(went, "{said}");
    assert!(said.contains("on for dry-team-lead alone"), "{said}");

    desk.call("toolu_1", "git push", None)?;
    desk.waits(1)?;
    desk.call("toolu_2", "ls", Some("a1"))?;
    desk.waits(2)?;
    let told = desk.hook("prompt", "UserPromptSubmit", r#""prompt":"go on""#)?;
    for part in ["to your Bash `git push`", "Bash {\"command\":\"git push\"}"] {
        assert!(told.contains(part), "{told}");
    }
    assert!(!told.contains("\"ls\""), "{told}");
    desk.waits(3)?;
    let told = desk.call("toolu_3", "true", Some("a1"))?;
    assert!(told.contains("to your Bash `ls`"), "{told}");
    assert!(!told.contains("git push"), "{told}");
    desk.waits(4)?;

    desk.hook("stop", "Stop", r#""last_assistant_message":"all is done""#)?;
    desk.waits(5)?;
    let failed = r#""tool_name":"Bash","tool_use_id":"toolu_4","tool_input":{"command":"make"},"error":"Exit code 2""#;
    let told = desk.hook("failed", "PostToolUseFailure", failed)?;
    for part in ["the prompt `go on`", "your words `all is done`"] {
        assert!(told.contains(part), "{told}");
    }
    assert!(!told.contains("git push"), "{told}");
    desk.waits(6)?;
    let told = desk.call("toolu_5", "true", None)?;
    assert!(told.contains("to your Bash `make`"), "{told}");
    assert!(told.contains("} failed"), "{told}");
    Ok(())
}

/// Off holds at the next hook of a session that runs: what waits is not handed over, and no step is looked for. Breaks: read the
/// switch at a session's start alone; or hand over what was found before.
#[test]
fn off_holds_at_once() -> Outcome {
    let desk = Desk::open("team-lead")?;
    desk.co(&["memory", "on"], "")?;
    desk.call("toolu_1", "git push", None)?;
    desk.waits(1)?;
    let (went, said) = desk.co(&["memory", "off"], "")?;
    assert!(went && said.contains("off for everybody"), "{said}");
    assert_eq!(desk.call("toolu_2", "ls", None)?, "");
    let log = desk.log()?;
    let logged: Vec<Logged> = log
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(logged.len(), 1, "{log}");
    assert_eq!(logged[0].outcome, Ended::Off);
    assert!(!log.contains("git push"), "{log}");
    Ok(())
}

/// Breaks: let any member turn on what costs money; or keep one from turning it off.
#[test]
fn a_lead_alone_turns_the_looks_on() -> Outcome {
    let desk = Desk::open("developer")?;
    let (went, said) = desk.co(&["memory", "on", "dry-developer"], "")?;
    assert!(!went && said.contains("a team lead"), "{said}");
    let (went, said) = desk.co(&["memory", "off"], "")?;
    assert!(went, "{said}");
    Ok(())
}

/// Without a daemon the work goes on, and what was found before comes all the same. Breaks: fail the hook; or ask the daemon for
/// what waits.
#[test]
fn a_dead_daemon_stops_no_step() -> Outcome {
    let desk = Desk::open("team-lead")?;
    desk.co(&["memory", "on"], "")?;
    desk.call("toolu_1", "git push", None)?;
    desk.waits(1)?;
    let socket =
        Home::at(desk.home.path()).daemon_socket(&StoreId::of(desk.folder.root())?);
    fs::remove_file(socket)?;
    let began = Instant::now();
    let told = desk.call("toolu_2", "ls", None)?;
    assert!(told.contains("to your Bash `git push`"), "{told}");
    assert!(began.elapsed() < SOON, "{:?}", began.elapsed());
    Ok(())
}

/// A session that runs inside a call has the processes of the one around it. Breaks: take its steps for the outer one's.
#[test]
fn a_session_inside_another_has_no_step_looked_for() -> Outcome {
    let desk = Desk::open("team-lead")?;
    desk.co(&["memory", "on"], "")?;
    let inner = CONVERSATION.replace("a7", "a8");
    for (hook, event, more) in [
        ("prompt", "UserPromptSubmit", r#""prompt":"inner""#),
        ("stop", "Stop", r#""last_assistant_message":"inner""#),
    ] {
        desk.hook_in(&inner, (hook, event), more)?;
    }
    desk.call("toolu_1", "git push", None)?;
    desk.waits(1)?;
    let told = desk.call("toolu_2", "ls", None)?;
    assert!(told.contains("to your Bash `git push`"), "{told}");
    desk.waits(2)?;
    let told = desk.call("toolu_3", "true", None)?;
    assert!(!told.contains("inner"), "{told}");
    assert_eq!(desk.log()?, "", "no step of the inner one was replaced");
    Ok(())
}

/// Breaks: ask the daemon for each step of every member, once the looks are on for one.
#[test]
fn a_member_with_the_looks_off_asks_nobody() -> Outcome {
    let mut desk = Desk::open("team-lead")?;
    desk.co(&["memory", "on", "dry-team-lead"], "")?;
    desk.session = "local_developer".to_owned();
    desk.call("toolu_1", "git push", None)?;
    desk.session = "local_team-lead".to_owned();
    desk.call("toolu_2", "ls", None)?;
    desk.waits(1)?;
    let told = desk.call("toolu_3", "true", None)?;
    assert!(told.contains("to your Bash `ls`"), "{told}");
    assert!(!told.contains("git push"), "{told}");
    Ok(())
}

/// What a subagent has read its own transcript tells. Breaks: bring it the same memory by each look of its run; or count it as read by
/// the conversation.
#[test]
fn a_subagent_reads_a_memory_once() -> Outcome {
    let desk = Desk::open("team-lead")?;
    desk.co(&["memory", "on"], "")?;
    let project = Home::at(desk.home.path()).claude_projects().join("-work");
    let agents = project.join(CONVERSATION).join("subagents");
    fs::create_dir_all(&agents)?;
    fs::write(project.join(format!("{CONVERSATION}.jsonl")), "{}\n")?;
    let own = agents.join("agent-a1.jsonl");
    fs::write(&own, "{}\n")?;

    desk.call("toolu_1", "aaaa", Some("a1"))?;
    desk.waits(1)?;
    let told = desk.call("toolu_2", "bbbb", Some("a1"))?;
    assert!(told.contains("to your Bash `aaaa`"), "{told}");
    desk.waits(2)?;
    let line = serde_json::to_string(&told)?;
    let line = format!(
        "{{\"type\":\"attachment\",\"attachment\":{{\"type\":\"hook_additional_context\",\"content\":[{line}]}}}}\n"
    );
    fs::write(&own, format!("{{}}\n{line}"))?;
    // The second look found a memory with the same id.
    assert_eq!(desk.call("toolu_3", "cccc", Some("a1"))?, "");

    desk.call("toolu_4", "dddd", None)?;
    desk.waits(2)?;
    let told = desk.call("toolu_5", "true", None)?;
    assert!(told.contains("to your Bash `dddd`"), "{told}");
    Ok(())
}

/// Who reads a request looks first without a memory, and is told of its own review what bears on it, at once. Breaks: look for a step
/// of a member with a review seat, or before anybody knows who has one; tell of a request whose seat is another's; keep what was
/// found for a later hook; or look for no step once the seat is gone.
#[test]
fn a_reader_of_a_request_is_told_at_its_hand_in() -> Outcome {
    let desk = Desk::begun("team-lead")?;
    desk.co(&["memory", "on"], "")?;
    let other = "https://github.com/ada/shop/pull/10";
    let places = Home::at(desk.home.path()).cache(FOUND).join(CONVERSATION);
    desk.call("toolu_0", "git push", None)?;
    assert_eq!(desk.review(URL, "it opens")?, None);
    desk.reads(Some(URL))?;
    desk.call("toolu_1", "git push", None)?;
    desk.hook("prompt", "UserPromptSubmit", r#""prompt":"go on""#)?;
    assert!(!places.exists(), "a look begins with its place");

    assert_eq!(desk.review(other, "it opens")?, None);
    assert_eq!(desk.log()?, "");
    let told = desk.review(URL, "it opens")?.ok_or("nothing is told")?;
    for part in [&format!("to your review of {URL} ("), "words it opens"] {
        assert!(told.text.contains(part), "{told:?}");
    }
    let logged: Logged = serde_json::from_str(desk.log()?.trim())?;
    assert_eq!((logged.outcome, logged.memories), (Ended::Shown, told.ids));
    assert!(!places.exists(), "nothing waits for a hook");

    desk.reads(None)?;
    assert_eq!(desk.review(URL, "it opens")?, None);
    desk.call("toolu_2", "ls", None)?;
    desk.waits(1)?;
    desk.co(&["memory", "off"], "")?;
    desk.reads(Some(URL))?;
    assert_eq!(desk.review(URL, "it opens")?, None);
    Ok(())
}

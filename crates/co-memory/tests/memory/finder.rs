//! The looks beside the work: how they run and end, for whom they are on, and how what they found reaches its reader.

use std::{
    collections::BTreeSet,
    error::Error,
    fs::{
        self,
        OpenOptions,
    },
    io::{
        BufRead as _,
        BufReader,
        Write as _,
    },
    path::PathBuf,
    process::Command as Process,
    sync::Arc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Command,
    CompanySession,
    Home,
    Refusal,
    ToolUseId,
    daemon::StoreId,
};
use co_memory::finder::{
    About,
    Finder,
    Found,
    Hands,
    Logged,
    Looks,
    LooksAt,
    Memory,
    Outcome,
    Step,
    Switch,
    Turned,
    Waiting,
};
use co_session::{
    session::{
        SessionId,
        Thread,
    },
    transcript::Transcript,
};
use jiff::Timestamp;
use tempfile::TempDir;

type Outcomes<T = ()> = Result<T, Box<dyn Error>>;

/// The member whose steps they are.
const MEMBER: &str = "local_dev-1";
/// Longer than any look here takes.
const SOON: Duration = Duration::from_secs(20);

/// A finder that runs a shell script, which gets the step's call as its first argument.
struct Script(String);

impl Finder for Script {
    fn command(&self, step: &Step) -> Command<'static> {
        let About::Call { id, .. } = &step.about else {
            panic!("the steps here are calls");
        };
        let argv = ["/bin/sh", "-c", &self.0, "look", &id.0];
        Command::new(argv.map(str::to_owned), Duration::MAX)
    }

    fn found(&self, printed: &[u8]) -> Result<Found, Refusal> {
        serde_json::from_slice(printed).map_err(|error| Refusal::new(error.to_string()))
    }
}

/// A home with its switch.
struct Desk {
    home: TempDir,
    switch: Arc<Switch>,
}

impl Desk {
    fn open() -> Outcomes<Desk> {
        let home = tempfile::tempdir()?;
        let id = StoreId::of(home.path())?;
        let switch = Arc::new(Switch::of(&Home::at(home.path()), &id));
        Ok(Desk { home, switch })
    }

    fn home(&self) -> Home {
        Home::at(self.home.path())
    }

    /// A pipe with a name, `name`.
    fn pipe(&self, name: &str) -> Outcomes<PathBuf> {
        let path = self.home.path().join(name);
        let made = Process::new("mkfifo").arg(&path).status()?;
        assert!(made.success(), "{made}");
        Ok(path)
    }

    fn turn(&self, member: Option<&str>, on: bool) -> Outcomes {
        let by = Turned {
            by: "lead-1".parse()?,
            at: Timestamp::now(),
        };
        self.switch.turn(member, on, by)?;
        Ok(())
    }

    /// What looks by `script`, each time `within` that.
    fn looks(&self, script: String, within: Duration) -> LooksAt {
        LooksAt {
            finder: Arc::new(Script(script)),
            home: self.home(),
            switch: Arc::clone(&self.switch),
            within,
        }
    }

    /// The log.
    fn logged(&self) -> Outcomes<Vec<Logged>> {
        let text = fs::read_to_string(Logged::log(&self.home()))?;
        let lines = text.lines().map(serde_json::from_str);
        Ok(lines.collect::<Result<_, _>>()?)
    }

    /// Writes `lines` as the transcript of the conversation `nth`.
    fn transcript(&self, nth: u8, lines: &str) -> Outcomes {
        let folder = self.home().claude_projects().join("-work");
        fs::create_dir_all(&folder)?;
        Ok(fs::write(
            folder.join(conversation(nth).file_name()),
            lines,
        )?)
    }
}

fn conversation(nth: u8) -> SessionId {
    format!("00000000-0000-4000-8000-0000000000{nth:02x}")
        .parse()
        .expect("a conversation")
}

/// The step of the conversation `nth` that is the call `id`.
fn step(nth: u8, id: &str) -> Step {
    Step {
        member: MEMBER.parse().expect("a member"),
        name: "dev-1".parse().expect("a name"),
        conversation: conversation(nth),
        thread: Thread::Main,
        about: About::Call {
            id: ToolUseId(id.to_owned()),
            tool: "Bash".to_owned(),
            input: r#"{"command":"git push"}"#.to_owned(),
        },
        at: Timestamp::now(),
        transcript: None,
        length: 0,
    }
}

fn memory(id: &str) -> Memory {
    Memory {
        id: id.to_owned(),
        text: format!("what {id} says"),
    }
}

/// A reader that has what it was handed.
struct Reader {
    on: bool,
    has: BTreeSet<String>,
    got: Vec<String>,
}

impl Reader {
    fn new() -> Reader {
        Reader {
            on: true,
            has: BTreeSet::new(),
            got: Vec::new(),
        }
    }
}

impl Hands for Reader {
    fn is_on(&self, _: &CompanySession) -> bool {
        self.on
    }

    fn has(&self, id: &str) -> bool {
        self.has.contains(id)
    }

    fn add(&mut self, text: String) -> bool {
        self.got.push(text);
        true
    }

    fn read(&mut self, ids: &[String]) {
        self.has.extend(ids.iter().cloned());
    }
}

/// A look past its time ends with all that it started, and says `late`. Breaks: kill the shell alone, and the `sleep` holds the
/// pipe open for five minutes; or write the words of the step into the log.
#[test]
fn a_look_past_its_time_ends_with_its_whole_group() -> Outcomes {
    let desk = Desk::open()?;
    desk.turn(None, true)?;
    let pipe = desk.pipe("held")?;
    let script = format!(
        "exec 3>'{}'; echo begun >&3; sleep 300 & wait",
        pipe.display()
    );
    let looks = desk.looks(script, Duration::from_secs(1));
    let began = Instant::now();
    let look = thread::spawn(move || looks.look(&step(1, "toolu_1")));
    // Its end comes once nobody holds the pipe.
    let said = fs::read_to_string(&pipe)?;
    assert_eq!(said, "begun\n");
    assert!(began.elapsed() < SOON, "{:?}", began.elapsed());
    look.join().map_err(|_| "the look panicked")?;
    let logged = desk.logged()?;
    assert_eq!(logged[0].outcome, Outcome::Late);
    assert_eq!(logged[0].call, Some(ToolUseId("toolu_1".to_owned())));
    let text = fs::read_to_string(Logged::log(&desk.home()))?;
    assert!(!text.contains("git push"), "{text}");
    Ok(())
}

/// Three run at once; of one conversation the newest step alone waits, and a step of another keeps its place. Breaks: start a
/// fourth; let the older one wait on; or put the newer one in the place of one that runs.
#[test]
fn a_newer_step_takes_the_place_of_the_one_that_waits() -> Outcomes {
    let desk = Desk::open()?;
    desk.turn(None, true)?;
    let (begun, go) = (desk.pipe("begun")?, desk.pipe("go")?);
    let script = format!(
        "echo \"$1\" > '{}'; read -r _ < '{}'; echo '{{\"memories\":[]}}'",
        begun.display(),
        go.display()
    );
    let looks = Looks::start(desk.looks(script, SOON))?;
    // Open for both ends, so that no end of a script ends the reading.
    let both = OpenOptions::new().read(true).write(true).open(&begun)?;
    let mut lines = BufReader::new(both).lines();
    let mut next = || -> Outcomes<String> { Ok(lines.next().ok_or("no line")??) };
    for (nth, id) in [(1, "a"), (2, "b"), (3, "c")] {
        looks.add(step(nth, id));
    }
    let running = BTreeSet::from([next()?, next()?, next()?]);
    assert_eq!(running, ["a", "b", "c"].map(str::to_owned).into());
    for (nth, id) in [(1, "older"), (4, "other"), (1, "newer")] {
        looks.add(step(nth, id));
    }
    let replaced = desk.logged()?;
    assert_eq!(replaced.len(), 1, "{replaced:?}");
    assert_eq!(replaced[0].outcome, Outcome::Replaced);
    assert_eq!(replaced[0].call, Some(ToolUseId("older".to_owned())));

    let mut frees = OpenOptions::new().read(true).write(true).open(&go)?;
    frees.write_all(b"\n\n\n\n\n")?;
    let waited = BTreeSet::from([next()?, next()?]);
    assert_eq!(waited, ["newer", "other"].map(str::to_owned).into());
    Ok(())
}

/// What a program says that fails, or that nobody can read, or that is longer than a hook's text, reaches nobody. Breaks: take the
/// output of one that exited with an error; or keep a text that no hook has room for, which waits for ever.
#[test]
fn a_look_that_fails_hands_over_nothing() -> Outcomes {
    let desk = Desk::open()?;
    desk.turn(None, true)?;
    let fits = r#"{"memories":[{"id":"N-1","text":"a"}]}"#;
    let long = fits.replace("\"a\"", &format!("\"{}\"", "a".repeat(5_000)));
    let scripts = [
        format!("echo '{fits}'; exit 1"),
        "echo no document".to_owned(),
        "kill -9 $$".to_owned(),
        format!("echo '{long}'"),
    ];
    for (nth, script) in scripts.into_iter().enumerate() {
        desk.looks(script, SOON).look(&step(1, "toolu_1"));
        let logged = desk.logged()?;
        assert_eq!(logged[nth].outcome, Outcome::Failed, "{nth}");
    }
    let mut reader = Reader::new();
    let waiting = Waiting::of(&desk.home(), &conversation(1));
    waiting.hand(&Thread::Main, Timestamp::now(), &mut reader)?;
    assert!(reader.got.is_empty(), "{:?}", reader.got);
    Ok(())
}

/// Breaks: look for anybody before somebody turned it on; for all where one is named; go on for one who was turned on by name
/// after all were turned off; or take a switch that does not read for on.
#[test]
fn the_looks_are_on_for_whom_the_switch_names() -> Outcomes {
    let desk = Desk::open()?;
    let on = || ["local_dev-1", "local_dev-2"].map(|member| desk.switch.is_on(member));
    assert_eq!(on(), [false, false]);
    desk.turn(Some("local_dev-1"), true)?;
    assert_eq!(on(), [true, false]);
    desk.turn(Some("local_dev-1"), false)?;
    assert_eq!(on(), [false, false]);
    assert!(!desk.switch.now()?.is_any());
    desk.turn(None, true)?;
    desk.turn(Some("local_dev-2"), false)?;
    assert_eq!(on(), [true, false]);
    desk.turn(None, false)?;
    desk.turn(Some("local_dev-1"), true)?;
    desk.turn(None, false)?;
    assert_eq!(on(), [false, false]);

    let id = StoreId::of(desk.home.path())?;
    let file = desk.home().state_dir(&id).join("memory-switch.json");
    fs::write(&file, r#"{"all":true"#)?;
    assert_eq!(on(), [false, false]);
    desk.turn(None, true)?;
    assert_eq!(on(), [true, true], "turning all mends it");
    Ok(())
}

/// A look that was on its way when its member was turned off reaches nobody. Breaks: start it; or hand over what it found.
#[test]
fn off_holds_for_what_is_on_its_way() -> Outcomes {
    let desk = Desk::open()?;
    let looks = desk.looks("echo '{\"memories\":[]}'".to_owned(), SOON);
    looks.look(&step(1, "toolu_1"));
    assert_eq!(desk.logged()?[0].outcome, Outcome::Off);

    let waiting = Waiting::of(&desk.home(), &conversation(1));
    let found = Found {
        memories: vec![memory("N-1")],
        dollars: None,
    };
    waiting.keep(&step(1, "toolu_2"), found, Timestamp::now())?;
    let mut reader = Reader::new();
    reader.on = false;
    waiting.hand(&Thread::Main, Timestamp::now(), &mut reader)?;
    reader.on = true;
    waiting.hand(&Thread::Main, Timestamp::now(), &mut reader)?;
    assert!(reader.got.is_empty(), "{:?}", reader.got);
    assert_eq!(desk.logged()?[1].outcome, Outcome::Off);
    Ok(())
}

/// What was found is handed over once, comes again where the model spoke and the transcript lacks it, and is done with once the
/// transcript holds it. Breaks: bring it behind each call; lose it where Claude Code dropped the hook's text; count it as read
/// before the model got it; or count the step's own call, or a call's copy, among the later ones.
#[test]
fn what_was_found_comes_until_the_transcript_holds_it() -> Outcomes {
    let desk = Desk::open()?;
    let waiting = Waiting::of(&desk.home(), &conversation(1));
    let before = "{\"type\":\"user\"}\n";
    desk.transcript(1, before)?;
    let found = Found {
        memories: vec![memory("N-1"), memory("N-2")],
        dollars: Some(0.01),
    };
    let asked = Step {
        length: before.len() as u64,
        ..step(1, "toolu_1")
    };
    waiting.keep(&asked, found.clone(), Timestamp::now())?;
    // Claude Code writes each call twice: as the model's answer, and in a copy of its next request.
    let call = |id: &str, at: Timestamp| {
        let message =
            format!(r#""message":{{"content":[{{"type":"tool_use","id":"{id}"}}]}}"#);
        format!(
            "{{\"type\":\"assistant\",\"timestamp\":\"{at}\",{message}}}\n{{\"type\":\"api-request-blob\",{message}}}\n"
        )
    };
    let mut lines = before.to_owned();
    for id in ["toolu_1", "toolu_2", "toolu_3"] {
        lines += &call(id, asked.at);
    }
    desk.transcript(1, &lines)?;

    let mut reader = Reader::new();
    let now = Timestamp::now();
    let sub = Thread::Sub("a1".to_owned());
    waiting.hand(&sub, now, &mut reader)?;
    assert!(reader.got.is_empty(), "it is not the subagent's");
    waiting.hand(&Thread::Main, now, &mut reader)?;
    waiting.hand(&Thread::Main, now, &mut reader)?;
    assert_eq!(reader.got.len(), 1, "{:?}", reader.got);
    let told = reader.got[0].clone();
    for part in ["`git push`, 2 steps ago", "N-1: what N-1 says", "N-2"] {
        assert!(told.contains(part), "{told}");
    }

    // What a hook printed stands there also where the model got none of it.
    let printed = serde_json::to_string(&told)?;
    lines += &format!(
        "{{\"type\":\"attachment\",\"attachment\":{{\"type\":\"hook_success\",\"stdout\":{printed}}}}}\n"
    );
    lines += &call("toolu_4", now + Duration::from_secs(1));
    desk.transcript(1, &lines)?;
    let later = now + Duration::from_secs(2);
    waiting.hand(&Thread::Main, later, &mut reader)?;
    assert_eq!(reader.got.len(), 2, "the model spoke and had it not");
    assert!(!Logged::log(&desk.home()).exists());

    let holds = serde_json::to_string(&reader.got[1])?;
    lines += &format!(
        "{{\"type\":\"attachment\",\"attachment\":{{\"type\":\"hook_additional_context\",\"content\":[{holds}]}}}}\n"
    );
    lines += &call("toolu_5", later + Duration::from_secs(1));
    desk.transcript(1, &lines)?;
    waiting.hand(&Thread::Main, later, &mut reader)?;
    waiting.hand(&Thread::Main, later, &mut reader)?;
    assert_eq!(reader.got.len(), 2);
    let logged = desk.logged()?;
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert_eq!(logged[0].outcome, Outcome::Shown);
    assert_eq!(logged[0].later, Some(3));
    assert_eq!(logged[0].memories, ["N-1", "N-2"]);
    assert_eq!(logged[0].dollars, Some(0.01));

    // One of two is in view still: the other comes alone. Then both are.
    reader.has.remove("N-2");
    waiting.keep(&step(1, "toolu_6"), found.clone(), later)?;
    waiting.hand(&Thread::Main, later, &mut reader)?;
    assert!(!reader.got[2].contains("N-1"), "{}", reader.got[2]);
    let other = Waiting::of(&desk.home(), &conversation(2));
    reader.has.insert("N-2".to_owned());
    other.keep(&step(2, "toolu_7"), found, later)?;
    other.hand(&Thread::Main, later, &mut reader)?;
    assert_eq!(reader.got.len(), 3);
    assert_eq!(desk.logged()?[1].outcome, Outcome::InView);
    Ok(())
}

/// What was found for a subagent is looked for in its own transcript. Breaks: read the conversation's, which never holds it, and
/// bring it again; or follow an id that leads out of the folder.
#[test]
fn a_subagent_has_a_transcript_of_its_own() -> Outcomes {
    let desk = Desk::open()?;
    desk.transcript(1, "")?;
    let waiting = Waiting::of(&desk.home(), &conversation(1));
    let found = Found {
        memories: vec![memory("N-1")],
        dollars: None,
    };
    let thread = Thread::Sub("a1".to_owned());
    let asked = Step {
        thread: thread.clone(),
        ..step(1, "toolu_1")
    };
    waiting.keep(&asked, found, Timestamp::now())?;
    let mut reader = Reader::new();
    waiting.hand(&thread, Timestamp::now(), &mut reader)?;
    let projects = desk.home().claude_projects();
    let own = projects
        .join("-work")
        .join(conversation(1).to_string())
        .join("subagents");
    fs::create_dir_all(&own)?;
    fs::write(
        own.join("agent-a1.jsonl"),
        serde_json::to_string(&reader.got)?,
    )?;
    waiting.hand(&thread, Timestamp::now(), &mut reader)?;
    assert_eq!(reader.got.len(), 1);
    assert_eq!(desk.logged()?[0].outcome, Outcome::Shown);

    let of = |id: &str| -> Outcomes<bool> {
        let whole = Transcript::of_session(&projects, &conversation(1))?;
        let own = whole.and_then(|one| one.of_thread(&Thread::Sub(id.to_owned())));
        Ok(own.is_some())
    };
    assert!(of("a1")?);
    assert!(!of("../../other")? && !of("")?);
    Ok(())
}

/// A transcript that never holds it does not bring it for ever. Breaks: hand it over behind each answer of the model.
#[test]
fn what_never_arrives_is_given_up() -> Outcomes {
    let desk = Desk::open()?;
    let waiting = Waiting::of(&desk.home(), &conversation(1));
    let found = Found {
        memories: vec![memory("N-1")],
        dollars: None,
    };
    waiting.keep(&step(1, "toolu_1"), found, Timestamp::now())?;
    let mut reader = Reader::new();
    let began = Timestamp::now();
    for nth in 1..=5 {
        let now = began + Duration::from_secs(nth * 2);
        let spoke = now - Duration::from_secs(1);
        let line = format!("{{\"type\":\"assistant\",\"timestamp\":\"{spoke}\"}}\n");
        desk.transcript(1, &line)?;
        waiting.hand(&Thread::Main, now, &mut reader)?;
    }
    assert_eq!(reader.got.len(), 3);
    let logged = desk.logged()?;
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert_eq!(logged[0].outcome, Outcome::Lost);
    Ok(())
}

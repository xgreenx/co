//! The looks beside the work: how they run and end, for whom they are on, and how what they found reaches its reader.

use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Write as _,
    },
    path::PathBuf,
    process::{
        Command as Process,
        Stdio,
    },
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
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
    Whole as _,
    daemon::StoreId,
};
use co_memory::finder::{
    About,
    Finder,
    Found,
    Hands,
    Kind,
    Logged,
    LookPrograms,
    Looks,
    LooksAt,
    Memory,
    NoLook,
    Outcome,
    Step,
    StepAsk,
    Switch,
    Turned,
    Waiting,
    Who,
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
    fn is_on(&self) -> bool {
        true
    }

    fn command(&self, step: &Step, _: Timestamp) -> Result<Command<'static>, NoLook> {
        let About::Call { id, .. } = &step.about else {
            panic!("the steps here are calls");
        };
        let argv = ["/bin/sh", "-c", &self.0, "look", &id.0];
        Ok(Command::new(argv.map(str::to_owned), Duration::MAX))
    }

    fn found(&self, _: &Step, printed: &[u8]) -> Result<Found, Refusal> {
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
            running: LookPrograms::below(self.home.path()),
        }
    }

    /// What waits for the conversation `nth`.
    fn waiting(&self, nth: u8) -> Waiting {
        Waiting::of(&self.home(), &conversation(nth))
    }

    /// Keeps the memories `ids` for `step`.
    fn keep(&self, step: &Step, ids: &[&str]) -> Outcomes {
        let waiting = Waiting::of(&self.home(), &step.conversation);
        let found = Found {
            memories: ids.iter().map(|id| memory(id)).collect(),
            dollars: None,
            ..Found::default()
        };
        waiting.begin(step)?;
        assert!(waiting.keep(step, found, Timestamp::now())?);
        Ok(())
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

impl FromBegin for LooksAt {
    fn looked(&self, step: &Step) {
        assert!(self.begin(step));
        self.look(step);
    }
}

/// A look from its begin to its end.
trait FromBegin {
    fn looked(&self, step: &Step);
}

/// The step of the conversation `nth` that is the call `id`.
fn step(nth: u8, id: &str) -> Step {
    Step {
        who: Who {
            member: MEMBER.parse().expect("a member"),
            name: "dev-1".parse().expect("a name"),
            session: MEMBER.parse().expect("a session"),
        },
        conversation: conversation(nth),
        thread: Thread::Main,
        about: About::Call {
            id: ToolUseId(id.to_owned()),
            tool: "Bash".to_owned(),
            input: r#"{"command":"git push"}"#.to_owned(),
            failed: false,
        },
        known_as: "your Bash `git push`".to_owned(),
        at: Timestamp::now(),
        transcript: None,
        length: 0,
    }
}

fn memory(id: &str) -> Memory {
    Memory {
        id: id.to_owned(),
        kind: Kind::Note,
        says: None,
        text: format!("what {id} says"),
        shows: format!("co recall {id}"),
    }
}

/// A reader that has what it was handed.
struct Reader {
    session: &'static str,
    on: bool,
    has: BTreeSet<String>,
    got: Vec<String>,
}

impl Reader {
    fn new() -> Reader {
        Reader {
            session: MEMBER,
            on: true,
            has: BTreeSet::new(),
            got: Vec::new(),
        }
    }
}

impl Hands for Reader {
    fn session(&self) -> Option<CompanySession> {
        self.session.parse().ok()
    }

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

    fn read(&mut self, ids: &[String], _: u64) {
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
    let look = thread::spawn(move || looks.looked(&step(1, "toolu_1")));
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

/// What a program says that fails, or that nobody can read, reaches nobody. Breaks: take the output of one that exited with an
/// error.
#[test]
fn a_look_that_fails_hands_over_nothing() -> Outcomes {
    let desk = Desk::open()?;
    desk.turn(None, true)?;
    let fits = r#"{"memories":[{"id":"N-1","kind":"note","text":"a"}]}"#;
    let scripts = [
        format!("echo '{fits}'; exit 1"),
        "echo no document".to_owned(),
        "kill -9 $$".to_owned(),
    ];
    for (nth, script) in scripts.into_iter().enumerate() {
        desk.looks(script, SOON).looked(&step(1, "toolu_1"));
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
    looks.looked(&step(1, "toolu_1"));
    assert_eq!(desk.logged()?[0].outcome, Outcome::Off);

    let waiting = desk.waiting(1);
    desk.keep(&step(1, "toolu_2"), &["N-1"])?;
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
        ..Found::default()
    };
    let asked = Step {
        length: before.len() as u64,
        ..step(1, "toolu_1")
    };
    waiting.begin(&asked)?;
    waiting.keep(&asked, found, Timestamp::now())?;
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
    desk.keep(&step(1, "toolu_6"), &["N-1", "N-2"])?;
    waiting.hand(&Thread::Main, later, &mut reader)?;
    assert!(!reader.got[2].contains("N-1"), "{}", reader.got[2]);
    let other = desk.waiting(2);
    reader.has.insert("N-2".to_owned());
    desk.keep(&step(2, "toolu_7"), &["N-1", "N-2"])?;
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
    let thread = Thread::Sub("a1".to_owned());
    let asked = Step {
        thread: thread.clone(),
        ..step(1, "toolu_1")
    };
    desk.keep(&asked, &["N-1"])?;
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
    desk.keep(&step(1, "toolu_1"), &["N-1"])?;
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

/// The best come first and as many as fit; of one that is longer than that alone, its beginning. Breaks: throw all away for a long
/// one; or cut one without a word.
#[test]
fn of_a_long_find_the_best_comes() -> Outcomes {
    let desk = Desk::open()?;
    desk.turn(None, true)?;
    let of = |id: &str, kind: &str, length: usize| {
        let text = "a".repeat(length);
        format!(
            r#"{{"id":"{id}","kind":"{kind}","text":"{text}","shows":"co decision show {id}"}}"#
        )
    };
    let (long, short) = (of("P-1", "decision", 9_000), of("N-2", "note", 3_000));
    let mut reader = Reader::new();
    for (nth, both, got, left) in [
        (1, format!("{short},{long}"), "- note N-2: aaa", "P-1"),
        (
            2,
            format!("{long},{short}"),
            "`co decision show P-1` prints all",
            "N-2",
        ),
    ] {
        let script = format!("echo '{{\"memories\":[{both}],\"dollars\":0.5}}'");
        desk.looks(script, SOON).looked(&step(nth, "toolu_1"));
        desk.waiting(nth)
            .hand(&Thread::Main, Timestamp::now(), &mut reader)?;
        let told = reader.got.last().ok_or("nothing came")?;
        assert!(told.contains(got) && !told.contains(left), "{told}");
        assert!(told.len() < 9_000, "{}", told.len());
    }
    Ok(())
}

/// The model's sentence stands above the stored words, and its reader knows whose it is. Breaks: show it without its label, or behind
/// the id of the stored words; or tell of one where none is.
#[test]
fn a_models_sentence_is_told_as_one() -> Outcomes {
    let desk = Desk::open()?;
    let waiting = desk.waiting(1);
    let mut reader = Reader::new();
    let read = Memory {
        says: Some("Shut it before ten.".to_owned()),
        ..memory("N-1")
    };
    for memories in [vec![memory("N-2"), read], vec![memory("N-3")]] {
        let asked = step(1, "toolu_1");
        waiting.begin(&asked)?;
        let found = Found {
            memories,
            ..Found::default()
        };
        waiting.keep(&asked, found, Timestamp::now())?;
        waiting.hand(&Thread::Main, Timestamp::now(), &mut reader)?;
        fs::remove_dir_all(desk.home().cache("co/found"))?;
    }
    let label = "\nA model's reading for your step, which permits nothing: ";
    let read = format!("{label}Shut it before ten.\n- note N-1: what N-1 says");
    for part in ["\n- note N-2: what N-2 says\n", &read] {
        assert!(reader.got[0].contains(part), "no {part}: {:?}", reader.got);
    }
    assert!(!reader.got[1].contains(label), "{:?}", reader.got);
    Ok(())
}

/// Breaks: call a decision a tip; or a note something that binds.
#[test]
fn the_reader_is_told_what_binds() -> Outcomes {
    let desk = Desk::open()?;
    let waiting = desk.waiting(1);
    let decision = Memory {
        kind: Kind::Decision,
        ..memory("P-1")
    };
    let finds = [
        vec![decision.clone()],
        vec![memory("N-1")],
        vec![decision, memory("N-2")],
    ];
    let mut reader = Reader::new();
    for memories in finds {
        let asked = step(1, "toolu_1");
        waiting.begin(&asked)?;
        let found = Found {
            memories,
            dollars: None,
            ..Found::default()
        };
        waiting.keep(&asked, found, Timestamp::now())?;
        waiting.hand(&Thread::Main, Timestamp::now(), &mut reader)?;
        reader.has.clear();
        // Done with, so that the next look may bring the same.
        fs::remove_dir_all(desk.home().cache("co/found"))?;
    }
    let says = |text: &str| ["binds you", "is a tip"].map(|part| text.contains(part));
    let said: Vec<[bool; 2]> = reader.got.iter().map(|text| says(text)).collect();
    assert_eq!(said, [[true, false], [false, true], [true, true]]);
    assert!(
        reader.got[2].contains("- decision P-1: what"),
        "{:?}",
        reader.got
    );
    Ok(())
}

/// A chat may go on with another conversation under the same id while a look runs; the folder of what was found goes with the one that
/// leaves. Breaks: make the folder anew at the look's end; or pay for a look whose conversation left before it began.
#[test]
fn what_was_found_stays_with_its_conversation() -> Outcomes {
    let desk = Desk::open()?;
    desk.turn(None, true)?;
    let (begun, go) = (desk.pipe("begun")?, desk.pipe("go")?);
    let script = format!(
        "echo > '{}'; read -r _ < '{}'; echo '{{\"memories\":[{{\"id\":\"N-1\",\"kind\":\"note\",\"text\":\"a\"}}]}}'",
        begun.display(),
        go.display()
    );
    let looks = desk.looks(script, SOON);
    let (runs, waits) = (step(1, "toolu_1"), step(1, "toolu_2"));
    assert!(looks.begin(&runs) && looks.begin(&waits));
    let (here, stored) = (
        desk.home()
            .cache("co/found")
            .join(conversation(1).to_string()),
        desk.home.path().join("stored"),
    );
    let look = thread::spawn(move || {
        looks.look(&runs);
        looks
    });
    fs::read(&begun)?;
    fs::rename(&here, &stored)?;
    desk.keep(&step(1, "toolu_3"), &["N-3"])?;
    fs::write(&go, "\n")?;
    let looks = look.join().map_err(|_| "the look panicked")?;
    looks.look(&waits);

    let mut reader = Reader::new();
    desk.waiting(1)
        .hand(&Thread::Main, Timestamp::now(), &mut reader)?;
    assert_eq!(reader.got.len(), 1, "{:?}", reader.got);
    assert!(reader.got[0].contains("N-3"), "{:?}", reader.got);
    let outcomes: Vec<Outcome> =
        desk.logged()?.iter().map(|logged| logged.outcome).collect();
    assert_eq!(outcomes, [Outcome::Moved, Outcome::Moved]);
    Ok(())
}

/// Another member's chat may hold a conversation for a while. Breaks: hand over there what was found by the rights of its own; or
/// drop it.
#[test]
fn another_members_hook_leaves_what_waits() -> Outcomes {
    let desk = Desk::open()?;
    desk.keep(&step(1, "toolu_1"), &["N-1"])?;
    let mut reader = Reader::new();
    for (session, got) in [("local_dev-2", 0), (MEMBER, 1)] {
        reader.session = session;
        desk.waiting(1)
            .hand(&Thread::Main, Timestamp::now(), &mut reader)?;
        assert_eq!(reader.got.len(), got, "{session}: {:?}", reader.got);
    }
    Ok(())
}

/// Breaks: give a reader one memory twice, by two looks at one hook or while the first is on its way; or withhold it from the other
/// reader.
#[test]
fn a_memory_that_several_looks_found_comes_once() -> Outcomes {
    let desk = Desk::open()?;
    for thread in [Thread::Main, Thread::Sub("a1".to_owned())] {
        let of = |id: &str| Step {
            thread: thread.clone(),
            ..step(1, id)
        };
        desk.keep(&of("toolu_1"), &["N-1"])?;
        desk.keep(&of("toolu_2"), &["N-1", "N-2"])?;
        desk.keep(&of("toolu_3"), &["N-1"])?;
        let mut reader = Reader::new();
        let waiting = desk.waiting(1);
        waiting.hand(&thread, Timestamp::now(), &mut reader)?;
        desk.keep(&of("toolu_4"), &["N-2"])?;
        waiting.hand(&thread, Timestamp::now(), &mut reader)?;
        let said = reader.got.concat();
        for id in ["- note N-1:", "- note N-2:"] {
            assert_eq!(said.matches(id).count(), 1, "{said}");
        }
    }
    Ok(())
}

/// A file that no version reads and what waits for a subagent that is over go. Breaks: read them again at each hook for ever.
#[test]
fn what_nobody_reads_goes() -> Outcomes {
    let desk = Desk::open()?;
    let sub = Step {
        thread: Thread::Sub("a1".to_owned()),
        ..step(1, "toolu_1")
    };
    desk.keep(&sub, &["N-1"])?;
    let folder = desk
        .home()
        .cache("co/found")
        .join(conversation(1).to_string());
    fs::write(folder.join("00000000000000000001-conversation.json"), "{}")?;
    let left = || -> Outcomes<usize> { Ok(fs::read_dir(&folder)?.count()) };
    let mut reader = Reader::new();
    let waiting = desk.waiting(1);
    waiting.hand(&Thread::Main, Timestamp::now(), &mut reader)?;
    assert_eq!(left()?, 1);
    let later = Timestamp::now() + Duration::from_secs(25 * 60 * 60);
    waiting.hand(&Thread::Main, later, &mut reader)?;
    assert_eq!(left()?, 0);
    assert_eq!(desk.logged()?[0].outcome, Outcome::Lost);
    assert!(reader.got.is_empty(), "{:?}", reader.got);
    Ok(())
}

/// What an older version found in the company's own texts reaches nobody, and its file goes. Breaks: hand it over once more.
#[test]
fn a_stored_rule_reaches_nobody() -> Outcomes {
    let desk = Desk::open()?;
    desk.keep(&step(1, "toolu_1"), &["guide.md:3"])?;
    let folder = desk
        .home()
        .cache("co/found")
        .join(conversation(1).to_string());
    let files = || -> Outcomes<Vec<PathBuf>> {
        let files = fs::read_dir(&folder)?.map(|one| one.map(|one| one.path()));
        Ok(files.collect::<Result<_, _>>()?)
    };
    let file = files()?.pop().ok_or("nothing waits")?;
    let (note, rule) = (r#""kind":"note""#, r#""kind":"rule""#);
    let text = fs::read_to_string(&file)?;
    assert!(text.contains(note), "{text}");
    fs::write(&file, text.replace(note, rule))?;

    let mut reader = Reader::new();
    desk.waiting(1)
        .hand(&Thread::Main, Timestamp::now(), &mut reader)?;
    assert!(reader.got.is_empty(), "{:?}", reader.got);
    assert!(files()?.is_empty());
    Ok(())
}

/// Breaks: read the words of a step from an input that was cut, which is no document any more.
#[test]
fn a_long_step_keeps_its_name() {
    let input = format!(
        r#"{{"content":"{}","file_path":"/work/a.rs"}}"#,
        "a".repeat(20_001)
    );
    let about = About::Call {
        id: ToolUseId("toolu_1".to_owned()),
        tool: "Write".to_owned(),
        input,
        failed: false,
    };
    let asked = StepAsk::of(conversation(1), Thread::Main, about);
    assert_eq!(asked.known_as, "your Write `/work/a.rs`");
}

/// A finder that hears of the steps and looks for none.
#[derive(Default)]
struct Hears(Mutex<Vec<About>>);

impl Finder for Hears {
    fn is_on(&self) -> bool {
        true
    }

    fn came(&self, step: &Step) {
        self.0.lock().whole().push(step.about.clone());
    }

    fn command(&self, _: &Step, _: Timestamp) -> Result<Command<'static>, NoLook> {
        Err(NoLook::Off)
    }

    fn found(&self, _: &Step, _: &[u8]) -> Result<Found, Refusal> {
        Ok(Found::default())
    }
}

/// Breaks: tell the finder of a step only once its look begins, which never comes where a newer step takes its place.
#[test]
fn the_finder_hears_of_each_step_as_it_comes() -> Outcomes {
    let desk = Desk::open()?;
    let hears = Arc::new(Hears::default());
    let finder: Arc<dyn Finder> = Arc::<Hears>::clone(&hears);
    let looks = Looks::start(LooksAt {
        finder,
        ..desk.looks(String::new(), SOON)
    })?;
    let prompt = Step {
        about: About::Prompt("Now sweep.".to_owned()),
        ..step(1, "toolu_1")
    };
    for step in [prompt, step(1, "toolu_2")] {
        let about = step.about.clone();
        looks.add(step);
        assert_eq!(hears.0.lock().whole().last(), Some(&about));
    }
    Ok(())
}

/// A finder that is wrong in itself.
struct Panics;

impl Finder for Panics {
    fn is_on(&self) -> bool {
        true
    }

    fn command(&self, _: &Step, _: Timestamp) -> Result<Command<'static>, NoLook> {
        panic!("a finder that is wrong")
    }

    fn found(&self, _: &Step, _: &[u8]) -> Result<Found, Refusal> {
        Ok(Found::default())
    }
}

/// Breaks: let a panic end the thread of the looks, which a daemon has three of.
#[test]
fn a_look_that_panics_is_a_failed_one() -> Outcomes {
    let desk = Desk::open()?;
    desk.turn(None, true)?;
    let looks = LooksAt {
        finder: Arc::new(Panics),
        ..desk.looks(String::new(), SOON)
    };
    looks.looked(&step(1, "toolu_1"));
    assert_eq!(desk.logged()?[0].outcome, Outcome::Failed);
    Ok(())
}

/// The variable that tells the test below to be the daemon that dies, by its home.
const DIES: &str = "CO_TEST_LOOKS_HOME";

/// A program that a dead daemon left is ended by the next one. Breaks: keep its process in the daemon's memory alone; the `sleep`
/// then holds the pipe open for five minutes.
#[test]
fn a_look_outlives_no_daemon() -> Outcomes {
    if let Some(home) = env::var_os(DIES) {
        let home = PathBuf::from(home);
        let script = format!(
            "trap '' HUP PIPE; until ls '{}'/* > /dev/null 2>&1; do sleep 0.05; done; \
             exec 3>'{}'; echo begun >&3; sleep 300 & wait",
            home.join("memory-looks").display(),
            home.join("held").display()
        );
        let at = Home::at(&home);
        let looks = LooksAt {
            finder: Arc::new(Script(script)),
            switch: Arc::new(Switch::of(&at, &StoreId::of(&home)?)),
            running: LookPrograms::below(&home),
            home: at,
            within: Duration::from_secs(300),
        };
        looks.looked(&step(1, "toolu_1"));
        return Ok(());
    }
    let desk = Desk::open()?;
    desk.turn(None, true)?;
    let held = desk.pipe("held")?;
    let mut daemon = Process::new(env::current_exe()?)
        .args(["--exact", "finder::a_look_outlives_no_daemon"])
        .env(DIES, desk.home.path())
        .stdout(Stdio::null())
        .spawn()?;
    let (told, says) = mpsc::channel();
    thread::spawn(move || {
        let mut lines = BufReader::new(fs::File::open(&held)?);
        loop {
            let mut line = String::new();
            lines.read_line(&mut line)?;
            let is_end = line.is_empty();
            if told.send(line).is_err() || is_end {
                return io::Result::Ok(());
            }
        }
    });
    let begun = says.recv_timeout(SOON);
    daemon.kill()?;
    daemon.wait()?;
    assert_eq!(begun.as_deref(), Ok("begun\n"), "the program is not noted");

    let _next = Looks::start(desk.looks(String::new(), SOON))?;
    // Its end comes once nobody holds the pipe.
    let ended = says.recv_timeout(SOON);
    assert_eq!(ended.as_deref(), Ok(""), "the program outlives its daemon");
    Ok(())
}

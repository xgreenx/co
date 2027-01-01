//! The duty that has the texts of the memory described, with a model played by the test.

use std::{
    error::Error,
    fs,
    path::Path,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_cli::cmd::daemon::described::{
    Describes,
    Memories,
    Nearby,
};
use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    Home,
    RunError,
    Whole as _,
};
use co_ledger::decisions::KeptLedger;
use co_memory::{
    Backend,
    Model,
    SearchFiles,
    described::{
        Descriptions,
        Text,
        TextKind,
    },
};
use co_store::store::ReadStore;
use co_watch::duty::Duty as _;
use jiff::Timestamp;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const NOW: &str = "2026-12-20T10:00:00Z";

/// A claude that says the same of up to ten entries, and keeps the command line of each start.
struct Claude {
    started: Mutex<Vec<String>>,
    /// What each start costs.
    dollars: f64,
    how: How,
}

/// How a claude ends.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Answers,
    /// With an error in place of an answer.
    Refuses,
    /// Only once its time is over.
    Hangs,
}

impl Claude {
    fn new(dollars: f64, how: How) -> Arc<Claude> {
        Arc::new(Claude {
            started: Mutex::default(),
            dollars,
            how,
        })
    }
}

impl Claude {
    /// How often the program was started that makes the vectors.
    fn encodes(&self) -> usize {
        let started = self.started.lock().whole();
        let encodes = started
            .iter()
            .filter(|argv| argv.ends_with("memory encode"));
        encodes.count()
    }
}

impl Default for Claude {
    fn default() -> Claude {
        Claude {
            started: Mutex::default(),
            dollars: 0.25,
            how: How::Answers,
        }
    }
}

impl CommandRunner for Claude {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        self.started.lock().whole().push(command.argv().join(" "));
        if self.how == How::Hangs {
            return Err(RunError::Timeout {
                program: "claude".to_owned(),
                deadline: Duration::from_secs(150),
            });
        }
        let lines = (1..=10).map(|n| {
            format!(
                r#"{{\"n\":{n},\"holds\":\"standing\",\"known\":\"ours\",\"work\":\"baking\",\"when\":[\"Heating an oven\"],\"gist\":\"Heat it.\"}}"#
            )
        });
        let lines = lines.collect::<Vec<_>>().join("\\n");
        let printed = format!(
            r#"{{"is_error":{},"total_cost_usd":{},"result":"{lines}"}}"#,
            self.how == How::Refuses,
            self.dollars
        );
        Ok(Done {
            program: "claude".to_owned(),
            code: Some(0),
            signal: None,
            stdout: printed.into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// A company with six decisions, and one guide. One decision is over, one is of a task that stays with its members, and two are for
/// all with a question that stays there, whole or in part.
struct Bakery(TempDir);

impl Bakery {
    fn open(describes: bool) -> Outcome<Bakery> {
        let folder = tempfile::tempdir()?;
        let write = |name: &str, text: &str| -> Outcome {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().ok_or("a folder")?)?;
            Ok(fs::write(path, text)?)
        };
        let decision = |id: &str, words: &str, more: &str| {
            format!(
                r#"{{"v":1,"kind":"added","id":"{id}","at":"2026-12-01T10:00:00+00:00","said":"2026-12-01","words":"{words}","settles":"{words}","source":"chat:1"{more}}}"#
            ) + "\n"
        };
        let company = r#","reach":{"level":"company","ends":"replaced"}"#;
        let log = [
            decision("P-0001", "Heat the oven first.", company),
            decision("P-0002", "Hide the dough.", r#","task":"T-0008""#),
            decision("P-0003", "Sell on Monday.", company),
            decision(
                "P-0004",
                "Yes.",
                &format!(r#"{company},"task":"T-0008","question":{{"text":"Is the dough secret?"}}"#),
            ),
            decision(
                "P-0005",
                "No.",
                &format!(
                    r#"{company},"question":{{"text":"Shall rye bake longer?","kept":[{{"task":"T-0008","words":"rye"}}]}}"#
                ),
            ),
            r#"{"v":1,"kind":"ended","id":"P-0003","why":"sold","by":"manager","at":"2026-12-02T00:00:00+00:00"}"#.to_owned() + "\n",
        ];
        write("tasks/decisions/events.jsonl", &log.concat())?;
        write("build/notes.toml", "task = \"\"\nclosed = [\"T-0008\"]\n")?;
        write("build/recall.toml", "guides = [\"guide.md\"]\n")?;
        write(
            "build/memory.toml",
            &format!("only_way = false\ndescribes = {describes}\n"),
        )?;
        write("guide.md", "# The shop\n\n- Sweep the floor.\n")?;
        write(
            "docs/decisions.md",
            "# Rulings\n\n- **D-001 Ovens** are red.\n",
        )?;
        Ok(Bakery(folder))
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn duty(&self, claude: &Arc<Claude>) -> Describes {
        let store = Arc::new(ReadStore::folder(self.path().join("tasks")));
        Describes {
            nearby: Arc::new(Nearby {
                memories: Memories {
                    store: Arc::clone(&store),
                    ledger: Arc::new(KeptLedger::of(store)),
                    build: Build::at(self.path().join("build")),
                    home: Home::at(self.path()),
                },
                state: self.path().join("state"),
            }),
            runner: Arc::clone(claude) as _,
            left: false,
            encoded: None,
        }
    }

    /// Lays files where the search's model stands.
    fn holds_the_model(&self) -> Outcome {
        let model = self.path().join(".cache/co/memory/models");
        let model = model.join(Model::default().to_string());
        fs::create_dir_all(&model)?;
        for file in ["config.json", "tokenizer.json", "model.safetensors"] {
            fs::write(model.join(file), "{}")?;
        }
        Ok(())
    }

    fn descriptions(&self) -> Outcome<Descriptions> {
        let path = self.path().join("state").join(Descriptions::FILE);
        Ok(Descriptions::open(path)?)
    }
}

fn now() -> Outcome<Timestamp> {
    Ok(NOW.parse()?)
}

/// Breaks: bring a decision that is over; leave out the company's own texts, its rulings among them; or say of a text that stays with the members of a
/// task that all may read it, or hand it to one who is none.
#[test]
fn the_texts_are_those_that_stand_each_with_its_readers() -> Outcome {
    let bakery = Bakery::open(true)?;
    let duty = bakery.duty(&Arc::default());
    let texts = duty.nearby.memories.texts(now()?)?;
    let told: Vec<(&str, TextKind, Option<&str>)> = texts
        .iter()
        .map(|text| {
            let kept_by = text.kept_by.as_ref().map(|task| task.as_str());
            (text.id.as_str(), text.kind, kept_by)
        })
        .collect();
    assert_eq!(
        told,
        [
            ("P-0001", TextKind::Decision, None),
            ("P-0002", TextKind::Decision, Some("T-0008")),
            ("P-0004", TextKind::Decision, None),
            ("P-0005", TextKind::Decision, None),
            ("D-001", TextKind::Decision, None),
            ("guide.md:3", TextKind::Rule, None),
        ]
    );
    let rights = duty
        .nearby
        .memories
        .rights(&["local_stranger".to_owned()])?;
    let readable = texts.iter().filter(|text| rights.may_read(text));
    let ids: Vec<&str> = readable.map(|text| text.id.as_str()).collect();
    assert_eq!(ids, ["P-0001", "P-0004", "P-0005", "D-001", "guide.md:3"]);
    Ok(())
}

/// The skills are texts too, each section whole and with the file that holds it. Breaks: take a section apart; read another file of a
/// skill's folder; stop at a folder without one; or bring the same skill twice where the checkout is the home.
#[test]
fn the_company_s_skills_are_among_the_texts() -> Outcome {
    let bakery = Bakery::open(true)?;
    let skills = bakery.path().join(".claude/skills");
    for (file, text) in [
        (
            "ovens/SKILL.md",
            "---\nname: ovens\n---\n\n# Ovens\n\n- Heat slowly.\n- Watch it.\n",
        ),
        ("ovens/draft.md", "- Heat fast.\n"),
        ("empty/draft.md", "- Nothing yet.\n"),
    ] {
        let file = skills.join(file);
        fs::create_dir_all(file.parent().ok_or("a folder")?)?;
        fs::write(file, text)?;
    }
    let texts = bakery.duty(&Arc::default()).nearby.memories.texts(now()?)?;
    let of_skills = texts.iter().filter(|text| text.id.contains("skills"));
    let told: Vec<(&str, TextKind)> = of_skills
        .clone()
        .map(|text| (text.id.as_str(), text.kind))
        .collect();
    let file = ".claude/skills/ovens/SKILL.md";
    let ids = [format!("{file}:1"), format!("{file}:7")];
    assert_eq!(
        told,
        [(&*ids[0], TextKind::Rule), (&*ids[1], TextKind::Rule)]
    );
    let whole = Some(skills.canonicalize()?.join("ovens/SKILL.md"));
    for text in of_skills.clone() {
        assert_eq!(text.file, whole);
    }
    let words: Vec<&str> = of_skills.map(|text| text.words.as_str()).collect();
    assert_eq!(words[1], "Ovens\n- Heat slowly.\n- Watch it.");

    let home = tempfile::tempdir()?;
    let file = home.path().join(".claude/skills/doors/SKILL.md");
    fs::create_dir_all(file.parent().ok_or("a folder")?)?;
    fs::write(&file, "- Lock them.\n")?;
    let Nearby { memories, .. } = Arc::into_inner(bakery.duty(&Arc::default()).nearby)
        .ok_or("somebody else holds the texts")?;
    let memories = Memories {
        home: Home::at(home.path()),
        ..memories
    };
    let texts = memories.texts(now()?)?;
    let id = format!("{}:1", file.display());
    let of_home = texts.iter().find(|text| text.id == id).ok_or("no text")?;
    assert_eq!(of_home.file, Some(file.canonicalize()?));
    assert!(
        texts.iter().any(|text| text.id == ids[0]),
        "the checkout's too"
    );
    Ok(())
}

/// Breaks: give to all the question that a closed task's members were asked behind a decision for all, or the part of one that stays
/// with them.
#[test]
fn a_question_of_a_closed_task_stays_with_its_members() -> Outcome {
    let bakery = Bakery::open(true)?;
    let texts = bakery.duty(&Arc::default()).nearby.memories.texts(now()?)?;
    let words = |id: &str| {
        let text = texts.iter().find(|text| text.id == id);
        text.map(|text| text.words.clone()).ok_or("no such text")
    };
    assert_eq!(words("P-0004")?, "\"Yes.\"\nSettles: Yes.");
    let asked = words("P-0005")?;
    assert!(asked.contains("bake longer?"), "{asked}");
    assert!(!asked.contains("rye"), "{asked}");
    Ok(())
}

/// Breaks: start the model for a company that did not ask for it; ask about a text again that is described; or give the session a
/// tool.
#[test]
fn each_text_is_described_once_where_the_settings_say_so() -> Outcome {
    let claude = Arc::new(Claude::default());
    Bakery::open(false)?.duty(&claude).pass(&mut (), now()?)?;
    assert_eq!(*claude.started.lock().whole(), Vec::<String>::new());

    let bakery = Bakery::open(true)?;
    let mut duty = bakery.duty(&claude);
    for _ in 0..2 {
        duty.pass(&mut (), now()?)?;
    }
    let started = claude.started.lock().whole().clone();
    assert_eq!(started.len(), 2, "one for each group of readers");
    for argv in &started {
        assert!(argv.contains("--tools  --setting-sources"), "{argv}");
        assert!(argv.contains("--max-budget-usd 0.10"), "{argv}");
        assert!(!argv.contains("dough"), "a text in the arguments: {argv}");
    }
    let texts = duty.nearby.memories.texts(now()?)?;
    let described = bakery.descriptions()?;
    let when = |text: &Text| described.of(text).map(|known| known.when.clone());
    for text in &texts {
        assert_eq!(when(text), Some(vec!["Heating an oven".to_owned()]));
    }
    assert!((described.paid("2026-12-20".parse()?) - 0.5).abs() < 1e-9);
    Ok(())
}

/// Breaks: count a dead model against a text; or call a pass without an answer a good one.
#[test]
fn a_dead_model_delays_a_description() -> Outcome {
    let bakery = Bakery::open(true)?;
    let mut duty = bakery.duty(&Claude::new(0.0, How::Refuses));
    for _ in 0..5 {
        assert!(duty.pass(&mut (), now()?).is_err());
    }
    let texts = duty.nearby.memories.texts(now()?)?;
    assert_eq!(bakery.descriptions()?.lacking(&texts), 6);
    bakery.duty(&Arc::default()).pass(&mut (), now()?)?;
    assert_eq!(bakery.descriptions()?.lacking(&texts), 0);
    Ok(())
}

/// Breaks: pay without end for a text that the model refuses each time.
#[test]
fn a_paid_refusal_is_a_try_of_its_texts() -> Outcome {
    let bakery = Bakery::open(true)?;
    let claude = Claude::new(0.01, How::Refuses);
    let mut duty = bakery.duty(&claude);
    while duty.pass(&mut (), now()?).is_err() {
        assert!(claude.started.lock().whole().len() < 20, "it goes on");
    }
    // The six texts in two questions, then each alone twice.
    assert_eq!(claude.started.lock().whole().len(), 2 + 6 * 2);
    Ok(())
}

/// Breaks: ask all day long about texts whose question runs out of time.
#[test]
fn a_model_that_hangs_is_asked_three_times_a_day() -> Outcome {
    let bakery = Bakery::open(true)?;
    let claude = Claude::new(0.0, How::Hangs);
    let mut duty = bakery.duty(&claude);
    while duty.pass(&mut (), now()?).is_err() {
        assert!(claude.started.lock().whole().len() < 20, "it goes on");
    }
    let day = claude.started.lock().whole().len();
    assert_eq!(day, 2 + 6 * 2);
    assert!(duty.pass(&mut (), "2026-12-21T10:00:00Z".parse()?).is_err());
    assert!(claude.started.lock().whole().len() > day);
    Ok(())
}

/// Breaks: go on paying past the most of a day; or not at all the day after.
#[test]
fn a_day_costs_no_more_than_it_may() -> Outcome {
    let bakery = Bakery::open(true)?;
    let claude = Claude::new(3.0, How::Answers);
    let mut duty = bakery.duty(&claude);
    duty.pass(&mut (), now()?)?;
    assert_eq!(claude.started.lock().whole().len(), 2);
    fs::write(bakery.path().join("guide.md"), "- Lock the door.\n")?;
    duty.pass(&mut (), now()?)?;
    assert_eq!(claude.started.lock().whole().len(), 2);
    duty.pass(&mut (), "2026-12-21T10:00:00Z".parse()?)?;
    assert_eq!(claude.started.lock().whole().len(), 3);
    Ok(())
}

/// The vectors are made before anybody searches, by a program that gets the texts on its standard input. Breaks: make them in the
/// daemon; make them again at each pass; or start the program where the search's model is not there.
#[test]
fn another_program_makes_the_vectors_once() -> Outcome {
    let bakery = Bakery::open(true)?;
    let claude = Arc::new(Claude::default());
    let mut duty = bakery.duty(&claude);
    duty.pass(&mut (), now()?)?;
    assert_eq!(claude.encodes(), 0);

    bakery.holds_the_model()?;
    duty.pass(&mut (), now()?)?;
    assert_eq!(claude.encodes(), 1);
    let (home, state) = (Home::at(bakery.path()), bakery.path().join("state"));
    let folder = state.join("memory-vectors");
    fs::create_dir_all(&folder)?;
    let files = SearchFiles::of(Model::default(), &home, &folder);
    fs::write(files.vectors(Backend::HERE), "")?;
    duty.pass(&mut (), now()?)?;
    assert_eq!(claude.encodes(), 1);
    fs::write(bakery.path().join("guide.md"), "- Lock the door.\n")?;
    duty.pass(&mut (), now()?)?;
    assert_eq!(claude.encodes(), 2);
    fs::remove_file(files.vectors(Backend::HERE))?;
    duty.pass(&mut (), now()?)?;
    assert_eq!(claude.encodes(), 3);
    Ok(())
}

/// Breaks: leave a new store without vectors until its last question.
#[test]
fn a_new_store_has_vectors_before_its_last_question() -> Outcome {
    let bakery = Bakery::open(true)?;
    bakery.holds_the_model()?;
    let rules = (0..50).map(|n| format!("- Rule {n}.\n"));
    fs::write(bakery.path().join("guide.md"), rules.collect::<String>())?;
    let claude = Arc::new(Claude::default());
    let mut duty = bakery.duty(&claude);
    duty.pass(&mut (), now()?)?;
    assert!(duty.left);
    assert_eq!(claude.encodes(), 1);
    Ok(())
}

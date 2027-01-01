//! The duty that has the texts of the memory described, with a model played by the test.

use std::{
    error::Error,
    fs,
    path::Path,
    sync::{
        Arc,
        Mutex,
    },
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
    Model,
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
    /// It ends with an error in place of an answer.
    fails: bool,
}

impl Claude {
    fn new(dollars: f64, fails: bool) -> Arc<Claude> {
        Arc::new(Claude {
            started: Mutex::default(),
            dollars,
            fails,
        })
    }
}

impl Default for Claude {
    fn default() -> Claude {
        Claude {
            started: Mutex::default(),
            dollars: 0.25,
            fails: false,
        }
    }
}

impl CommandRunner for Claude {
    fn run(&self, command: &Command<'_>) -> Result<Done, RunError> {
        self.started.lock().whole().push(command.argv().join(" "));
        let lines = (1..=10).map(|n| {
            format!(
                r#"{{\"n\":{n},\"holds\":\"standing\",\"known\":\"ours\",\"work\":\"baking\",\"when\":[\"Heating an oven\"],\"gist\":\"Heat it.\"}}"#
            )
        });
        let lines = lines.collect::<Vec<_>>().join("\\n");
        let printed = format!(
            r#"{{"is_error":{},"total_cost_usd":{},"result":"{lines}"}}"#,
            self.fails, self.dollars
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

/// A company with four decisions, one of them over and one of a task that stays with its members, and one guide.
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
            r#"{"v":1,"kind":"ended","id":"P-0003","why":"sold","by":"manager","at":"2026-12-02T00:00:00+00:00"}"#.to_owned() + "\n",
        ];
        write("tasks/decisions/events.jsonl", &log.concat())?;
        write("build/notes.toml", "task = \"\"\nclosed = [\"T-0008\"]\n")?;
        write("build/recall.toml", "guides = [\"guide.md\", \"docs\"]\n")?;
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
                },
                home: Home::at(self.path()),
                state: self.path().join("state"),
            }),
            runner: Arc::clone(claude) as _,
            left: false,
            encoded: None,
        }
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
            ("guide.md:3", TextKind::Rule, None),
            ("D-001", TextKind::Decision, None),
        ]
    );
    let rights = duty
        .nearby
        .memories
        .rights(&["local_stranger".to_owned()])?;
    let readable = texts.iter().filter(|text| rights.may_read(text));
    let ids: Vec<&str> = readable.map(|text| text.id.as_str()).collect();
    assert_eq!(ids, ["P-0001", "guide.md:3", "D-001"]);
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
    let mut duty = bakery.duty(&Claude::new(0.0, true));
    for _ in 0..5 {
        assert!(duty.pass(&mut (), now()?).is_err());
    }
    let texts = duty.nearby.memories.texts(now()?)?;
    assert_eq!(bakery.descriptions()?.lacking(&texts), 4);
    bakery.duty(&Arc::default()).pass(&mut (), now()?)?;
    assert_eq!(bakery.descriptions()?.lacking(&texts), 0);
    Ok(())
}

/// Breaks: pay without end for a text that the model refuses each time.
#[test]
fn a_paid_refusal_is_a_try_of_its_texts() -> Outcome {
    let bakery = Bakery::open(true)?;
    let claude = Claude::new(0.01, true);
    let mut duty = bakery.duty(&claude);
    while duty.pass(&mut (), now()?).is_err() {
        assert!(claude.started.lock().whole().len() < 20, "it goes on");
    }
    // The four texts in two questions, then each alone twice.
    assert_eq!(claude.started.lock().whole().len(), 2 + 4 * 2);
    Ok(())
}

/// Breaks: go on paying past the most of a day; or not at all the day after.
#[test]
fn a_day_costs_no_more_than_it_may() -> Outcome {
    let bakery = Bakery::open(true)?;
    let claude = Claude::new(3.0, false);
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
    let encodes = |claude: &Claude| {
        let started = claude.started.lock().whole();
        let encodes = started
            .iter()
            .filter(|argv| argv.ends_with("memory encode"));
        encodes.count()
    };
    duty.pass(&mut (), now()?)?;
    assert_eq!(encodes(&claude), 0);

    let model = bakery.path().join(".cache/co/memory/models");
    let model = model.join(Model::default().to_string());
    fs::create_dir_all(&model)?;
    for file in ["config.json", "tokenizer.json", "model.safetensors"] {
        fs::write(model.join(file), "{}")?;
    }
    for _ in 0..2 {
        duty.pass(&mut (), now()?)?;
    }
    assert_eq!(encodes(&claude), 1);
    fs::write(bakery.path().join("guide.md"), "- Lock the door.\n")?;
    duty.pass(&mut (), now()?)?;
    assert_eq!(encodes(&claude), 2);
    Ok(())
}

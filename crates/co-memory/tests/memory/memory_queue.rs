//! The memory queue: a run writes each queued memory's facts with their triggers and stores them, once; a run that
//! stops after writing resumes without asking a model again; a memory a model failed on waits for the next run.

use std::cell::{Cell, RefCell};
use std::io;

use co_memory::{
    ChatError, ClaudeAnswer, ClaudeAsk, ClaudeRun, Fact, FactId, FactKind, FactScope, FactStore, FactStoreError, Facts,
    Memory, MemoryQueue, MemoryQueueError, Model, NewFact, Passage, Ran, Writer,
};
use jiff::Timestamp;
use serde::Serialize;
use tempfile::TempDir;

/// The model writing facts.
const OPUS: &str = "claude-opus-5-5";
/// The model writing triggers.
const HAIKU: &str = "claude-haiku-5-5";
/// What each call costs.
const CALL_USD: f64 = 0.25;

/// A fact as the facts model answers it.
#[derive(Clone, Serialize)]
struct Draft {
    kind: &'static str,
    text: &'static str,
    because: &'static str,
    decision: &'static str,
    about: Vec<&'static str>,
    lines: Vec<usize>,
}

/// The facts model's answer.
#[derive(Serialize)]
struct Drafts {
    facts: Vec<Draft>,
}

/// The triggers model's answer.
#[derive(Serialize)]
struct Triggers {
    triggers: Vec<&'static str>,
}

/// Claude models that answer from a script: the facts model with `drafts`, the triggers model with `triggers`; a
/// call to a model named in `failing` fails.
struct Scripted {
    drafts: Vec<Draft>,
    triggers: Vec<&'static str>,
    failing: Option<&'static str>,
    asked: RefCell<Vec<(String, String)>>,
}

impl Scripted {
    fn new(drafts: Vec<Draft>) -> Scripted {
        Scripted {
            drafts,
            triggers: vec!["  merging a PR with gh  ", "", "which account merges"],
            failing: None,
            asked: RefCell::new(Vec::new()),
        }
    }

    fn failing(model: &'static str) -> Scripted {
        Scripted {
            failing: Some(model),
            ..Scripted::new(vec![merges()])
        }
    }
}

impl ClaudeRun for Scripted {
    fn run(&self, ask: &ClaudeAsk<'_>) -> Result<ClaudeAnswer, ChatError> {
        let model = ask.model.as_str();
        self.asked.borrow_mut().push((model.to_owned(), ask.text.to_owned()));
        if self.failing == Some(model) {
            return Err(ChatError::Model(format!("{model} is out of credit")));
        }
        let output = match model {
            OPUS => serde_json::to_string(&Drafts {
                facts: self.drafts.clone(),
            }),
            _ => serde_json::to_string(&Triggers {
                triggers: self.triggers.clone(),
            }),
        }
        .expect("an answer");
        Ok(ClaudeAnswer {
            output: Some(output),
            usd: CALL_USD,
        })
    }
}

/// A store in memory, numbering facts from 9000 and keeping each fact as added; with `refusing` set, it refuses every
/// fact.
#[derive(Default)]
struct Store {
    facts: Vec<Fact>,
    added: Vec<NewFact>,
    refusing: Cell<bool>,
}

impl Facts for Store {
    fn fact(&self, id: FactId) -> Option<&Fact> {
        self.facts.iter().find(|fact| fact.id == id)
    }

    fn all(&self) -> Vec<&Fact> {
        self.facts.iter().collect()
    }
}

impl FactStore for Store {
    fn passages(&self) -> &[Passage] {
        &[]
    }

    fn triggers(&self) -> &[Passage] {
        &[]
    }

    fn add(&mut self, fact: NewFact) -> Result<Fact, FactStoreError> {
        if self.refusing.get() {
            return Err(FactStoreError::Io(io::Error::other("the store's disk is full")));
        }
        self.added.push(fact.clone());
        let stored = Fact {
            id: FactId(9000 + u32::try_from(self.facts.len()).expect("a few facts")),
            kind: fact.kind,
            text: fact.text,
            because: fact.because,
            at: None,
            decision: fact.decision,
            cites: fact.cites,
            load: None,
            scope: FactScope::default(),
        };
        self.facts.push(stored.clone());
        Ok(stored)
    }
}

/// A queue in a folder of its own.
struct Queue {
    queue: MemoryQueue,
    _home: TempDir,
}

/// No budget the tests reach.
const UNCAPPED: f64 = 100.0;

impl Queue {
    fn open() -> Queue {
        let home = tempfile::tempdir().expect("a home");
        Queue {
            queue: MemoryQueue::of(&home.path().join("memory")),
            _home: home,
        }
    }

    fn queue(&self, memory: Memory) -> bool {
        self.queue
            .queue(memory, Timestamp::from_second(1_797_638_400).expect("a time"))
            .expect("queued")
    }

    fn write(&self, claude: &dyn ClaudeRun, budget: f64) -> Ran {
        let writer = Writer {
            claude,
            facts: OPUS.parse::<Model>().expect("a model"),
            triggers: HAIKU.parse::<Model>().expect("a model"),
        };
        self.queue.write(&writer, budget).expect("a write run")
    }
}

/// A memory file at `source`: a frontmatter block naming the session that wrote it, then three lines, the last with
/// an email address.
fn memory_at(source: &str) -> Memory {
    Memory::of(
        source.to_owned(),
        "---\nname: merge\noriginSessionId: 0f0f0f0f-0000-4000-8000-000000000000\n---\n# Merge\n\
         The lead merges company PRs.\nAuthors send the merge line to ops@example.com.\n",
    )
}

fn memory() -> Memory {
    memory_at("~/.claude/skills/merge/SKILL.md")
}

/// The fact the memory holds, citing the file's lines 6 and 7.
fn merges() -> Draft {
    Draft {
        kind: "rule",
        text: "The lead merges company PRs on the author's merge line.",
        because: "",
        decision: "P-0047",
        about: vec!["lead-1", "company"],
        lines: vec![6, 7],
    }
}

#[test]
fn a_written_memory_stores_each_fact_with_its_cited_lines() {
    let queue = Queue::open();
    queue.queue(memory());
    let mut store = Store::default();

    let wrote = queue.write(&Scripted::new(vec![merges()]), UNCAPPED);
    let stored = queue.queue.store(&mut store).expect("a store run");

    assert_eq!((wrote.written, wrote.facts, wrote.usd), (1, 1, 2.0 * CALL_USD));
    assert_eq!((stored.stored, stored.facts), (1, 1));
    let fact = &store.facts[0];
    assert_eq!(
        (fact.kind, fact.decision.as_deref(), fact.because.as_deref()),
        (FactKind::Rule, Some("P-0047"), None)
    );
    let cites: Vec<_> = fact
        .cites
        .iter()
        .map(|c| (c.source.as_str(), c.line.as_deref()))
        .collect();
    assert_eq!(
        cites,
        [
            (
                "~/.claude/skills/merge/SKILL.md:6",
                Some("The lead merges company PRs.")
            ),
            (
                "~/.claude/skills/merge/SKILL.md:7",
                Some("Authors send the merge line to ops@example.com.")
            ),
        ]
    );
    let added = &store.added[0];
    assert_eq!(added.key, format!("{}/0", memory().key()));
    assert_eq!(added.about, ["lead-1", "company"]);
    assert_eq!(added.triggers, ["merging a PR with gh", "which account merges"]);
}

#[test]
fn the_facts_model_reads_the_files_numbered_lines_past_its_frontmatter_and_the_triggers_model_the_passage() {
    let queue = Queue::open();
    queue.queue(memory());
    let claude = Scripted::new(vec![merges()]);

    queue.write(&claude, UNCAPPED);

    let asked = claude.asked.borrow();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].0, OPUS);
    assert!(asked[0].1.ends_with(
        "=== ~/.claude/skills/merge/SKILL.md\n5|# Merge\n6|The lead merges company PRs.\n\
         7|Authors send the merge line to ops@example.com.\n"
    ));
    assert!(!asked[0].1.contains("originSessionId"));
    assert_eq!(asked[1].0, HAIKU);
    assert!(
        asked[1]
            .1
            .ends_with("MEMORY:\nThe lead merges company PRs on the author's merge line. About: lead-1, company.")
    );
}

#[test]
fn runs_after_the_first_ask_no_model_and_store_nothing() {
    let queue = Queue::open();
    queue.queue(memory());
    let mut store = Store::default();
    queue.write(&Scripted::new(vec![merges()]), UNCAPPED);
    queue.queue.store(&mut store).expect("a store run");

    let claude = Scripted::failing(OPUS);
    let wrote = queue.write(&claude, UNCAPPED);
    let stored = queue.queue.store(&mut store).expect("a second store run");

    assert_eq!((wrote.written, stored.stored, store.facts.len()), (0, 0, 1));
    assert!(claude.asked.borrow().is_empty());
}

#[test]
fn a_memory_queues_once_until_its_text_changes() {
    let queue = Queue::open();
    assert!(queue.queue(memory()));
    assert!(!queue.queue(memory()));

    let edited = Memory {
        text: format!("{}Merges wait for CI.\n", memory().text),
        ..memory()
    };
    assert!(queue.queue(edited));
}

#[test]
fn facts_a_store_refused_wait_for_the_next_store_run() {
    let queue = Queue::open();
    queue.queue(memory());
    queue.write(&Scripted::new(vec![merges()]), UNCAPPED);
    let mut store = Store::default();
    store.refusing.set(true);

    let refused = queue.queue.store(&mut store);
    assert!(matches!(refused, Err(MemoryQueueError::Store { .. })), "{refused:?}");

    store.refusing.set(false);
    let stored = queue.queue.store(&mut store).expect("the next store run");
    assert_eq!((stored.stored, store.facts.len()), (1, 1));
}

#[test]
fn a_memory_a_model_failed_on_waits_for_the_next_write_run() {
    let queue = Queue::open();
    queue.queue(memory());

    let wrote = queue.write(&Scripted::failing(HAIKU), UNCAPPED);
    assert_eq!((wrote.written, wrote.failed.len()), (0, 1));

    let wrote = queue.write(&Scripted::new(vec![merges()]), UNCAPPED);
    assert_eq!((wrote.written, wrote.facts), (1, 1));
}

#[test]
fn a_fact_citing_no_line_of_its_memory_is_left_out() {
    let queue = Queue::open();
    queue.queue(memory());
    let past_the_end = Draft {
        lines: vec![4, 8, 0],
        ..merges()
    };
    let claude = Scripted::new(vec![past_the_end, merges()]);

    let wrote = queue.write(&claude, UNCAPPED);

    assert_eq!((wrote.facts, claude.asked.borrow().len()), (1, 2));
}

#[test]
fn a_write_run_starts_no_memory_once_its_budget_is_spent() {
    let queue = Queue::open();
    queue.queue(memory_at("a.md"));
    queue.queue(memory_at("b.md"));

    let wrote = queue.write(&Scripted::new(vec![merges()]), 2.0 * CALL_USD);
    assert_eq!((wrote.written, wrote.usd), (1, 2.0 * CALL_USD));

    let wrote = queue.write(&Scripted::new(vec![merges()]), UNCAPPED);
    assert_eq!(wrote.written, 1);
}

/// A model that, while it answers, finds whether a store run of `queue` is refused.
struct Racing<'q> {
    queue: &'q MemoryQueue,
    scripted: Scripted,
    refused: Cell<bool>,
}

impl ClaudeRun for Racing<'_> {
    fn run(&self, ask: &ClaudeAsk<'_>) -> Result<ClaudeAnswer, ChatError> {
        let raced = self.queue.store(&mut Store::default());
        self.refused.set(matches!(raced, Err(MemoryQueueError::Busy { .. })));
        self.scripted.run(ask)
    }
}

#[test]
fn a_second_run_is_refused_while_one_holds_the_queue() {
    let queue = Queue::open();
    queue.queue(memory());
    let racing = Racing {
        queue: &queue.queue,
        scripted: Scripted::new(vec![merges()]),
        refused: Cell::new(false),
    };

    queue.write(&racing, UNCAPPED);

    assert!(racing.refused.get());
}

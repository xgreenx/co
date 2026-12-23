//! The curator's intake: a candidate queues when its text is not the one last queued of its source, as a
//! queued memory with its context (no stored key, times in RFC 3339 with `Z`), masked, under the file's lock; a
//! source's time and refs read only in the forms the curator serves; the memory folders hold only the listed projects'
//! files; `build/memory.toml` names the queue only while the intake is live.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use co_core::{Build, ConfigError};
use co_memory::{CuratorIntake, FactId, Memory, MemoryFile, MemoryFolders, MemoryKey, MemoryQueue, MemoryToml};
use co_memory::{FactLevel, Origin, OriginKind, SourceRef, SourceTime};
use jiff::Timestamp;
use serde::Deserialize;
use tempfile::TempDir;

/// When the tests queue.
const AT: &str = "2026-12-21T11:30:05.250Z";
/// A memory file's source.
const SOURCE: &str = "memory:-Users-someone-repo/merge-line.md";
/// How long a sender gets to show it waits on the lock.
const WAIT: Duration = Duration::from_millis(300);

/// A queued line as the curator reads it, every field named.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Queued {
    step: String,
    memory: Memory,
    at: Timestamp,
    context: Origin,
}

/// A curator's queue in a folder of its own, made on the first send.
struct Queue {
    _folder: TempDir,
    file: PathBuf,
    queue: MemoryQueue,
}

impl Queue {
    fn open() -> Queue {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("curator").join("queue.jsonl");
        Queue {
            _folder: folder,
            queue: MemoryQueue::at(file.clone()),
            file,
        }
    }

    /// Sends `text` of [`SOURCE`] as a member's memory file: whether it was queued.
    fn send(&self, text: &str) -> bool {
        self.send_from(SOURCE, text)
    }

    /// Sends `text` under the name `source`, resting on it when the curator reads it: whether it was queued.
    fn send_from(&self, source: &str, text: &str) -> bool {
        let origin = Origin::of(
            OriginKind::Memory,
            Some("dev-1".into()),
            said("2026-12-21T11:16:35Z"),
            source.parse::<SourceRef>().into_iter().collect(),
        );
        self.queue
            .propose(Memory::of(source.into(), text), origin, AT.parse().expect("a moment"))
            .expect("the queue writes")
    }

    /// The file's lines, each a queued memory.
    fn lines(&self) -> Vec<Queued> {
        fs::read_to_string(&self.file)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("a queued line"))
            .collect()
    }
}

/// `text` as a source's time.
fn said(text: &str) -> SourceTime {
    text.parse().expect("a source time")
}

/// The key the curator computes for `text` of [`SOURCE`].
fn key(text: &str) -> MemoryKey {
    Memory::of(SOURCE.into(), text).key()
}

/// A member's memory file queues as the line the curator reads: its memory, then `at` and `said` in RFC 3339 with `Z`
/// to the second, its context, no stored key, `revises` null on a first text. Break: a stored `key`, a fractional
/// `at`, a missing `context` field, or a `said` without its `Z`.
#[test]
fn a_candidate_queues_as_the_curator_s_line() {
    let queue = Queue::open();
    assert!(queue.send("Authors send the merge line.\n"));

    assert_eq!(
        fs::read_to_string(&queue.file).expect("the queue"),
        concat!(
            r#"{"step":"queued","memory":{"source":"memory:-Users-someone-repo/merge-line.md","skipped":0,"#,
            r#""text":"Authors send the merge line.\n"},"at":"2026-12-21T11:30:05Z","context":{"kind":"memory","#,
            r#""task":null,"turn":null,"who":"dev-1","said":"2026-12-21T11:16:35Z","#,
            r#""sources":["memory:-Users-someone-repo/merge-line.md"],"revises":null}}"#,
            "\n",
        )
    );
    let line = &queue.lines()[0];
    assert_eq!(line.step, "queued");
    assert_eq!(line.at, "2026-12-21T11:30:05Z".parse::<Timestamp>().expect("a moment"));
    assert_eq!(line.memory.text, "Authors send the merge line.\n");
    assert_eq!(line.context.said, said("2026-12-21T11:16:35Z"));
}

/// A member's proposal of knowledge writes its kind and the level its sender names, which read back as sent; a
/// candidate naming no level writes none, as above. Break: the level left out of the line, or written under another
/// word.
#[test]
fn a_proposal_s_kind_and_level_are_written() {
    let queue = Queue::open();
    let mut origin = Origin::of(
        OriginKind::Knowledge,
        Some("dev-1".into()),
        said("2026-12-21T11:16:35Z"),
        vec![],
    );
    origin.level = Some("repo".parse::<FactLevel>().expect("a level"));
    assert!(
        queue
            .queue
            .propose(
                Memory::of(
                    "propose:dev-1:2026-12-21T11:16:35Z".into(),
                    "Authors send the merge line.\n"
                ),
                origin,
                AT.parse().expect("a moment"),
            )
            .expect("the queue writes")
    );

    assert_eq!(
        fs::read_to_string(&queue.file).expect("the queue"),
        concat!(
            r#"{"step":"queued","memory":{"source":"propose:dev-1:2026-12-21T11:16:35Z","skipped":0,"#,
            r#""text":"Authors send the merge line.\n"},"at":"2026-12-21T11:30:05Z","context":{"kind":"knowledge","#,
            r#""task":null,"level":"repo","turn":null,"who":"dev-1","said":"2026-12-21T11:16:35Z","sources":[],"#,
            r#""revises":null}}"#,
            "\n",
        )
    );
    let line = &queue.lines()[0];
    assert_eq!(line.context.kind, OriginKind::Knowledge);
    assert_eq!(line.context.level, Some(FactLevel::Repo));
}

/// A source's text queues once while it stays the last queued; a new text of it queues again and revises the text
/// last queued, and a text restored after an edit queues again too. Break: queueing a text twice in a row, `revises`
/// naming the first text instead of the last, or a restored text left out.
#[test]
fn a_source_s_new_text_revises_the_last_one_queued() {
    let queue = Queue::open();
    assert!(queue.send("one\n"));
    assert!(!queue.send("one\n"));
    assert!(queue.send("two\n"));
    assert!(queue.send("one\n"));
    assert!(!queue.send("one\n"));

    let revises: Vec<Option<MemoryKey>> = queue.lines().into_iter().map(|line| line.context.revises).collect();
    assert_eq!(revises, [None, Some(key("one\n")), Some(key("two\n"))]);
}

/// A candidate's text loses keys, tokens and a URL's password before it queues, and keeps names, emails, logins and
/// addresses as they are written. Break: masking emails, or no URL's password.
#[test]
fn a_candidate_s_text_loses_its_secrets_alone() {
    let queue = Queue::open();
    let kept = "Ann Example, a.b@example.com, someone@devbox, root@10.1.2.3, host 10.0.0.12, v6 fe80:0:0:1::1, \
                0x4be1D30c4be1D30c4be1D30c4be1D30c4be1D30c, co verdict T-1 push:ada/company@main, \
                postgres://site_reader@db.example/x, {\"url\":\"redis://h:6379\",\"mail\":\"a@b.example\"}";
    let secrets = [
        ("key sk-ant-test", "key <secret>"),
        ("key gho_test1", "key <secret>"),
        ("header Bearer abc.def-123", "header Bearer <secret>"),
        (
            concat!("amqp://admin", ":hunter2@example.com/x"),
            "<secret>example.com/x",
        ),
        (concat!("rediss://", ":hunter2@10.0.0.12"), "<secret>10.0.0.12"),
        (
            concat!("postgres://u", ":p@ss1w0rd9*@db.example/x"),
            "<secret>db.example/x",
        ),
        (
            concat!("https://", "0a1b2c3d4e5f6a7b8c9d@host.example/x"),
            "<secret>host.example/x",
        ),
    ];
    let (written, masked): (Vec<_>, Vec<_>) = secrets.into_iter().unzip();
    queue.send(&format!("{kept}\n{}\n", written.join("\n")));

    assert_eq!(queue.lines()[0].memory.text, format!("{kept}\n{}\n", masked.join("\n")));
}

/// Two proposals, or two flags, one member sends in one second share their name, and each queues revising nothing; the
/// same text again under that name queues once. Break: the second revising the first, as a source's new text does.
#[test]
fn proposals_or_flags_sent_in_one_second_revise_nothing() {
    let queue = Queue::open();
    for named in ["propose:dev-1:2026-12-21T11:16:35Z", "flag:dev-1:2026-12-21T11:16:35Z"] {
        assert!(queue.send_from(named, "one\n"));
        assert!(queue.send_from(named, "two\n"));
        assert!(!queue.send_from(named, "two\n"));
    }

    let revises: Vec<Option<MemoryKey>> = queue.lines().into_iter().map(|line| line.context.revises).collect();
    assert_eq!(revises, [None, None, None, None]);
}

/// A session id is masked inside a session's name, never inside a longer hex run. Break: leaving `local_<uuid>`.
#[test]
fn a_session_id_is_masked_and_a_longer_hex_run_stays() {
    for (text, masked) in [
        (
            "session local_0f1e2d3c-4b5a-6978-8a9b-0c1d2e3f4a5b ended",
            "session local_<session> ended",
        ),
        (
            "run aa0f1e2d3c-4b5a-6978-8a9b-0c1d2e3f4a5b",
            "run aa0f1e2d3c-4b5a-6978-8a9b-0c1d2e3f4a5b",
        ),
    ] {
        assert_eq!(Memory::of(SOURCE.into(), text).text, masked);
    }
}

/// The curator's own `curated` lines in the queue's file leave a send working, and its text still queues once.
/// Break: a `curated` line refusing the file as no queue entry.
#[test]
fn the_curator_s_decisions_in_the_file_leave_sends_working() {
    let queue = Queue::open();
    queue.send("one\n");
    let curated = format!(
        r#"{{"step":"curated","key":{},"commit":"8cc1f2e","verdict":"keep","usd":0.4}}"#,
        serde_json::to_string(&key("one\n")).expect("a key")
    );
    let mut text = fs::read_to_string(&queue.file).expect("the queue");
    text.push_str(&format!("{curated}\n"));
    fs::write(&queue.file, text).expect("the curator's line");

    assert!(!queue.send("one\n"));
    assert!(queue.send("two\n"));
}

/// A send waits while another process holds the queue's file locked, as a curator does to read it or to append its
/// decision, and queues once the lock is let go. Break: a send that appends without the lock.
#[test]
fn a_send_waits_for_the_file_s_lock() {
    let queue = Queue::open();
    queue.send("one\n");
    let held = File::open(&queue.file).expect("the queue");
    held.lock().expect("the lock");

    let (done, finished) = mpsc::channel();
    let file = queue.file.clone();
    let sender = thread::spawn(move || {
        let queue = MemoryQueue::at(file);
        let source: SourceRef = SOURCE.parse().expect("a memory file");
        let origin = Origin::of(OriginKind::Memory, None, said("2026-12-21"), vec![source]);
        let queued = queue.propose(Memory::of(SOURCE.into(), "two\n"), origin, Timestamp::now());
        done.send(()).ok();
        queued.expect("the queue writes")
    });
    assert!(
        finished.recv_timeout(WAIT).is_err(),
        "the send did not wait for the lock"
    );
    assert_eq!(queue.lines().len(), 1);

    drop(held);
    assert!(sender.join().expect("the sender"));
    assert_eq!(queue.lines().len(), 2);
}

/// A source's time reads as the curator compares it: a day at its last second, a minute at its last second, a second
/// as it is, its `Z` optional, an RFC 3339 time with an offset in UTC cut to its second; anything else refuses.
/// Break: a day read as its midnight, or a minute with `Z` read as its first second.
#[test]
fn a_source_s_time_reads_at_its_last_second() {
    for (text, read) in [
        ("2026-12-21", "2026-12-21T23:59:59Z"),
        ("2026-12-21T11:16", "2026-12-21T11:16:59Z"),
        ("2026-12-21T11:16Z", "2026-12-21T11:16:59Z"),
        ("2026-12-21T11:16:35", "2026-12-21T11:16:35Z"),
        ("2026-12-21T11:16:35Z", "2026-12-21T11:16:35Z"),
        ("2026-12-21T13:16:35.900+02:00", "2026-12-21T11:16:35Z"),
    ] {
        assert_eq!(said(text).to_string(), read, "{text}");
    }
    for text in ["", "yesterday", "2026-12-32", "2026-12-21T25:00Z", "2026-12-21T11"] {
        assert!(text.parse::<SourceTime>().is_err(), "{text:?} read");
    }
}

/// A source reads back as written in each form the curator's `read` serves, and no other form reads. Break: a fact
/// read without its `F`, a lessons line 0, a memory path that leaves its folder, or a file that is no `.md`.
#[test]
fn a_source_reads_only_in_the_curator_s_forms() {
    for text in [
        "F148",
        "P-0005",
        "D-126",
        "T-0036/lessons.md:12",
        "memory:-Users-someone-repo/merge-line.md",
    ] {
        let source: SourceRef = text.parse().expect(text);
        assert_eq!(source.to_string(), text);
    }
    assert_eq!("F148".parse::<SourceRef>(), Ok(SourceRef::Fact(FactId(148))));
    for text in [
        "148",
        "F",
        "P-",
        "X-12",
        "T-0036/lessons.md:0",
        "T-x/lessons.md:3",
        "memory:../x.md",
        "memory:p/../x.md",
        "memory:p/x.txt",
        "memory:p",
    ] {
        assert!(text.parse::<SourceRef>().is_err(), "{text:?} read");
    }
}

/// A memory file is a `.md` file other than the index, straight in a Claude project's `memory` folder under the home.
/// Break: taking `MEMORY.md`, a file in a subfolder, or one outside the home's projects.
#[test]
fn a_memory_file_is_one_in_a_project_s_memory_folder() {
    let home = Path::new("/Users/someone");
    let memory = home.join(".claude/projects/-Users-someone-repo/memory");
    let file = memory.join("merge-line.md");
    assert_eq!(
        MemoryFile::at(home, &file),
        Some(MemoryFile {
            source: SourceRef::Memory {
                project: "-Users-someone-repo".into(),
                file: "merge-line.md".into(),
            },
            path: file,
        })
    );
    for path in [
        memory.join("MEMORY.md"),
        memory.join("old/merge-line.md"),
        memory.join("notes.txt"),
        home.join(".claude/projects/-Users-someone-repo/merge-line.md"),
        Path::new("/Users/other/.claude/projects/p/memory/x.md").to_owned(),
        memory.join("../memory/merge-line.md"),
    ] {
        assert_eq!(MemoryFile::at(home, &path), None, "{}", path.display());
    }
}

/// The intake's memory folders hold the listed projects' memory files only, each folder's by name, and a listed folder
/// not made yet holds none. Break: listing `MEMORY.md`, a subfolder's file or another project's, or refusing a folder
/// not made yet.
#[test]
fn the_memory_folders_hold_only_the_listed_projects_files() {
    let home = tempfile::tempdir().expect("a home");
    let projects = home.path().join(".claude/projects");
    let listed = projects.join("-listed/memory");
    let other = projects.join("-other/memory");
    for path in [
        listed.join("b.md"),
        listed.join("a.md"),
        listed.join("MEMORY.md"),
        listed.join("notes.txt"),
        listed.join("old/c.md"),
        other.join("d.md"),
    ] {
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
        fs::write(&path, "a memory\n").expect("the file");
    }
    let folders = MemoryFolders::of(home.path(), vec!["-unmade".into(), "-listed".into()]);

    let files = folders.files().expect("the folders list");
    let sources: Vec<String> = files.iter().map(|file| file.source.to_string()).collect();
    assert_eq!(sources, ["memory:-listed/a.md", "memory:-listed/b.md"]);
    assert!(files.iter().all(|file| folders.holds(file)));
    let unlisted = MemoryFile::at(home.path(), &other.join("d.md")).expect("a memory file");
    assert!(!folders.holds(&unlisted));
}

/// A build folder with a `memory.toml`.
struct Built {
    folder: TempDir,
}

impl Built {
    /// The folder whose `memory.toml` holds `intake`.
    fn with(intake: &str) -> Built {
        let folder = tempfile::tempdir().expect("a build");
        fs::write(folder.path().join("memory.toml"), intake).expect("memory.toml");
        Built { folder }
    }

    /// The curator's intake its `memory.toml` names under a home, none while it is off.
    fn intake(&self) -> Result<Option<CuratorIntake>, ConfigError> {
        MemoryToml::of(&Build::at(self.folder.path()))
            .expect("memory.toml reads")
            .intake(Path::new("/Users/someone"))
    }
}

/// The intake names its queue only while live; a live intake with no queue, or listing a project that is no folder
/// name, refuses, and no `[intake]` is off. Break: a queue while `live = false`, a live intake queueing into the home
/// itself, or a project reaching outside `~/.claude/projects`.
#[test]
fn the_intake_names_its_queue_only_while_live() {
    let table = |live: &str, queue: &str, project: &str| {
        Built::with(&format!(
            "[intake]\nlive = {live}\nqueue = \"{queue}\"\nprojects = [\"{project}\"]\n"
        ))
        .intake()
    };
    assert!(matches!(Built::with("").intake(), Ok(None)));
    assert!(matches!(table("false", "q.jsonl", "-repo"), Ok(None)));
    assert!(matches!(table("true", "q.jsonl", "-repo"), Ok(Some(_))));
    assert!(table("true", "", "-repo").is_err());
    for project in ["..", "a/b", ""] {
        assert!(table("true", "q.jsonl", project).is_err(), "{project:?}");
    }
}

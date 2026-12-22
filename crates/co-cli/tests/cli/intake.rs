//! The curator's intake from co's writers: with `build/memory.toml`'s `[intake]` live, `co memory propose`,
//! `co memory flag`, `co lessons`, `co decision add`, a session's write of a memory file and the memory-file sweep each
//! queue their candidate once, with what it came from, in the curator's queue under the home.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;

use clap::Parser;
use co_cli::cmd::hook::post::PostHook;
use co_cli::cmd::hook::rules::{ToolCall, ToolInput};
use co_cli::{Area, Company, Context};
use co_core::company::OWNER;
use co_core::daemon::{Reply, StoreId};
use co_core::{Build, Env, Home, Refusal, SystemClock};
use co_fixtures::tasks::TaskFolder;
use co_memory::{FactLevel, Memory, Origin, OriginKind, SourceRef, SourceTime};
use co_messages::queue::Item;
use jiff::Timestamp;
use serde::Deserialize;
use tempfile::TempDir;

/// The curator's queue under the home, as the test build's `memory.toml` names it.
const QUEUE: &str = "curator/queue.jsonl";
/// A test build's `memory.toml` with the intake live.
const LIVE: &str = "[intake]\nlive = true\n\
                    queue = \"curator/queue.jsonl\"\nprojects = [\"-tmp-repo\"]\n";
/// The PR a proposal came from.
const PR: &str = "https://github.com/ada/company/pull/9";
/// The name the staffed task gives the member `local_developer`.
const DEVELOPER: &str = "dry-developer";

/// A queued line as the curator reads it, every field named.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Queued {
    step: String,
    memory: Memory,
    at: Timestamp,
    context: Origin,
}

/// `co` words as the binary parses them.
#[derive(Parser)]
struct Words {
    #[command(subcommand)]
    area: Area,
}

/// A staffed task's company whose build has the curator's intake live, with a daemon naming no open item to anyone.
struct Live {
    folder: TaskFolder,
    home: TempDir,
    build: PathBuf,
    task: String,
}

impl Live {
    fn new() -> Live {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let home = tempfile::Builder::new()
            .prefix("co")
            .tempdir_in("/tmp")
            .expect("a short home");
        let build = folder.suite().root().join("build");
        fs::create_dir_all(&build).expect("a build folder");
        let shipped = Build::compiled();
        for entry in fs::read_dir(shipped.path())
            .expect("the shipped build")
            .map_while(Result::ok)
        {
            if entry.file_name() != "memory.toml" {
                symlink(entry.path(), build.join(entry.file_name())).expect("a shipped file");
            }
        }
        fs::write(build.join("memory.toml"), LIVE).expect("a live intake");
        let live = Live {
            folder,
            home,
            build,
            task,
        };
        live.daemon();
        live
    }

    /// A daemon at the store's socket that names no open item to every caller, for as long as the test runs.
    fn daemon(&self) {
        let id = StoreId::of(self.folder.root()).expect("the store's id");
        let path = Home::at(self.home.path()).daemon_socket(&id);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the socket's folder");
        let listener = UnixListener::bind(&path).expect("the socket binds");
        thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_ok() {
                    let reply = serde_json::to_string(&Reply::Answer(Vec::<Item>::new())).expect("a reply");
                    (&stream).write_all(format!("{reply}\n").as_bytes()).ok();
                }
            }
        });
    }

    /// The environment of the member `local_<key>` on this company's store and home.
    fn env(&self, key: &str) -> Env {
        Env(BTreeMap::from([
            (
                OsString::from("COMPANY_TASKS"),
                self.folder.root().as_os_str().to_owned(),
            ),
            (OsString::from("HOME"), self.home.path().as_os_str().to_owned()),
            (
                OsString::from("CLAUDE_CODE_HOST_SESSION_ID"),
                OsString::from(format!("local_{key}")),
            ),
        ]))
    }

    /// `co <words>` as the member `local_<key>`: what it printed, or co's refusal.
    fn co(&self, key: &str, words: &[&str]) -> Result<String, Refusal> {
        let line = [&["co"][..], words].concat();
        let parsed = Words::try_parse_from(&line).unwrap_or_else(|e| panic!("{line:?}: {e}"));
        let env = self.env(key);
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(&self.build), SystemClock),
            out: &mut out,
        };
        assert_eq!(ctx.run(parsed.area)?, ExitCode::SUCCESS);
        Ok(String::from_utf8(out).expect("text"))
    }

    /// The PostToolUse hook's answer to `tool` given `file`, as the member `local_<key>`.
    fn hook(&self, key: &str, tool: &str, file: &Path) {
        let call = ToolCall {
            tool_name: tool.into(),
            tool_input: ToolInput {
                file_path: Some(file.display().to_string()),
                ..ToolInput::default()
            },
            ..ToolCall::default()
        };
        let input = serde_json::to_string(&call).expect("the hook's input");
        let env = self.env(key);
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(&env, Build::at(&self.build), SystemClock),
            out: &mut out,
        };
        let answered = PostHook {}.answer(&mut ctx, &input);
        assert_eq!(answered, Ok(ExitCode::SUCCESS));
    }

    /// A file under the home holding `text`, for a `--body-file`.
    fn body(&self, name: &str, text: &str) -> String {
        let path = self.home.path().join(name);
        fs::write(&path, text).expect("a body file");
        path.to_str().expect("a UTF-8 path").to_owned()
    }

    /// The curator's queue's lines, each a queued memory; none while it is missing.
    fn queued(&self) -> Vec<Queued> {
        fs::read_to_string(self.home.path().join(QUEUE))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("a queued line"))
            .collect()
    }
}

/// `text` as a source the curator reads.
fn source(text: &str) -> SourceRef {
    text.parse().expect("a source")
}

/// A member's proposal queues with the context it names, its level included, under the member's name and the moment it
/// was sent, every source it cites kept as one it rests on. Break: `who` the session id, the level dropped, a cited
/// source taken as the proposal's own, or a cited source left out.
#[test]
fn a_proposal_queues_with_its_context() {
    let live = Live::new();
    let body = live.body("memory.txt", "Authors send the merge line.\n");
    let printed = live
        .co(
            "developer",
            &[
                "memory",
                "propose",
                "--kind",
                "knowledge",
                "--level",
                "repo",
                "--task",
                &live.task,
                "--turn",
                PR,
                "--source",
                "P-0094",
                "--source",
                "F148",
                "--body-file",
                &body,
            ],
        )
        .expect("the proposal queues");

    let queued = live.queued();
    assert_eq!(queued.len(), 1);
    let line = &queued[0];
    let named = format!("propose:{DEVELOPER}:{}", line.context.said);
    assert_eq!(printed, format!("sent {named} to the curator\n"));
    assert_eq!(line.step, "queued");
    assert_eq!(line.memory, Memory::of(named, "Authors send the merge line.\n"));
    assert_eq!(
        line.context,
        Origin {
            kind: OriginKind::Knowledge,
            task: Some(live.task.clone()),
            level: Some(FactLevel::Repo),
            turn: Some(PR.into()),
            who: Some(DEVELOPER.into()),
            said: SourceTime::from(line.at),
            sources: vec![source("P-0094"), source("F148")],
            revises: None,
        }
    );
}

/// A proposal or a flag is a candidate of its own: a proposal citing a decision, and a second member's flag of a
/// fact, revise nothing they rest on. Break: a proposal revising the decision it cites, or a flag revising another
/// member's flag of the same fact.
#[test]
fn a_proposal_or_flag_revises_nothing_it_rests_on() {
    let live = Live::new();
    live.co(
        "manager",
        &[
            "decision",
            "add",
            "--said",
            "2026-12-18",
            "--source",
            "a.md:1",
            "--settles",
            "a member merges its own PR",
            "--words",
            "Authors merge their own PRs.",
            "--task",
            &live.task,
            "--for",
            "company",
            "--ends",
            "replaced",
            "--replaces",
            "none",
        ],
    )
    .expect("the decision is recorded");
    let decision = live.queued()[0].memory.source.clone();
    let body = live.body("memory.txt", "Authors send the merge line.\n");
    live.co(
        "developer",
        &[
            "memory",
            "propose",
            "--kind",
            "knowledge",
            "--source",
            &decision,
            "--body-file",
            &body,
        ],
    )
    .expect("the proposal queues");
    live.co("developer", &["memory", "flag", "F148", "--reason", "D-116"])
        .expect("the fact is flagged");
    live.co("peer", &["memory", "flag", "F148", "--reason", "D-126"])
        .expect("the fact is flagged again");

    let queued = live.queued();
    assert_eq!(queued.len(), 4);
    for line in &queued {
        assert_eq!(line.context.revises, None, "{}", line.memory.source);
    }
    assert_eq!(queued[1].context.sources, [source(&decision)]);
    assert_eq!(queued[3].context.sources, [source("F148")]);
}

/// A proposal resting on no source the curator reads is named by its sender and the moment it was sent, and an empty
/// one refuses. Break: an empty `--body-file` queued, or a sourceless text keyed by its first line.
#[test]
fn a_proposal_with_no_source_is_named_by_its_sender() {
    let live = Live::new();
    let empty = live.body("empty.txt", "\n");
    let refused = live.co(
        "developer",
        &["memory", "propose", "--kind", "knowledge", "--body-file", &empty],
    );
    assert!(refused.is_err_and(|e| e.to_string().contains("no text")));

    let body = live.body("memory.txt", "Read the queue before a push.\n");
    let printed = live
        .co(
            "developer",
            &["memory", "propose", "--kind", "knowledge", "--body-file", &body],
        )
        .expect("the proposal queues");

    let queued = live.queued();
    assert_eq!(queued.len(), 1);
    let named = format!("propose:{DEVELOPER}:{}", queued[0].context.said);
    assert_eq!(printed, format!("sent {named} to the curator\n"));
    assert_eq!(queued[0].memory.source, named);
    assert!(queued[0].context.sources.is_empty());
}

/// A member proposes knowledge, a decision or a lesson: a memory file reaches the curator through its hook or the sweep
/// and a flag through `co memory flag`, so `--kind memory` and `--kind flag` refuse and queue nothing. Break: either
/// kind queued as a proposal.
#[test]
fn a_proposal_is_no_memory_file_or_flag() {
    let live = Live::new();
    let body = live.body("memory.txt", "Read the queue before a push.\n");
    for kind in ["memory", "flag"] {
        let refused = live.co(
            "developer",
            &["memory", "propose", "--kind", kind, "--body-file", &body],
        );
        assert!(
            refused.is_err_and(|e| e.to_string().contains("knowledge, decision or lesson")),
            "{kind}"
        );
    }
    assert!(live.queued().is_empty());
}

/// A flag reaches the curator beside the flag queue, named by its flagger and moment: a fact by its id, resting on
/// it, and other words resting on nothing. Break: a flag kept in the flag queue alone, a flagged fact taken as the
/// flag's own source, or words flagged as a source.
#[test]
fn a_flag_reaches_the_curator() {
    let live = Live::new();
    live.co(
        "developer",
        &["memory", "flag", "F148", "--reason", "D-116: commits are the owner's"],
    )
    .expect("the fact is flagged");
    live.co(
        "developer",
        &[
            "memory",
            "flag",
            "--text",
            "The bot authors commits.",
            "--reason",
            "D-116",
        ],
    )
    .expect("the words are flagged");

    let queued = live.queued();
    assert_eq!(queued.len(), 2);
    assert_eq!(
        queued[0].memory,
        Memory::of(
            format!("flag:{DEVELOPER}:{}", queued[0].context.said),
            "Flagged: F148\nReason: D-116: commits are the owner's"
        )
    );
    assert_eq!(queued[0].context.kind, OriginKind::Flag);
    assert_eq!(queued[0].context.who.as_deref(), Some(DEVELOPER));
    assert_eq!(queued[0].context.sources, [source("F148")]);

    let named = format!("flag:{DEVELOPER}:{}", queued[1].context.said);
    assert_eq!(
        queued[1].memory,
        Memory::of(named, "Flagged: \"The bot authors commits.\"\nReason: D-116")
    );
    assert!(queued[1].context.sources.is_empty());
}

/// Each lessons row `co lessons` writes reaches the curator as its trigger, lesson and evidence, its source the row's
/// line in the task's `lessons.md`; a `none` row and a row written before stay out. Break: a source line off by one,
/// a `none` row queued, or a rerun queueing its rows again.
#[test]
fn each_lessons_row_reaches_the_curator_at_its_line() {
    let live = Live::new();
    let rows = live.body(
        "rows.txt",
        "the gate refused a push | read the queue first | M-1\nthe build broke | run cargo first | M-2\n",
    );
    live.co("developer", &["lessons", &live.task, "--body-file", &rows])
        .expect("the rows are written");
    live.co("developer", &["lessons", &live.task, "--body-file", &rows])
        .expect("a rerun adds nothing");
    let none = live.body("none.txt", "none\n");
    live.co("peer", &["lessons", &live.task, "--body-file", &none])
        .expect("the none row is written");

    let file = live.folder.file(&live.task, "lessons.md");
    let row = |lesson: &str| {
        let at = file.lines().position(|line| line.contains(lesson)).expect("the row");
        source(&format!("{}/lessons.md:{}", live.task, at + 1))
    };
    let queued = live.queued();
    assert_eq!(queued.len(), 2);
    for (line, (lesson, text)) in queued.iter().zip([
        (
            "read the queue first",
            "Trigger: the gate refused a push\nLesson: read the queue first\nEvidence: M-1",
        ),
        (
            "run cargo first",
            "Trigger: the build broke\nLesson: run cargo first\nEvidence: M-2",
        ),
    ]) {
        assert_eq!(line.memory, Memory::of(row(lesson).to_string(), text));
        assert_eq!(
            line.context,
            Origin {
                kind: OriginKind::Lesson,
                task: Some(live.task.clone()),
                level: None,
                turn: None,
                who: Some(DEVELOPER.into()),
                said: SourceTime::from(line.at),
                sources: vec![row(lesson)],
                revises: None,
            }
        );
    }
}

/// A decision `co decision add` records reaches the curator in the owner's words, said at the last second of the day
/// they were said on, its turn the line that quotes them. Break: a day read at its midnight, or the decision sent
/// under the manager's name.
#[test]
fn a_decision_reaches_the_curator_in_the_owner_s_words() {
    let live = Live::new();
    let printed = live
        .co(
            "manager",
            &[
                "decision",
                "add",
                "--said",
                "2026-12-18",
                "--source",
                "a.md:1",
                "--settles",
                "a member merges its own PR",
                "--words",
                "Authors merge their own PRs.",
                "--task",
                &live.task,
                "--for",
                "company",
                "--ends",
                "replaced",
                "--replaces",
                "none",
            ],
        )
        .expect("the decision is recorded");

    let queued = live.queued();
    assert_eq!(queued.len(), 1);
    let id = queued[0].memory.source.clone();
    assert!(printed.starts_with(&format!("{id} ")), "{printed}");
    let text = format!("{id}, {OWNER}'s words: \"Authors merge their own PRs.\"\nSettles: a member merges its own PR");
    assert_eq!(queued[0].memory, Memory::of(id.clone(), &text));
    assert_eq!(
        queued[0].context,
        Origin {
            kind: OriginKind::Decision,
            task: Some(live.task.clone()),
            level: None,
            turn: Some("a.md:1".into()),
            who: Some(OWNER.into()),
            said: "2026-12-18T23:59:59Z".parse().expect("a source time"),
            sources: vec![source(&id)],
            revises: None,
        }
    );
}

/// A memory file a session writes reaches the curator as its text after the frontmatter, said when it was last
/// written; an unchanged file stays queued once, a changed one revises it, and a read, the index, a file outside a
/// memory folder, a file of a project `[intake]` does not list or a link sends nothing. Break: the hook sending on
/// Read, sending `MEMORY.md`, an unlisted project's file or a link's target, or dating the file by now.
#[test]
fn a_memory_file_a_session_writes_reaches_the_curator() {
    let live = Live::new();
    let memory = live.home.path().join(".claude/projects/-tmp-repo/memory");
    fs::create_dir_all(&memory).expect("a memory folder");
    let file = memory.join("merge-line.md");
    let written = |text: &str, at: &str| {
        fs::write(&file, text).expect("the memory file");
        let at: Timestamp = at.parse().expect("a moment");
        File::options()
            .write(true)
            .open(&file)
            .and_then(|opened| opened.set_modified(at.into()))
            .expect("its time");
    };

    let first = "---\nname: merge-line\n---\nAuthors send the merge line.\n";
    written(first, "2026-12-21T11:16:35.500Z");
    live.hook("developer", "Write", &file);
    live.hook("developer", "Edit", &file);
    fs::write(memory.join("MEMORY.md"), "- [Merge line](merge-line.md)\n").expect("the index");
    live.hook("developer", "Write", &memory.join("MEMORY.md"));
    let outside = live.home.path().join("notes.md");
    fs::write(&outside, "a note\n").expect("a file outside");
    live.hook("developer", "Write", &outside);
    let unlisted = live.home.path().join(".claude/projects/-tmp-other/memory/note.md");
    fs::create_dir_all(unlisted.parent().expect("a folder")).expect("another project's memory folder");
    fs::write(&unlisted, "a note\n").expect("another project's memory file");
    live.hook("developer", "Write", &unlisted);
    let link = memory.join("link.md");
    symlink(&outside, &link).expect("a link in the memory folder");
    live.hook("developer", "Write", &link);
    written(
        "---\nname: merge-line\n---\nAuthors merge their own PRs.\n",
        "2026-12-21T12:00:00Z",
    );
    live.hook("developer", "Read", &file);
    assert_eq!(live.queued().len(), 1, "a read sent the file's new text");
    live.hook("developer", "MultiEdit", &file);

    let queued = live.queued();
    assert_eq!(queued.len(), 2);
    let named = source("memory:-tmp-repo/merge-line.md");
    let sent = Memory::of(named.to_string(), first);
    assert_eq!(queued[0].memory, sent);
    assert_eq!(queued[0].memory.text, "Authors send the merge line.\n");
    assert_eq!(
        queued[0].context,
        Origin {
            kind: OriginKind::Memory,
            task: None,
            level: None,
            turn: None,
            who: Some(DEVELOPER.into()),
            said: "2026-12-21T11:16:35Z".parse().expect("a source time"),
            sources: vec![named],
            revises: None,
        }
    );
    assert_eq!(queued[1].context.revises, Some(sent.key()));
    assert_eq!(
        queued[1].context.said,
        "2026-12-21T12:00:00Z".parse().expect("a source time")
    );
}

/// The sweep sends each memory file of the listed projects whose text the queue did not last queue, written by any
/// tool, under the member who runs it; a rerun with nothing changed sends nothing. Break: the sweep sending the index,
/// an unlisted project's file, a link's target, or an unchanged file again.
#[test]
fn the_sweep_sends_the_memory_files_no_hook_saw() {
    let live = Live::new();
    let projects = live.home.path().join(".claude/projects");
    for (path, text) in [
        ("-tmp-repo/memory/b.md", "Read the queue before a push.\n"),
        (
            "-tmp-repo/memory/a.md",
            "---\nname: a\n---\nAuthors send the merge line.\n",
        ),
        ("-tmp-repo/memory/MEMORY.md", "- [A](a.md)\n"),
        ("-tmp-other/memory/c.md", "a note\n"),
    ] {
        let path = projects.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("a memory folder");
        fs::write(path, text).expect("a memory file");
    }
    symlink(
        projects.join("-tmp-other/memory/c.md"),
        projects.join("-tmp-repo/memory/c.md"),
    )
    .expect("a link in the memory folder");

    assert_eq!(
        live.co("developer", &["memory", "propose", "--memory-files"]),
        Ok("sent memory:-tmp-repo/a.md to the curator\nsent memory:-tmp-repo/b.md to the curator\n".into())
    );
    assert_eq!(
        live.co("developer", &["memory", "propose", "--memory-files"]),
        Ok("the curator's queue holds every memory file's text already\n".into())
    );

    let queued = live.queued();
    assert_eq!(queued.len(), 2);
    assert_eq!(
        queued[0].memory,
        Memory::of(
            "memory:-tmp-repo/a.md".into(),
            "---\nname: a\n---\nAuthors send the merge line.\n"
        )
    );
    assert_eq!(queued[0].context.kind, OriginKind::Memory);
    assert_eq!(queued[0].context.who.as_deref(), Some(DEVELOPER));
    assert_eq!(queued[0].context.sources, [source("memory:-tmp-repo/a.md")]);
}

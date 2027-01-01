//! A member in Kimi Code runs under `co harness run`: its turns are read from its session's `wire.jsonl`.

use std::{
    fs,
    os::unix::fs::symlink,
    path::PathBuf,
    process::Command,
};

use co_core::Presence;
use co_usage::{
    Ask,
    Document,
};
use serde::Serialize;

use crate::fixture::{
    Company,
    Counts as _,
    Log,
    co,
    standing,
};

/// A launcher's `record.json`, by the field the tally reads.
#[derive(Serialize)]
struct Record {
    busy: bool,
}

/// A standing member of the red team, whose role is on a company brief.
struct RedTeam {
    company: Company,
    ask: Ask,
}

impl RedTeam {
    fn new() -> RedTeam {
        let company = Company::new();
        company.roles("[role.red-team]\nbrief = \"build/briefs/red-team.md\"\n");
        let mut ask = co();
        ask.staff = Some(vec![standing("local_ruby-1", "red-team")]);
        RedTeam { company, ask }
    }

    /// The Kimi Code sessions folder of the member's launcher.
    fn sessions(&self) -> PathBuf {
        self.company
            .launcher("ruby-1")
            .join("state/.kimi-code/sessions/wd_ruby-1_0")
    }

    /// Session `session`'s main agent's wire.
    fn wire(&self, session: &str) -> Log {
        Log(self.sessions().join(session).join("agents/main/wire.jsonl"))
    }

    /// Writes the data file `name` as session `session_a`'s wire.
    fn logged(&self, name: &str) -> Log {
        let wire = self.wire("session_a");
        self.company.copy(name, &wire.0);
        wire
    }

    fn answer(&self) -> Document {
        self.company.answer(&self.ask)
    }

    /// The task's total cost.
    fn usd(&self) -> f64 {
        self.answer().tasks["T-0003"].total.usd
    }
}

/// The data file `name`'s bytes.
fn data(name: &str) -> Vec<u8> {
    fs::read(Company::data(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn near(found: f64, expected: f64) {
    assert!(
        (found - expected).abs() < 5e-5,
        "{found} against {expected}"
    );
}

#[test]
fn a_recorded_turn_costs_its_known_total_on_the_task_its_inbox_read_names() {
    let red = RedTeam::new();
    // A turn as a wire logs it, with the usage of each of its four steps.
    red.logged("kimi-turn.jsonl");
    let document = red.answer();
    let tokens = &document.tasks["T-0003"].members["local_ruby-1"].tokens;
    // 900 input at $2, 1,201,300 cache reads at $0.20 and 400 output at $10 per million.
    assert_eq!(
        (tokens.input, tokens.cache_read, tokens.output),
        (900, 1_201_300, 400)
    );
    near(tokens.usd, 0.2461);
    assert_eq!(
        document.days.into_iter().collect::<Vec<_>>(),
        vec![("2026-11-01".to_owned(), 0.2461)]
    );
    assert_eq!(
        document.live["local_ruby-1"].focus,
        vec!["T-0003".to_owned()]
    );
    // The member holds no seat on the task, and its role is on a company brief: the spend is the red
    // team's, not a review.
    assert_eq!(
        document.tasks["T-0003"].kinds.keys().collect::<Vec<_>>(),
        vec!["red-team"]
    );
}

#[test]
fn a_renamed_member_is_read_from_the_launcher_of_its_name() {
    // The launcher's folder is named as the member is now; its session keeps the name it was hired under.
    let mut red = RedTeam::new();
    if let Some(staff) = red.ask.staff.as_mut() {
        staff[0].name = "ruby-2".to_owned();
    }
    let wire = red
        .company
        .launcher("ruby-2")
        .join("state/.kimi-code/sessions/wd_red-2_0/session_a/agents/main/wire.jsonl");
    red.company.copy("kimi-turn.jsonl", &wire);
    assert_eq!(red.answer().member_input("T-0003", "local_ruby-1"), 900);
}

#[test]
fn with_no_roles_file_a_standing_member_off_the_task_reviews() {
    let red = RedTeam::new();
    fs::remove_file(red.company.places().build.path().join("roles.toml"))
        .unwrap_or_else(|e| panic!("{e}"));
    red.logged("kimi-turn.jsonl");
    assert_eq!(
        red.answer().tasks["T-0003"]
            .kinds
            .keys()
            .collect::<Vec<_>>(),
        vec!["review"]
    );
}

#[test]
fn a_turn_ends_at_its_last_record_after_one_on_a_whole_second() {
    // Kimi's stamps read `…:01Z` on a whole second and `…:01.900000Z` otherwise, and as text the first sorts
    // after the second, so an order by text would end the turn at its whole-second record.
    let red = RedTeam::new();
    red.logged("kimi-whole-second.jsonl");
    let live = &red.answer().live["local_ruby-1"];
    assert_eq!(live.since.as_deref(), Some("2026-11-01T12:00:01.9Z"));
}

#[test]
fn a_compaction_counts_and_a_line_still_being_written_waits() {
    let red = RedTeam::new();
    let wire = red.logged("kimi-turn.jsonl");
    wire.append_bytes(&data("kimi-compaction.jsonl"));
    wire.append_bytes(&data("kimi-writing.txt"));
    near(red.usd(), 0.24606 + 2.00);
}

#[test]
fn a_kimi_member_mid_turn_reads_the_running_turns_tasks() {
    // Kimi's wire logs a turn from its prompt, so the board reads the running turn's tasks there.
    let mut red = RedTeam::new();
    red.logged("kimi-turn.jsonl");
    let record =
        serde_json::to_string(&Record { busy: true }).unwrap_or_else(|e| panic!("{e}"));
    fs::write(red.company.launcher("ruby-1").join("record.json"), record)
        .unwrap_or_else(|e| panic!("{e}"));
    if let Some(staff) = red.ask.staff.as_mut() {
        staff[0].state = Presence::Working;
    }
    let live = &red.answer().live["local_ruby-1"];
    assert_eq!((live.busy, &live.focus), (true, &vec!["T-0003".to_owned()]));
}

/// Break: open the log by its path, and a link in the place of a folder above it has another file counted.
#[test]
fn a_log_behind_a_link_in_the_place_of_a_folder_counts_nothing() {
    let red = RedTeam::new();
    red.logged("kimi-turn.jsonl");
    let sessions = red.sessions();
    let moved = red.company.launcher("ruby-1").join("moved");
    fs::rename(&sessions, &moved).unwrap_or_else(|e| panic!("{e}"));
    symlink(&moved, &sessions).unwrap_or_else(|e| panic!("{e}"));
    assert!(!red.answer().tasks.contains_key("T-0003"));
}

#[test]
fn a_malformed_record_counts_nothing_and_the_records_around_it_still_count() {
    // A wire line of another shape, hand-written or from a Kimi Code release: text and negative counts,
    // a 400-digit count, prompts of other shapes, a time of 1e20, NaN, infinity and -1e18.
    let red = RedTeam::new();
    red.logged("kimi-malformed.jsonl");
    let document = red.answer();
    let tokens = &document.tasks["T-0003"].members["local_ruby-1"].tokens;
    assert_eq!(
        (tokens.input, tokens.cache_read, tokens.output),
        (900, 1_201_300, 400)
    );
    assert!(!document.tasks.contains_key("T-0001"));
}

#[test]
fn a_line_no_parser_reads_counts_nothing_and_the_next_line_still_counts() {
    // The member's sandbox writes its wire: a deeply nested line and a byte that is no UTF-8.
    let red = RedTeam::new();
    let wire = red.logged("kimi-turn.jsonl");
    let mut bytes = b"[".repeat(200_000);
    bytes.extend_from_slice(b"\n{\"type\": \"\xff\"}\n");
    wire.append_bytes(&bytes);
    wire.append_bytes(&data("kimi-later.jsonl"));
    near(red.usd(), 0.24606 + 2.00);
}

impl RedTeam {
    /// Sessions `session_c`, `session_d` and `session_e`'s wires as a FIFO, a link to `linked` and a dangling link.
    fn odd_logs(&self, linked: PathBuf) {
        let make = |session: &str| {
            let path = self.wire(session).0;
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder).unwrap_or_else(|e| panic!("{e}"));
            }
            path
        };
        let fifo = make("session_c");
        let made = Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap_or_else(|e| panic!("mkfifo: {e}"));
        assert!(made.success(), "mkfifo {}", fifo.display());
        symlink(linked, make("session_d")).unwrap_or_else(|e| panic!("{e}"));
        symlink(self.sessions().join("nowhere"), make("session_e"))
            .unwrap_or_else(|e| panic!("{e}"));
    }
}

#[test]
fn a_log_name_on_a_fifo_or_a_link_reads_as_empty() {
    // The member's sandbox can leave a FIFO, a link to a device or a dangling link under a log's name.
    let red = RedTeam::new();
    let good = red.wire("session_b");
    red.company.copy("kimi-turn.jsonl", &good.0);
    red.odd_logs(PathBuf::from("/dev/zero"));
    near(red.usd(), 0.2461);
}

#[test]
fn a_link_or_fifo_is_no_log_left_to_read() {
    // A link to a wire is no wire of its own, and nothing under a link or a FIFO is pending.
    let red = RedTeam::new();
    let wire = red.logged("kimi-turn.jsonl");
    red.odd_logs(wire.0);
    let document = red.answer();
    assert_eq!(document.pending, 0);
    near(document.tasks["T-0003"].total.usd, 0.2461);
}

#[test]
fn requests_before_any_prompt_count_for_no_task() {
    let red = RedTeam::new();
    red.logged("kimi-early.jsonl");
    let document = red.answer();
    assert!(document.tasks.is_empty());
    near(document.untied["local_ruby-1"].usd, 2.00);
}

//! The safeguard stops duty: what each pass tells of the stops in a member's transcript, and to whom.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    path::PathBuf,
};

use co_messages::messages::record::Wake;
use co_session::transcript::Transcript;
use co_watch::{
    duty::{
        Duty,
        Tell,
    },
    safeguards::{
        Row,
        Safeguards,
        SafeguardsTold,
        Staffed,
    },
};
use jiff::Timestamp;
use serde::Serialize;
use tempfile::TempDir;

const MEMBER: &str = "dev-1";
const OPUS_6: &str = "claude-opus-5-6";
const OPUS_5: &str = "claude-opus-5-5";
/// The words of a question the safeguards refused, which no note may repeat.
const QUESTION: &str = "the words of the refused question";
const UNANSWERED: &str = "dev-1: Claude Code's safeguards refused an answer of claude-opus-5-6 at 2026-12-22 10:02 UTC \
                          (open rows: T-0071 Stopnote); claude-opus-5-6's retry was refused too, and the turn ended \
                          unanswered. The question is not sent again, nor given to another member in other words.";

/// One transcript line as Claude Code writes it; absent fields are left out.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: &'static str,
    uuid: String,
    timestamp: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_api_error_message: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refusing_model: Option<&'static str>,
    message: Message,
}

#[derive(Serialize)]
struct Message {
    id: String,
    model: &'static str,
    stop_reason: &'static str,
    content: String,
}

impl Line {
    /// `model`'s answer `id` at `at`, ended as `stop` says.
    fn answer(id: &str, model: &'static str, stop: &'static str, at: &str) -> Line {
        Line {
            kind: "assistant",
            uuid: format!("u-{id}"),
            timestamp: at.to_owned(),
            is_api_error_message: None,
            refusing_model: None,
            message: Message {
                id: id.to_owned(),
                model,
                stop_reason: stop,
                content: QUESTION.to_owned(),
            },
        }
    }

    /// Claude Code's own line at `at` when the safeguards refuse `model`'s retry too.
    fn refused_again(id: &str, model: &'static str, at: &str) -> Line {
        Line {
            is_api_error_message: Some(true),
            refusing_model: Some(model),
            ..Line::answer(id, "<synthetic>", "refusal", at)
        }
    }
}

/// One member's current transcript in a temporary folder, by its file name, and the open rows it owns.
struct Member {
    folder: TempDir,
    file: &'static str,
    rows: Vec<Row>,
}

impl Member {
    fn owning(rows: &[(&str, &str, &str)]) -> Member {
        Member {
            folder: tempfile::tempdir().expect("a temporary folder"),
            file: "session.jsonl",
            rows: rows
                .iter()
                .map(|(task, row, lead)| Row {
                    task: (*task).to_owned(),
                    row: (*row).to_owned(),
                    lead: (*lead).to_owned(),
                })
                .collect(),
        }
    }

    fn path(&self) -> PathBuf {
        self.folder.path().join(self.file)
    }

    /// Writes the transcript anew as another file under the same path, as a copy of the same lines.
    fn anew(&self) {
        let copy = self.folder.path().join("copy.jsonl");
        fs::copy(self.path(), &copy).expect("a copy");
        fs::rename(&copy, self.path()).expect("the copy in place");
    }

    /// Appends `lines` to the transcript.
    fn write(&self, lines: &[Line]) {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path())
            .expect("the transcript");
        for line in lines {
            writeln!(file, "{}", serde_json::to_string(line).expect("a line"))
                .expect("a written line");
        }
    }
}

impl Staffed for Member {
    fn transcripts(&self) -> Vec<(String, Transcript)> {
        vec![(MEMBER.to_owned(), Transcript::at(self.path()))]
    }

    fn rows(&self, _: &str) -> Vec<Row> {
        self.rows.clone()
    }
}

/// The duty over one member, and the record it keeps between passes.
struct Watch {
    duty: Safeguards<Member>,
    told: SafeguardsTold,
}

impl Watch {
    /// The duty over a member owning `rows`, as (task, row, lead), after a first pass at 09:59 over its transcript as
    /// `lines` leave it, which tells nothing.
    fn over(rows: &[(&str, &str, &str)], lines: &[Line]) -> Watch {
        let member = Member::owning(rows);
        member.write(lines);
        let mut watch = Watch {
            duty: Safeguards { staff: member },
            told: SafeguardsTold::default(),
        };
        assert_eq!(watch.pass("2026-12-22T09:59:00Z"), []);
        watch
    }

    /// The duty over a member owning row Stopnote of a task lead-2 runs.
    fn stopnote(lines: &[Line]) -> Watch {
        Watch::over(&[("T-0071", "Stopnote", "lead-2")], lines)
    }

    /// What a pass at `at` tells.
    fn pass(&mut self, at: &str) -> Vec<Tell> {
        let now: Timestamp = at.parse().expect("a time");
        let Ok(tells) = self.duty.pass(&mut self.told, now);
        tells
    }

    /// The addresses of what a pass at `at` tells.
    fn heard(&mut self, at: &str) -> Vec<String> {
        self.pass(at).into_iter().map(|tell| tell.address).collect()
    }
}

#[test]
fn the_first_pass_records_the_stops_it_finds_and_tells_none() {
    let mut watch = Watch::stopnote(&[
        Line::answer("msg_1", OPUS_6, "refusal", "2026-12-22T09:50:00Z"),
        Line::refused_again("syn_1", OPUS_6, "2026-12-22T09:55:00Z"),
    ]);
    watch.duty.staff.write(&[
        Line::answer("msg_2", OPUS_6, "refusal", "2026-12-22T10:02:00Z"),
        Line::refused_again("syn_2", OPUS_6, "2026-12-22T10:03:00Z"),
    ]);
    assert_eq!(
        watch.pass("2026-12-22T10:04:00Z"),
        [Tell::notice("lead-2", UNANSWERED, Wake::Now)]
    );
}

#[test]
fn a_refusal_in_one_pass_and_its_end_in_the_next_tell_one_note() {
    let mut watch = Watch::stopnote(&[]);
    watch.duty.staff.write(&[Line::answer(
        "msg_2",
        OPUS_6,
        "refusal",
        "2026-12-22T10:02:00Z",
    )]);
    assert_eq!(watch.pass("2026-12-22T10:03:00Z"), []);
    watch.duty.staff.write(&[Line::refused_again(
        "syn_2",
        OPUS_6,
        "2026-12-22T10:07:00Z",
    )]);
    assert_eq!(
        watch.pass("2026-12-22T10:08:00Z"),
        [Tell::notice("lead-2", UNANSWERED, Wake::Now)]
    );
    assert_eq!(watch.pass("2026-12-22T10:09:00Z"), []);
}

#[test]
fn a_refusal_the_same_model_answers_after_tells_nothing() {
    let mut watch = Watch::stopnote(&[]);
    watch.duty.staff.write(&[
        Line::answer("msg_2", OPUS_6, "refusal", "2026-12-22T10:02:00Z"),
        Line::answer("msg_3", OPUS_6, "end_turn", "2026-12-22T10:03:00Z"),
    ]);
    assert_eq!(watch.pass("2026-12-22T10:04:00Z"), []);
}

#[test]
fn a_switch_to_another_model_names_both() {
    let mut watch = Watch::stopnote(&[]);
    watch.duty.staff.write(&[
        Line::answer("msg_2", OPUS_6, "refusal", "2026-12-22T10:02:00Z"),
        Line::answer("msg_3", OPUS_5, "tool_use", "2026-12-22T10:02:30Z"),
    ]);
    let texts: Vec<String> = watch
        .pass("2026-12-22T10:04:00Z")
        .into_iter()
        .map(|tell| tell.text)
        .collect();
    assert_eq!(
        texts,
        [
            "dev-1: Claude Code's safeguards refused an answer of claude-opus-5-6 at 2026-12-22 10:02 UTC (open rows: \
          T-0071 Stopnote); Claude Code went on with claude-opus-5-5 in place of claude-opus-5-6. The question is not \
          sent again, nor given to another member in other words."
        ]
    );
}

#[test]
fn a_second_daemon_over_the_saved_record_tells_nothing_again() {
    let mut watch = Watch::stopnote(&[]);
    watch.duty.staff.write(&[
        Line::answer("msg_2", OPUS_6, "refusal", "2026-12-22T10:02:00Z"),
        Line::refused_again("syn_2", OPUS_6, "2026-12-22T10:03:00Z"),
    ]);
    assert_eq!(watch.heard("2026-12-22T10:04:00Z"), ["lead-2"]);
    let mut again = Watch {
        duty: Safeguards {
            staff: watch.duty.staff,
        },
        told: watch.told,
    };
    assert_eq!(again.pass("2026-12-22T10:05:00Z"), []);
}

#[test]
fn a_transcript_written_anew_tells_its_stops_nothing_again() {
    let mut watch = Watch::stopnote(&[]);
    watch.duty.staff.write(&[
        Line::answer("msg_2", OPUS_6, "refusal", "2026-12-22T10:02:00Z"),
        Line::refused_again("syn_2", OPUS_6, "2026-12-22T10:03:00Z"),
    ]);
    assert_eq!(watch.heard("2026-12-22T10:04:00Z"), ["lead-2"]);
    watch.duty.staff.anew();
    assert_eq!(watch.pass("2026-12-22T10:05:00Z"), []);
}

/// A conversation the member runs anew after the first pass, such as a resumed one holding its old lines, tells only
/// the stops dated since the last pass.
#[test]
fn a_transcript_first_met_after_the_first_pass_tells_only_stops_since_the_last() {
    let mut watch = Watch::stopnote(&[]);
    watch.duty.staff.file = "resumed.jsonl";
    watch.duty.staff.write(&[
        Line::answer("msg_1", OPUS_6, "refusal", "2026-12-22T09:50:00Z"),
        Line::refused_again("syn_1", OPUS_6, "2026-12-22T09:55:00Z"),
        Line::answer("msg_2", OPUS_6, "refusal", "2026-12-22T10:02:00Z"),
        Line::refused_again("syn_2", OPUS_6, "2026-12-22T10:03:00Z"),
    ]);
    assert_eq!(
        watch.pass("2026-12-22T10:04:00Z"),
        [Tell::notice("lead-2", UNANSWERED, Wake::Now)]
    );
}

#[test]
fn each_lead_hears_and_the_manager_in_place_of_the_member_itself() {
    for (rows, heard) in [
        (
            vec![("T-0071", "Stopnote", "lead-2"), ("T-0036", "SL", "lead-1")],
            vec!["lead-1", "lead-2"],
        ),
        (vec![("T-0071", "Stopnote", MEMBER)], vec!["manager"]),
        (vec![], vec!["manager"]),
    ] {
        let mut watch = Watch::over(&rows, &[]);
        watch.duty.staff.write(&[
            Line::answer("msg_2", OPUS_6, "refusal", "2026-12-22T10:02:00Z"),
            Line::refused_again("syn_2", OPUS_6, "2026-12-22T10:03:00Z"),
        ]);
        let tells = watch.pass("2026-12-22T10:04:00Z");
        let addresses: Vec<&str> =
            tells.iter().map(|tell| tell.address.as_str()).collect();
        assert_eq!(addresses, heard);
        assert!(
            tells
                .iter()
                .all(|tell| tell.notice && !tell.text.contains(QUESTION))
        );
    }
}

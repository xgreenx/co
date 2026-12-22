use std::fs;

use jiff::{SignedDuration, Timestamp};

use co_session::session::SessionId;
use co_session::transcript::Transcript;

use crate::fixture::{Line, Transcripts};

/// The time of the line a context test reads from: a day after the fixture's own lines.
const SINCE: &str = "2026-11-03T00:00:00Z";

/// A compaction line as a transcript holds it, padding included.
struct Compaction(String);

impl Compaction {
    /// Claude Code's compaction line, padded with `spaces` before its end.
    fn padded(spaces: usize) -> Self {
        let line = serde_json::to_string(&Line::compacted()).unwrap();
        Self(format!("{line}{}", " ".repeat(spaces)))
    }

    /// Where the context holding [`SINCE`] starts in a transcript of this compaction, then `between`, then an answer
    /// dated [`SINCE`]; and where this compaction starts.
    fn context(&self, between: &[Line]) -> (u64, u64) {
        let dated = serde_json::to_string(&Line::answer("a-since").at(Some(SINCE.to_owned()))).unwrap();
        let between: Vec<String> = between
            .iter()
            .map(|line| serde_json::to_string(line).unwrap())
            .collect();
        let mut lines = vec![self.0.as_str()];
        lines.extend(between.iter().map(String::as_str));
        lines.push(&dated);
        let folder = Transcripts::new();
        let transcript = folder.recorded(&lines);
        let text = fs::read_to_string(transcript.path()).unwrap();
        let start = text.find(&self.0).unwrap() as u64;
        (transcript.context(SINCE.parse().unwrap()).unwrap(), start)
    }
}

#[test]
fn a_compaction_split_across_two_reads_is_found() {
    let Compaction(line) = Compaction::padded(0);
    let kind = r#""subtype":"compact_boundary""#;
    let after_kind = line.len() - line.find(kind).unwrap();
    // Sweep the kind across the 64 KiB read boundary, so some read splits it at each of its bytes; then put it pages
    // back from the line's end.
    for distance in (64 * 1024 - kind.len() - 2..64 * 1024 + 2).chain([300_000]) {
        let (context, start) = Compaction::padded(distance - after_kind).context(&[]);
        assert_eq!(context, start, "{distance} bytes from the line's end");
    }
}

#[test]
fn a_long_line_of_another_kind_is_passed_over() {
    let (context, start) = Compaction::padded(0).context(&[Line::progress(&"z".repeat(8_000_000))]);
    assert_eq!(context, start);
}

#[test]
fn a_session_is_found_in_any_project_folder_and_a_missing_root_holds_none() {
    let written = Transcripts::new();
    let id: SessionId = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3cc2".parse().unwrap();
    assert!(Transcript::of_session(written.projects(), &id).unwrap().is_none());
    written.session("other-project", &id, &[Line::answer("a-1")]);
    let found = Transcript::of_session(written.projects(), &id).unwrap().unwrap();
    assert_eq!(
        found.path(),
        written.projects().join("other-project").join(id.file_name())
    );
    assert!(
        Transcript::of_session(&written.projects().join("absent"), &id)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_context_starts_at_the_last_compaction_before_the_first_line_dated_since() {
    // Every 50th line a compaction, every 7th undated, the rest a minute apart, so the bisection lands on each kind.
    let base = Timestamp::from_second(1_793_581_200).unwrap();
    let time = |n: i64| base + SignedDuration::from_mins(n);
    let lines: Vec<Line> = (0..300)
        .map(|n| {
            let line = if n % 50 == 49 {
                Line::compacted()
            } else {
                Line::answer(&format!("a-{n}"))
            };
            line.at((n % 7 != 3).then(|| time(n).to_string()))
        })
        .collect();
    let folder = Transcripts::new();
    let transcript = folder.transcript(&lines);
    let text = fs::read_to_string(transcript.path()).unwrap();
    // The opening prompt is line 0 of the file; fixture line n is file line n + 1.
    let starts: Vec<u64> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at as u64 + 1))
        .collect();
    let compactions: Vec<usize> = (0..300).filter(|n| n % 50 == 49).map(|n| n + 1).collect();
    for n in (0..300).filter(|n| n % 7 != 3) {
        let first = n as usize + 1;
        let expected = compactions
            .iter()
            .rev()
            .find(|line| **line < first)
            .map_or(0, |line| starts[*line]);
        assert_eq!(transcript.context(time(n)).unwrap(), expected, "since line {n}'s time");
    }
    assert_eq!(
        transcript.context(base - SignedDuration::from_hours(9)).unwrap(),
        0,
        "before every line"
    );
    let last = starts[*compactions.last().unwrap()];
    assert_eq!(
        transcript.context(time(400)).unwrap(),
        last,
        "after every line: the context it ends in"
    );
}

#[test]
fn a_transcript_with_no_compaction_is_one_context() {
    let lines = [Line::answer("a").at(Some("2026-11-03T00:00:00Z".to_owned()))];
    let folder = Transcripts::new();
    let since = "2026-11-03T00:00:00Z".parse::<Timestamp>().unwrap();
    assert_eq!(folder.transcript(&lines).context(since).unwrap(), 0);
    assert_eq!(folder.empty().context(since).unwrap(), 0, "an empty transcript");
}

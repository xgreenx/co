//! The task logs of a live store, each line read and written back: byte-equal, or a difference with its name.
//!
//! Run it on a store by path, which it only reads:
//! `CO_TASKS=<the store> cargo test -p co-core --test suite corpus -- --ignored --nocapture`

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
};

use co_core::{
    Event,
    json_lines,
};
use co_fixtures::assert_alike;
use indexmap::IndexMap;
use serde::de::IgnoredAny;

/// A line's field names, in order.
fn keys(line: &str) -> Vec<String> {
    serde_json::from_str::<IndexMap<String, IgnoredAny>>(line)
        .expect("a JSON object")
        .into_keys()
        .collect()
}

/// A line's kind.
#[derive(serde::Deserialize)]
struct Kind {
    kind: String,
}

/// The fields of a verdict an older co wrote and nothing reads.
const UNREAD: [&str; 4] = ["base", "passed", "ran", "since_sha256"];

/// Why a line did not come back byte-equal; a name the review accepts, or a failure.
fn difference(line: &str, written: &str) -> Result<String, String> {
    let (before, after) = (keys(line), keys(written));
    let kind = serde_json::from_str::<Kind>(line)
        .map_err(|e| e.to_string())?
        .kind;
    let (unread, missing): (Vec<&String>, Vec<&String>) = before
        .iter()
        .filter(|k| !after.contains(k))
        .partition(|k| kind == "verdict" && UNREAD.contains(&k.as_str()));
    if missing.iter().any(|k| {
        kind != "verdict" || *k != "base_sha" || !line.contains(r#""base_sha":"""#)
    }) {
        return Err(format!("drops {missing:?}"));
    }
    let added: Vec<&String> = after.iter().filter(|k| !before.contains(k)).collect();
    let kept: Vec<&String> = after.iter().filter(|k| before.contains(k)).collect();
    if kept
        != before
            .iter()
            .filter(|k| after.contains(k))
            .collect::<Vec<_>>()
    {
        return Err("reorders fields".to_owned());
    }
    match (added.is_empty(), unread.is_empty() && missing.is_empty()) {
        (true, true) => Err("same fields, other bytes".to_owned()),
        (true, false) => Ok(format!(
            "{kind}: written without {unread:?}, which nothing reads, and {missing:?}, empty"
        )),
        (false, true) => Ok(format!(
            "{kind}: written with the default of {added:?}, which the line predates"
        )),
        (false, false) => Ok(format!(
            "{kind}: written with the default of {added:?}, and without {unread:?}"
        )),
    }
}

/// Every line of a live store's task logs reads, and is written back as it stands there.
#[test]
#[ignore = "reads the live store CO_TASKS names"]
fn every_live_line_comes_back() {
    tracing_subscriber::fmt().with_test_writer().init();
    let tasks = PathBuf::from(
        std::env::var("CO_TASKS").expect("CO_TASKS names the .tasks folder to read"),
    );
    let mut logs: Vec<PathBuf> = fs::read_dir(&tasks)
        .expect("a readable store")
        .map(|entry| entry.expect("a readable entry").path().join("events.jsonl"))
        .filter(|log| log.is_file() && !log.starts_with(tasks.join("messages")))
        .collect();
    logs.sort();
    let (mut lines, mut equal) = (0usize, 0usize);
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    let mut failed: Vec<String> = Vec::new();
    for log in &logs {
        let text = fs::read_to_string(log).expect("a UTF-8 log");
        for (n, line) in json_lines(&text).into_iter().enumerate() {
            lines += 1;
            let at = format!("{}:{}", log.display(), n + 1);
            let event = match Event::from_json(line) {
                Ok(Some(event)) => event,
                Ok(None) => {
                    let kind = serde_json::from_str::<Kind>(line)
                        .map(|k| k.kind)
                        .unwrap_or_default();
                    *named
                        .entry(format!("{kind}: no task event, left to its log's row"))
                        .or_default() += 1;
                    continue;
                }
                Err(e) => {
                    failed.push(format!("{at}: {e}"));
                    continue;
                }
            };
            let written = event.to_json().expect("an event writes");
            assert_alike!(
                Event::from_json(&written).expect("its own line reads"),
                Some(event),
                "{at}"
            );
            if written == line {
                equal += 1;
                continue;
            }
            match difference(line, &written) {
                Ok(name) => *named.entry(name).or_default() += 1,
                Err(why) => failed.push(format!("{at}: {why}")),
            }
        }
    }
    tracing::info!(logs = logs.len(), lines, equal, "corpus read");
    for (name, count) in &named {
        tracing::info!(count, name, "named difference");
    }
    assert!(
        failed.is_empty(),
        "{} lines fail: {:#?}",
        failed.len(),
        &failed[..failed.len().min(20)]
    );
}

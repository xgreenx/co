//! Prints for each change the reviews that its verdicts wrote down and those that the settings and the tags ask for now,
//! and marks where the two differ: `needs <store> <build folder> <changes>`. Each line of `<changes>` is a pull request
//! with its newest commit and the paths that it changes.

use std::{
    error::Error,
    fs,
    io::{
        self,
        Write as _,
    },
};

use co_core::{
    Build,
    Group,
    PullRequestRef,
    Sha,
};
use co_store::{
    settings::SettingsSet,
    store::ReadStore,
    task::{
        Tasks as _,
        Turn,
    },
};
use serde::Deserialize;

/// A pull request as GitHub has it.
#[derive(Deserialize)]
struct Change {
    pr: PullRequestRef,
    sha: Sha,
    draft: bool,
    paths: Vec<String>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [store, build, changes] = args.as_slice() else {
        return Err(
            "name the copied store, the build folder and the file of the changes".into(),
        );
    };
    let set = SettingsSet::of(&Build::at(build))?;
    let store = ReadStore::folder(store);
    let listing = store.tasks()?;
    let mut out = io::stdout().lock();
    for line in fs::read_to_string(changes)?.lines() {
        let Change {
            pr,
            sha,
            draft,
            paths,
        } = serde_json::from_str(line)?;
        let subject = (&pr).into();
        let Some(task) = listing.task_of(&subject) else {
            continue;
        };
        let sorted = |mut groups: Vec<Group>| {
            groups.sort();
            groups
        };
        let written =
            sorted(task.required_at(&subject, &task.thread(&subject), Some(&sha)));
        let now = sorted(task.needs(&set.config, (&pr, &pr.repo), &paths));
        let mark = match (written.is_empty(), written == now) {
            (true, _) => "unread",
            (false, true) => "same",
            (false, false) => "DIFFER",
        };
        let state = if draft { "draft" } else { "ready" };
        let [written, now] = [written, now].map(|groups| Turn::positions(&groups));
        writeln!(
            out,
            "{mark} {state} {pr}\n  written: {written}\n  now: {now}"
        )?;
    }
    Ok(())
}

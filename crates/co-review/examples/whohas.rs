//! Prints who has which work by the logs of a copied store, as they stood at each of many moments: whose chat runs what,
//! what each member has, which seats are open, and which row each chat goes on with next. Two versions of it are compared by what they print:
//! `whohas <store> <build folder> <plans>`. Each folder in `<plans>` is named by a moment and holds the plan of each task as
//! it stood then, `<task>/plan.md`. It writes nothing in the store.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
};

use co_core::{
    At,
    Build,
};
use co_messages::members::KeptStaff;
use co_review::fresh::FreshStart;
use co_store::{
    exchanges::Exchanges,
    settings::SettingsSet,
    store::ReadStore,
    task::Tasks as _,
};
use serde::Deserialize;

/// The folder of a store that holds messages, which tell nothing of who has what.
const MESSAGES: &str = "messages";

/// A line of any log of the store, by its moment alone.
#[derive(Deserialize)]
struct Dated {
    at: Option<At>,
}

/// The logs of a copied store, by their path in it: each line with its moment.
#[derive(Default)]
struct Logs(BTreeMap<PathBuf, Vec<(Option<At>, String)>>);

impl Logs {
    /// Those of the folders right below `store`.
    fn of(store: &Path) -> Result<Logs, Box<dyn Error>> {
        let mut logs = Logs::default();
        for folder in fs::read_dir(store)? {
            let folder = folder?;
            if !folder.file_type()?.is_dir() || folder.file_name() == *MESSAGES {
                continue;
            }
            for file in fs::read_dir(folder.path())? {
                let path = file?.path();
                let is_log = path.extension().is_some_and(|kind| kind == "jsonl")
                    && path
                        .file_stem()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("events"));
                if !is_log {
                    continue;
                }
                let mut lines = Vec::new();
                for line in fs::read_to_string(&path)?.lines() {
                    let dated: Dated = serde_json::from_str(line)?;
                    lines.push((dated.at, line.to_owned()));
                }
                logs.0
                    .insert(path.strip_prefix(store)?.to_path_buf(), lines);
            }
        }
        Ok(logs)
    }

    /// Writes into `to` what each log held at `until`; none of a log that had not begun.
    fn cut(&self, until: At, to: &Path) -> io::Result<()> {
        for (path, lines) in &self.0 {
            let kept = lines
                .iter()
                .filter(|(at, _)| at.is_none_or(|at| at <= until));
            let text: String = kept.flat_map(|(_, line)| [line, "\n"]).collect();
            if text.is_empty() {
                continue;
            }
            let path = to.join(path);
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(path, text)?;
        }
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [store, build, plans] = args.as_slice() else {
        return Err(
            "name the copied store, the build folder and the folder of the plans".into(),
        );
    };
    let set = SettingsSet::of(&Build::at(build))?;
    let logs = Logs::of(store)?;
    let mut moments = BTreeMap::new();
    for folder in fs::read_dir(plans)? {
        let folder = folder?;
        let name = folder.file_name().to_string_lossy().into_owned();
        moments.insert(name.parse::<At>()?, folder.path());
    }
    let mut out = io::stdout().lock();
    for (until, plans) in moments {
        let folder = tempfile::tempdir()?;
        logs.cut(until, folder.path())?;
        for task in fs::read_dir(plans)? {
            let task = task?;
            let to = folder.path().join(task.file_name());
            fs::create_dir_all(&to)?;
            fs::copy(task.path().join("plan.md"), to.join("plan.md"))?;
        }
        let store = Arc::new(ReadStore::folder(folder.path()));
        let staff = KeptStaff::of(Arc::clone(&store));
        // No log tells a seat, so the reviews are those of the last verdicts.
        writeln!(out, "## {until}")?;
        match staff.runs(Some(&[]), &set) {
            Ok(runners) => writeln!(out, "{runners:#?}")?,
            Err(why) => writeln!(out, "refused: {why}")?,
        }
        let roster = store.roster()?;
        let exchanges = Exchanges::of(&set.build)?;
        let fresh = FreshStart {
            roster: &roster,
            exchanges: exchanges.as_ref(),
        };
        let tasks = store.tasks()?.tasks;
        for member in roster.members() {
            if let Some(next) = fresh.next(&*store, &tasks, &member.session)? {
                writeln!(out, "next: {} {next} at {}", member.session, next.at)?;
            }
        }
    }
    Ok(())
}

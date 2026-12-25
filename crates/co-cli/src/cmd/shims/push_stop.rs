//! `push-stop`: whether the owner's stop holds a push, asked by the git shim before git runs one. A push is refused
//! where the open pull request of a branch it sends is for rows the stop holds, or, where no linked request has that
//! branch, where its pusher owns one open row and the stop holds that row. A commit, a fetch and every other command go
//! on. A push it cannot place is told and goes, and so does every push while the store or GitHub does not answer.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use co_core::{GitDir, PullRequestRef, Refusal, Repo};
use co_github::{GitHub as _, GitReads as _};
use co_store::task::Tasks as _;

use crate::cmd::run::stopped::Stopped;
use crate::{Company, NO};

/// git's own options that take the next word as their value.
const VALUED_OWN: [&str; 7] = [
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--config-env",
    "--attr-source",
    "--exec-path",
];

/// The options of `git push` that take the next word as their value.
const VALUED_PUSH: [&str; 4] = ["-o", "--push-option", "--receive-pack", "--exec"];

/// The options of `git push` that send branches no word names.
const EVERY_BRANCH: [&str; 3] = ["--all", "--branches", "--mirror"];

/// `push-stop`: asked by the git shim with git's words; refused where the owner's stop holds the push.
#[derive(Debug, Args)]
pub struct PushStopArgs {
    /// git's words, as the shim got them.
    #[arg(last = true)]
    words: Vec<String>,
}

/// A push as git's words say it: the folder it runs in, the remote it names, and the branches it sends, each by its
/// name, or none for the folder's own branch.
#[derive(Debug, PartialEq, Eq)]
struct Push {
    folder: PathBuf,
    remote: Option<String>,
    branches: Vec<Option<String>>,
}

/// What git's words are, for the stop.
#[derive(Debug, PartialEq, Eq)]
enum Words {
    /// No push, or one that deletes or sends tags alone.
    Other,
    /// A push of named branches.
    Push(Push),
    /// A push whose branches the words do not name.
    Unplaced(&'static str),
}

impl Words {
    /// git's `words`, run in `cwd`.
    fn of(words: &[String], cwd: &Path) -> Words {
        let mut folder = cwd.to_owned();
        let mut words = words.iter();
        let command = loop {
            match words.next().map(String::as_str) {
                None => return Words::Other,
                Some("-C") => match words.next() {
                    Some(to) => folder = folder.join(to),
                    None => return Words::Other,
                },
                Some(own) if VALUED_OWN.contains(&own) => {
                    words.next();
                }
                Some(own) if own.starts_with('-') => {}
                Some(command) => break command,
            }
        };
        if command != "push" {
            return Words::Other;
        }
        let (mut named, mut all_named) = (Vec::new(), false);
        let mut remote = None;
        while let Some(word) = words.next() {
            match word.as_str() {
                "--" => all_named = true,
                "-d" | "--delete" if !all_named => return Words::Other,
                every if !all_named && EVERY_BRANCH.contains(&every) => {
                    return Words::Unplaced("it sends branches that no word names");
                }
                "--repo" if !all_named => remote = words.next().cloned(),
                valued if !all_named && VALUED_PUSH.contains(&valued) => {
                    words.next();
                }
                option if !all_named && option.starts_with('-') => {
                    if let Some(given) = option.strip_prefix("--repo=") {
                        remote = Some(given.to_owned());
                    }
                }
                positional => named.push(positional.to_owned()),
            }
        }
        let mut named = named.into_iter();
        remote = named.next().or(remote);
        let refspecs: Vec<String> = named.collect();
        let branches = match refspecs.is_empty() {
            true => vec![None],
            false => refspecs.iter().filter_map(|refspec| Words::branch(refspec)).collect(),
        };
        match branches.is_empty() {
            true => Words::Other,
            false => Words::Push(Push {
                folder,
                remote,
                branches,
            }),
        }
    }

    /// The branch `refspec` sends to: the folder's own for `HEAD`; nothing for a tag or a deletion.
    fn branch(refspec: &str) -> Option<Option<String>> {
        let refspec = refspec.trim_start_matches('+');
        let to = refspec
            .rsplit_once(':')
            .map_or(refspec, |(from, to)| match from.is_empty() {
                true => "",
                false => to,
            });
        if to.is_empty() || to.starts_with("refs/tags/") {
            return None;
        }
        let to = to.strip_prefix("refs/heads/").unwrap_or(to);
        Some((to != "HEAD").then(|| to.to_owned()))
    }
}

impl PushStopArgs {
    /// Ends with [`NO`] where the stop holds the push; any other end lets git run it.
    pub(crate) fn run(self, company: &Company<'_>) -> Result<ExitCode, Refusal> {
        let cwd = std::env::current_dir().map_err(|error| Refusal::new(format!("this process's folder: {error}")))?;
        let push = match Words::of(&self.words, &cwd) {
            Words::Other => return Ok(ExitCode::SUCCESS),
            Words::Unplaced(why) => return Ok(PushStopArgs::told(why)),
            Words::Push(push) => push,
        };
        match PushStopArgs::held(company, &push) {
            Ok(None) => Ok(ExitCode::SUCCESS),
            Ok(Some(Held::Refused(why))) => {
                // Standard error may be closed; the answer is the exit code.
                writeln!(
                    io::stderr(),
                    "co: nothing was sent: {why}. Your commits stay in the clone: `git push` again once the stop is lifted."
                )
                .ok();
                Ok(ExitCode::from(NO))
            }
            Ok(Some(Held::Unplaced(why))) => Ok(PushStopArgs::told(&why)),
            Err(error) => {
                tracing::warn!(%error, "co push-stop: the stop is not asked, so the push goes");
                Ok(ExitCode::SUCCESS)
            }
        }
    }

    /// Says on standard error that the stop could not place the push, which goes.
    fn told(why: &str) -> ExitCode {
        // Standard error may be closed; the push goes all the same.
        writeln!(io::stderr(), "co: the stop could not place this push ({why}); it goes").ok();
        ExitCode::SUCCESS
    }

    /// How the stop stands to `push`: none where it goes on.
    fn held(company: &Company<'_>, push: &Push) -> Result<Option<Held>, Refusal> {
        let store = company.reader()?;
        let Some(stopped) = Stopped::standing(store, &company.caller(store)?)? else {
            return Ok(None);
        };
        let repo = match push.remote.as_deref() {
            Some(url) if url.contains(':') || url.contains('/') => Repo::of_remote(url),
            Some("origin") | None => GitDir::of(&push.folder).and_then(|git| git.origin()),
            Some(_) => None,
        };
        let Some(repo) = repo else {
            return Ok(Some(Held::Unplaced(
                "its remote is no GitHub repository co knows".to_owned(),
            )));
        };
        let github = company.github()?;
        let tasks = store.tasks()?.tasks;
        let mut unplaced = None;
        for branch in &push.branches {
            let branch = match branch {
                Some(branch) => branch.clone(),
                None => company.git()?.current_branch(&push.folder)?,
            };
            if branch.is_empty() {
                unplaced = Some(Held::Unplaced("the folder is on no branch".to_owned()));
                continue;
            }
            let linked = github.open_pr(&repo, &branch)?.and_then(|pr| {
                let task = tasks.iter().find(|task| task.open() && task.prs.contains_key(&pr))?;
                Some((pr, task))
            });
            let refused = match linked {
                Some((pr, task)) => {
                    let rows = task.pr_rows.get(&pr).map_or(&[][..], Vec::as_slice);
                    stopped
                        .holds_request(&task.id, rows)
                        .then(|| Held::request(&pr, &task.id, rows, &stopped))
                }
                None => match stopped.only_row() {
                    Some((task, row)) if stopped.holds_row(task, row) => Some(Held::Refused(format!(
                        "{branch} is for your one open row, {row} of {task}, and all work is {}",
                        stopped.hold()
                    ))),
                    Some(_) => None,
                    None => Some(Held::Unplaced(format!("no open pull request of a task has {branch}"))),
                },
            };
            match refused {
                Some(Held::Refused(why)) => return Ok(Some(Held::Refused(why))),
                Some(told) => unplaced = unplaced.or(Some(told)),
                None => {}
            }
        }
        Ok(unplaced)
    }
}

/// Why the stop holds a push.
enum Held {
    /// It is refused.
    Refused(String),
    /// It goes, since the stop cannot place it.
    Unplaced(String),
}

impl Held {
    /// Refused for `pr`, the pull request of `task` for `rows`.
    fn request(pr: &PullRequestRef, task: &str, rows: &[String], stopped: &Stopped) -> Held {
        let (rows, way_out) = match (rows.is_empty(), stopped.going(task).next()) {
            (true, Some(row)) => (
                "no row".to_owned(),
                format!("; a request for a row that goes on is linked for it: `co pr link {task} {pr} --row {row}`"),
            ),
            (true, None) => ("no row".to_owned(), String::new()),
            (false, _) => {
                let (held, going): (Vec<&String>, Vec<&String>) =
                    rows.iter().partition(|row| stopped.holds_row(task, row));
                // A link of this request that drops a held row is refused, so the way names a request of its own.
                let way_out = if going.is_empty() {
                    String::new()
                } else {
                    let held: Vec<&str> = held.iter().map(|row| row.as_str()).collect();
                    let names: Vec<&str> = going.iter().map(|row| row.as_str()).collect();
                    let flags: String = going.iter().map(|row| format!(" --row {row}")).collect();
                    format!(
                        "; {} waits, and this request with it: push the work of {} on a branch of its own and link its \
                         request for it alone: `co pr link {task} <its request>{flags}`",
                        held.join(", "),
                        names.join(", ")
                    )
                };
                (format!("rows {}", rows.join(", ")), way_out)
            }
        };
        Held::Refused(format!(
            "{pr} is for {rows} of {task}, and all work is {}{way_out}",
            stopped.hold()
        ))
    }
}

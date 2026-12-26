//! Whether the owner's stop holds a push, asked by `co git` before git runs one. A push is refused
//! where the open pull request of a branch it sends is for rows the stop holds, or, where no linked request has that
//! branch, where its pusher owns one open row and the stop holds that row. A commit, a fetch and every other command go
//! on. A push it cannot place is told and goes. GitHub is asked only where the stop holds an open request of the
//! repository or the pusher's one row. Where that ends with an error, the push is refused if what is held is the pusher's
//! own; one whose answer only takes too long goes.

use std::{
    env,
    ffi::OsStr,
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_command::git::GitCall;
use co_core::{
    PullRequestRef,
    Refusal,
    Repo,
};
use co_github::{
    GitHub as _,
    GitHubError,
    GitReads as _,
};
use co_store::{
    store::ReadStore,
    task::Tasks as _,
};

use crate::{
    Company,
    cmd::run::stopped::Stopped,
};

/// The options of `git push` that take the next word as their value.
const VALUED_PUSH: [&str; 4] = ["-o", "--push-option", "--receive-pack", "--exec"];

/// The options of `git push` that send branches no word names.
const EVERY_BRANCH: [&str; 3] = ["--all", "--branches", "--mirror"];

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
    /// What `call` is, run in `cwd`.
    fn of(call: &GitCall, cwd: &Path) -> Words {
        if call.command() != Some(OsStr::new("push")) {
            return Words::Other;
        }
        let folder = call.folder(cwd);
        let words: Vec<String> = call
            .rest()
            .iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect();
        let mut words = words.iter();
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
            false => refspecs
                .iter()
                .filter_map(|refspec| Words::branch(refspec))
                .collect(),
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
        let to = refspec.rsplit_once(':').map_or(refspec, |(from, to)| {
            match from.is_empty() {
                true => "",
                false => to,
            }
        });
        if to.is_empty() || to.starts_with("refs/tags/") {
            return None;
        }
        let to = to.strip_prefix("refs/heads/").unwrap_or(to);
        Some((to != "HEAD").then(|| to.to_owned()))
    }
}

/// Why the stop holds a push.
pub(crate) enum Held {
    /// It is refused.
    Refused(String),
    /// It goes, since the stop cannot place it.
    Unplaced(String),
    /// It is refused, since the question whether the stop holds it ended with an error.
    Unread(String),
}

/// What the stop holds that a push to one repository can be for, as the store shows it.
struct InReach {
    /// Of it, what the pusher works on: a request it linked or wrote a part of, or its one open row.
    own: Option<String>,
}

impl InReach {
    /// What `stopped` holds of the open requests in `repo` and of the one row of the session `pusher`; none where it
    /// holds nothing of either.
    fn of(
        store: &ReadStore,
        stopped: &Stopped,
        (repo, pusher): (&Repo, &str),
    ) -> Result<Option<InReach>, Refusal> {
        let row = stopped
            .only_row()
            .filter(|(task, row)| stopped.holds_row(task, row));
        let row = row.map(|(task, row)| format!("your one open row, {row} of {task},"));
        let (mut any, mut own) = (row.is_some(), None);
        for task in store.tasks()?.tasks.iter().filter(|task| task.open()) {
            for (pr, by) in task.unsettled_links().filter(|(pr, _)| pr.repo == *repo) {
                let rows = task.pr_rows.get(pr).map_or(&[][..], Vec::as_slice);
                if !stopped.holds_request(&task.id, rows) {
                    continue;
                }
                any = true;
                let wrote = task
                    .wrote
                    .get(pr)
                    .is_some_and(|wrote| wrote.contains(pusher));
                if own.is_none() && (by == pusher || wrote) {
                    own = Some(format!("your {pr}"));
                }
            }
        }
        Ok(any.then(|| InReach { own: own.or(row) }))
    }
}

/// Why the stop has no answer on a push.
enum Unasked {
    /// It did not come in its time.
    Late(GitHubError),
    /// The question ended with an error.
    Failed(Refusal),
}

impl From<GitHubError> for Unasked {
    fn from(error: GitHubError) -> Unasked {
        match error.late() {
            true => Unasked::Late(error),
            false => Unasked::Failed(error.into()),
        }
    }
}

impl From<Refusal> for Unasked {
    fn from(why: Refusal) -> Unasked {
        Unasked::Failed(why)
    }
}

impl Held {
    /// Why `call` is refused; none where it is no push, or one the stop lets go. One it cannot place goes, and standard
    /// error says so.
    pub(crate) fn by_the_stop(
        company: &Company<'_>,
        call: &GitCall,
    ) -> Result<Option<Refusal>, Refusal> {
        let cwd = env::current_dir()
            .map_err(|error| Refusal::new(format!("this process's folder: {error}")))?;
        let held = match Words::of(call, &cwd) {
            Words::Other => None,
            Words::Unplaced(why) => Some(Held::Unplaced(why.to_owned())),
            Words::Push(push) => Held::of(company, &push).unwrap_or_else(|error| {
                tracing::warn!(%error, "the stop is not asked, so the push goes");
                None
            }),
        };
        Ok(match held {
            None => None,
            Some(Held::Refused(why)) => Some(Refusal::new(format!(
                "nothing was sent: {why}. Your commits stay in the clone: `git push` again once the stop is lifted."
            ))),
            Some(Held::Unread(why)) => Some(Refusal::new(format!(
                "nothing was sent: {why}. Your commits stay in the clone: `git push` again in a moment, and tell your team \
                 lead where it stays so."
            ))),
            Some(Held::Unplaced(why)) => {
                // Standard error may be closed; the push goes all the same.
                writeln!(
                    io::stderr(),
                    "co: the stop could not place this push ({why}); it goes"
                )
                .ok();
                None
            }
        })
    }

    /// How the stop stands to `push`: none where it goes on.
    fn of(company: &Company<'_>, push: &Push) -> Result<Option<Held>, Refusal> {
        let store = company.reader()?;
        let Some(stopped) = Stopped::standing(store, &company.caller(store)?)? else {
            return Ok(None);
        };
        let addresses = company
            .git()?
            .push_addresses(&push.folder, push.remote.as_deref())?;
        let repos: Vec<Repo> = addresses
            .iter()
            .filter_map(|address| Repo::of_remote(address))
            .collect();
        let known = repos.len() == addresses.len();
        let unknown =
            || Held::Unplaced("its remote is no GitHub repository co knows".to_owned());
        let (mut told, mut failed) = ((!known).then(unknown), None);
        for repo in &repos {
            match Held::to(company, store, &stopped, (repo, push)) {
                Ok(Some(refused @ (Held::Refused(_) | Held::Unread(_)))) => {
                    return Ok(Some(refused))
                }
                Ok(held) => told = told.or(held),
                Err(why) => failed = failed.or(Some(why)),
            }
        }
        failed.map_or(Ok(told), Err)
    }

    /// How `stopped` stands to `push` at `repo`, one of the repositories that it goes to: none where it goes on.
    fn to(
        company: &Company<'_>,
        store: &ReadStore,
        stopped: &Stopped,
        (repo, push): (&Repo, &Push),
    ) -> Result<Option<Held>, Refusal> {
        let Some(held) = InReach::of(store, stopped, (repo, &company.session()?.id))?
        else {
            return Ok(None);
        };
        match (
            Held::placed(company, store, stopped, (repo, push)),
            held.own,
        ) {
            (Ok(held), _) => Ok(held),
            (Err(Unasked::Late(error)), _) => Err(error.into()),
            (Err(Unasked::Failed(why)), None) => Err(why),
            (Err(Unasked::Failed(why)), Some(own)) => Ok(Some(Held::Unread(format!(
                "all work on {own} is {}, and whether this push is for it could not be asked: {why}",
                stopped.hold()
            )))),
        }
    }

    /// How `stopped` stands to `push`, which goes to `repo`.
    fn placed(
        company: &Company<'_>,
        store: &ReadStore,
        stopped: &Stopped,
        (repo, push): (&Repo, &Push),
    ) -> Result<Option<Held>, Unasked> {
        let github = company.github()?;
        let tasks = store.tasks().map_err(Refusal::from)?.tasks;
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
            let linked = github.open_pr(repo, &branch)?.and_then(|pr| {
                let task = tasks
                    .iter()
                    .find(|task| task.open() && task.prs.contains_key(&pr))?;
                Some((pr, task))
            });
            let refused = match linked {
                Some((pr, task)) => {
                    let rows = task.pr_rows.get(&pr).map_or(&[][..], Vec::as_slice);
                    stopped
                        .holds_request(&task.id, rows)
                        .then(|| Held::request(&pr, &task.id, rows, stopped))
                }
                None => match stopped.only_row() {
                    Some((task, row)) if stopped.holds_row(task, row) => {
                        Some(Held::Refused(format!(
                            "{branch} is for your one open row, {row} of {task}, and all work is {}",
                            stopped.hold()
                        )))
                    }
                    Some(_) => None,
                    None => Some(Held::Unplaced(format!(
                        "no open pull request of a task has {branch}"
                    ))),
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

    /// Refused for `pr`, the pull request of `task` for `rows`.
    fn request(
        pr: &PullRequestRef,
        task: &str,
        rows: &[String],
        stopped: &Stopped,
    ) -> Held {
        let (rows, way_out) = match (rows.is_empty(), stopped.going(task).next()) {
            (true, Some(row)) => (
                "no row".to_owned(),
                format!(
                    "; a request for a row that goes on is linked for it: `co pr link {task} {pr} --row {row}`"
                ),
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
                    let flags: String =
                        going.iter().map(|row| format!(" --row {row}")).collect();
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

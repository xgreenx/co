//! Whether the owner's stop holds a push, asked by `co git` before git runs one, and by the run that
//! checked a push before it sends the commit. A push is refused
//! where the open pull request of a branch it sends is for rows the stop holds, or, where no linked request has that
//! branch, where its pusher owns one open row and the stop holds that row. A commit, a fetch and every other command go
//! on. A push it cannot place is told and goes. GitHub is asked only where the stop holds an open request of the
//! repository or the pusher's one row. Where that ends with an error, the push is refused if what is held is the pusher's
//! own; one whose answer only takes too long goes.

use std::{
    ffi::OsString,
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_command::git::{
    GitCall,
    PushWords,
};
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
    task::{
        Named as _,
        Tasks as _,
    },
};

use crate::{
    Company,
    cmd::run::stopped::Stopped,
};

/// A push as git's words say it: the folder it runs in, the remote it names, and the branches it sends, each by its
/// name, or none for the folder's own branch.
#[derive(Debug, PartialEq, Eq)]
struct Push {
    folder: PathBuf,
    remote: Option<String>,
    branches: Vec<Option<String>>,
}

impl Company<'_> {
    /// The repositories of GitHub that a push from `folder` to `remote`, or to its default one, goes to, and whether each
    /// of its addresses is one.
    pub(crate) fn push_repos(
        &self,
        folder: &Path,
        remote: Option<&str>,
    ) -> Result<(Vec<Repo>, bool), Refusal> {
        let addresses = self.git()?.push_addresses(folder, remote)?;
        let repos: Vec<Repo> = addresses
            .iter()
            .filter_map(|address| Repo::of_remote(address))
            .collect();
        let known = repos.len() == addresses.len();
        Ok((repos, known))
    }
}

impl Push {
    /// The names of the branches it sends; an empty one for a folder on no branch.
    fn names(&self, company: &Company<'_>) -> Result<Vec<String>, Refusal> {
        let own = match self.branches.contains(&None) {
            true => company.git()?.current_branch(&self.folder)?,
            false => String::new(),
        };
        let names = self.branches.iter();
        let names = names.map(|branch| branch.clone().unwrap_or_else(|| own.clone()));
        Ok(names.collect())
    }
}

/// What git's words are, as a push.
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
        let Some(words) = PushWords::of(call) else {
            return Words::Other;
        };
        if words.deletes() {
            return Words::Other;
        }
        if words.is_of_every_branch() {
            return Words::Unplaced("it sends branches that no word names");
        }
        let text = |word: &OsString| word.to_string_lossy().into_owned();
        let refspecs: Vec<String> = words.refspecs.iter().map(text).collect();
        if refspecs
            .iter()
            .any(|refspec| [":", "+:"].contains(&refspec.as_str()))
        {
            return Words::Unplaced("it sends each branch that both sides have");
        }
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
                folder: call.folder(cwd),
                remote: words.remote.as_ref().map(text),
                branches,
            }),
        }
    }

    /// The branch `refspec` sends to: the folder's own for `HEAD` or `@`; nothing for a tag or a deletion.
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
        let whole = to.strip_prefix("refs/heads/");
        let to = whole.or_else(|| to.strip_prefix("heads/")).unwrap_or(to);
        Some((!["HEAD", "@"].contains(&to)).then(|| to.to_owned()))
    }
}

/// Who pushes.
struct Pusher {
    /// The member's name, or the session's id where it is no member.
    name: String,
    session: String,
}

impl Pusher {
    /// `owner` of a run that pushes by itself, else the session that runs the command.
    fn of(
        company: &Company<'_>,
        store: &ReadStore,
        owner: Option<&str>,
    ) -> Result<Pusher, Refusal> {
        let Some(owner) = owner else {
            return Ok(Pusher {
                name: company.caller(store)?,
                session: company.session()?.id.clone(),
            });
        };
        let roster = store.roster()?;
        let session = roster
            .member(owner)
            .map_or(owner, |member| member.session.as_str());
        Ok(Pusher {
            name: owner.to_owned(),
            session: session.to_owned(),
        })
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
        let listing = store.tasks()?;
        for task in listing.iter().filter(|task| task.open()) {
            for (pr, by) in task.unsettled_pr_links().filter(|(pr, _)| pr.repo == *repo) {
                let mut named = listing.iter().rows_for(pr);
                if !named.any(|(task, rows)| stopped.holds_request(&task.id, rows)) {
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
    /// Why `call`, run in `cwd`, is refused; none where it is no push, or one the stop lets go. One it cannot place goes,
    /// and standard error says so. It is a push of `owner`'s, whose run makes it, else of the session that runs the command.
    pub(crate) fn by_the_stop(
        company: &Company<'_>,
        (call, cwd): (&GitCall, &Path),
        owner: Option<&str>,
    ) -> Result<Option<Refusal>, Refusal> {
        let held = match Words::of(call, cwd) {
            Words::Other => None,
            Words::Unplaced(why) => Some(Held::Unplaced(why.to_owned())),
            Words::Push(push) => {
                Held::of(company, &push, owner).unwrap_or_else(|error| {
                    tracing::warn!(%error, "the stop is not asked, so the push goes");
                    None
                })
            }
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
    fn of(
        company: &Company<'_>,
        push: &Push,
        owner: Option<&str>,
    ) -> Result<Option<Held>, Refusal> {
        let store = company.reader()?;
        let pusher = Pusher::of(company, store, owner)?;
        let Some(stopped) = Stopped::standing(store, &pusher.name)? else {
            return Ok(None);
        };
        let (repos, known) = company.push_repos(&push.folder, push.remote.as_deref())?;
        let unknown =
            || Held::Unplaced("its remote is no GitHub repository co knows".to_owned());
        let (mut told, mut failed) = ((!known).then(unknown), None);
        for repo in &repos {
            match Held::to((company, store), &stopped, (repo, push), &pusher.session) {
                Ok(Some(refused @ (Held::Refused(_) | Held::Unread(_)))) => {
                    return Ok(Some(refused))
                }
                Ok(held) => told = told.or(held),
                Err(why) => failed = failed.or(Some(why)),
            }
        }
        failed.map_or(Ok(told), Err)
    }

    /// How `stopped` stands to `push` of the session `pusher` at `repo`, one of the repositories that it goes to: none
    /// where it goes on.
    fn to(
        (company, store): (&Company<'_>, &ReadStore),
        stopped: &Stopped,
        (repo, push): (&Repo, &Push),
        pusher: &str,
    ) -> Result<Option<Held>, Refusal> {
        let Some(held) = InReach::of(store, stopped, (repo, pusher))? else {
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
        let listing = store.tasks().map_err(Refusal::from)?;
        let mut unplaced = None;
        for branch in push.names(company)? {
            if branch.is_empty() {
                unplaced = Some(Held::Unplaced("the folder is on no branch".to_owned()));
                continue;
            }
            let linked = github
                .open_pr(repo, &branch)?
                .filter(|pr| listing.iter().rows_for(pr).next().is_some());
            let refused = match linked {
                Some(pr) => {
                    let mut named = listing.iter().rows_for(&pr);
                    named
                        .find(|(task, rows)| stopped.holds_request(&task.id, rows))
                        .map(|(task, rows)| Held::request(&pr, &task.id, rows, stopped))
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

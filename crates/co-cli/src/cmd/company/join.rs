//! `co pr join`: a branch's commits put onto the branch of another open request.

use std::{
    env,
    fmt::Write as _,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    Command as Run,
    CommandRunner as _,
    Done,
    Env,
    PrState,
    PullRequestRef,
    Refusal,
    RunError,
    System,
    daemon::ask,
};
use co_github::{
    FetchesMain as _,
    GitHub as _,
    GitHubError,
    LoginFile as _,
    OpenPull,
    crowd::{
        FromBranch,
        JOINED,
    },
};
use co_messages::{
    envelope::Kind,
    queue::QueueCheck,
};
use co_review::{
    company::Company,
    pr_row::{
        JoinInto,
        JoinedRows,
    },
};
use co_run::{
    JoinedInto,
    Lanes,
    OnlyWhile,
};
use co_store::order::Subtask;
use co_watch::crowded::{
    FitsAsk,
    FitsRoute,
};

use super::Post;
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::{
        changed::Changed,
        msg::{
            ANSWER,
            Print,
        },
        run::{
            Queue,
            start::QUEUED,
        },
    },
    git_in::CHECKED,
};

mod taking;

pub(crate) use taking::Taking;

/// The most a call of git or gh may take.
const CALL: Duration = Duration::from_secs(120);
/// So often a join writes its line into a text that others write into at the same time.
const WRITES: usize = 3;

/// Put the commits of this folder's branch onto the branch of an open PR, each with its author, so that both have one
/// set of checks, one set of reviews and one merge. The PR's text names what was joined, its author is told, and woken
/// where they sit idle, and a PR of this branch is closed with a link and its rows go along. A branch without a PR is
/// for your open row there, or for those `--row` names. Where both change the same lines, nothing is pushed and the
/// files are named. A draft takes in a change of any feature and size. They are checked before they go there, as at
/// each push, and this waits for it. Where the wait is cut off, a message says that they are pushed, and the call that
/// this prints then writes the text and the notice and records the rows. While another push to that branch is still
/// being checked, this waits for its end and then goes on. Nothing is pushed to a ready PR that would hold too much
/// with yours, by what the line for a place puts together. With `--row` and a PR that merged with your work in it, the
/// PR is recorded for those rows of yours, and nothing else is written.
#[derive(Debug, Args)]
pub struct JoinArgs {
    /// The PR that takes them in: https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
    /// The row of the task's plan the commits are for, once for each of several, where this branch has no PR or the PR
    /// merged. A team lead, and the PR's author, may name the row of another member, whose branch it is.
    #[arg(long)]
    row: Vec<String>,
    /// Join it although it merges within minutes: its reviews and its tests start anew.
    #[arg(long)]
    anew: bool,
    /// Why it goes in although the PR has more changes or points with it than one may (team lead): its author reads it.
    #[arg(long)]
    because: Option<String>,
}

impl Command for JoinArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(About::requests([&self.url]).rows(&self.row))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let JoinArgs {
            url,
            row,
            anew,
            because,
        } = self;
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        let cwd = env::current_dir()
            .map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
        let here = Tools {
            folder: &cwd,
            env: place.env(),
        };
        let mut open = github.open_pulls(&url.repo)?;
        let Some(at) = open.iter().position(|one| one.pr == url) else {
            let state = github
                .pull_request(Some(&url.to_string()), None, &cwd)?
                .state;
            if state != PrState::Merged {
                return Err(Refusal::new(format!("{url} is not open")));
            }
            let mut co = place.acting(place.store(&checked)?)?;
            let rows = JoinArgs::brought(&mut co, &url, &row)?;
            ctx.out.print(format_args!(
                "{url} merged and is for {} too now\n",
                rows.join(", ")
            ))?;
            return Ok(ExitCode::SUCCESS);
        };
        if open[at].fork {
            return Err(Refusal::new(format!(
                "{url} comes from a fork, whose branch is not ours"
            )));
        }
        // Joined into the branch as it stands now, this one would lack the commits of that push and take their place.
        if Queue::of(place)?.pushes_end(&url.repo, &open[at].branch)? {
            return JoinArgs {
                url,
                row,
                anew,
                because,
            }
            .run(ctx, checked);
        }
        let into = open.swap_remove(at);
        let mut co = place.acting(place.store(&checked)?)?;
        co.works_on(&url)?;
        let Some((author, _)) = co.author_of(&url)? else {
            return Err(Refusal::new(format!(
                "{url} takes nothing in: no open task of a member that goes on with it links it"
            )));
        };
        if !into.takes_in() {
            return Err(Refusal::new(format!(
                "{url} takes nothing in: it brings a version, or mends a red run"
            )));
        }
        let branch = here.git(&["branch", "--show-current"])?;
        if branch == into.branch {
            return Err(Refusal::new(format!(
                "this folder's branch, {branch}, is that of {url}"
            )));
        }
        let own = open
            .into_iter()
            .find(|one| !one.fork && one.branch == branch);
        // Before anything is pushed: whoever has several rows there has to name one.
        let along = match &own {
            Some(own) if !row.is_empty() => {
                let rows: Vec<String> = co
                    .rows_of(&own.pr)?
                    .into_iter()
                    .flat_map(|one| one.rows)
                    .collect();
                let brings = match rows.as_slice() {
                    [] => "it is for none yet, `co pr link` names one".to_owned(),
                    rows => format!("it brings {}", rows.join(", ")),
                };
                return Err(Refusal::new(format!(
                    "`--row` is for a branch without a request, and this one has {}: {brings}. Run it again without `--row`",
                    own.pr
                )));
            }
            Some(own) => co.rows_of(&own.pr)?,
            None => {
                let work = place.home()?.work();
                let at = Tools::member_at(&cwd, &work);
                let rows =
                    co.rows_to_join(&url, &row, JoinInto::Open { at: at.as_deref() })?;
                rows.into_iter().collect()
            }
        };
        co.may_go_along(own.as_ref().map(|own| &own.pr), &along, &url)?;
        if let Some(own) = &own {
            co.may_leave_its_reviewers(&own.pr)?;
        }
        // A caller without a row there has none to name again.
        let goes_on = |brought: &[String]| {
            own.is_some() || !row.is_empty() || along.is_empty() && !brought.is_empty()
        };
        let taking = Taking {
            company: place,
            request: &url,
        };
        let brings = || {
            let changed = here.changed(&into.base)?;
            let rows = along.iter().flat_map(JoinArgs::named);
            Ok::<_, Refusal>(FitsAsk {
                into: url.clone(),
                branch: branch.clone(),
                own: own.as_ref().map(|own| own.pr.clone()),
                files: changed.files,
                lines: changed.lines,
                rows: rows.collect(),
                because: because.clone(),
            })
        };
        let is_checked = Lanes::if_there(place.build())?.is_some_and(|lanes| {
            let steps = lanes.push(&cwd, Some(&url.repo));
            !steps.iter().all(Vec::is_empty)
        });
        let rows = match &own {
            Some(_) => &[][..],
            None => &along,
        };
        let again = is_checked
            .then(|| JoinArgs::again(&url, rows, because.as_deref()))
            .transpose()?;
        let mut unchecked = None;
        let joins = JoinedInto {
            request: url.clone(),
            only: match (into.draft, anew) {
                (true, _) => OnlyWhile::Draft,
                (false, true) => OnlyWhile::Open,
                (false, false) => OnlyWhile::Unhurried,
            },
        };
        let joined = here.join((&into, &joins), is_checked, goes_on, || {
            // One that began since this call looked.
            let under_way = Queue::of(place)?.runs.pushing_to(&url.repo, &into.branch)?;
            if let Some(push) = under_way.first() {
                let (id, what) = (push.entry.id, &push.entry.what);
                return Err(Refusal::new(format!(
                    "nothing is joined: run {id} of {owner} began to check a push to the branch of {url} just now. Run \
                     this again: it waits for its end",
                    owner = what.owner
                )));
            }
            let brings = brings()?;
            let told = place
                .daemon()
                .and_then(|daemon| Ok(ask::<FitsRoute>(daemon, &brings, ANSWER)?));
            match told {
                Ok(None) => {}
                Ok(Some(why)) => {
                    return Err(Refusal::new(format!(
                        "nothing is joined: {why}. Ask for a place of your own with `gh pr create`. A team lead alone has \
                         yours go into {url} all the same, with --because \"<why>\""
                    )));
                }
                Err(why) => unchecked = Some(why),
            }
            if let Some(why) = (!anew).then(|| taking.merges_soon()).flatten() {
                return Err(Refusal::new(format!("nothing is joined: {why}")));
            }
            if let Some(again) = &again {
                ctx.out.print(format_args!(
                    "The push waits for its checks. If this call is cut off, run this here once a message says that it is \
                     pushed:\n{again}\n"
                ))?;
            }
            Ok(())
        })?;
        if let Reached::Waits(said) = &joined.reached {
            ctx.out.print(format_args!(
                "{said}\n{} for the branch of {url}: once a message says that {} is pushed, run this here. It then writes the \
                 text, tells the author and records the rows:\n{}\n",
                joined.counted(),
                joined.head,
                JoinArgs::again(&url, rows, because.as_deref())?
            ))?;
            return Ok(ExitCode::from(QUEUED));
        }
        if let Reached::Now(said) = &joined.reached
            && !said.is_empty()
        {
            ctx.out.print(format_args!("{said}\n"))?;
        }
        ctx.out.print(format_args!(
            "{} put onto the branch of {url}, now at {}\n",
            joined.counted(),
            joined.head
        ))?;
        if let Some(why) = unchecked {
            ctx.out.print(format_args!(
                "Whether both are small enough for one request was not checked: {why}\n"
            ))?;
        }
        let piece = Piece {
            own: own.as_ref(),
            branch: &branch,
            joined: &joined,
            because: because.as_deref(),
        };
        // Merged or closed while this ran, it takes in no commit any more, and the own request has to stay.
        let read = github.pull_request(Some(&url.to_string()), None, &cwd);
        let state = read.map_err(|why| piece.unread(&url, &why))?.state;
        let open_no_more = || {
            Refusal::new(format!(
                "{url} is open no more, so it takes your commits in no longer: your own request stays as it was"
            ))
        };
        if state != PrState::Open {
            return Err(open_no_more());
        }
        if again.is_some() {
            // The checks took minutes, in which it may have left the list.
            let open = github.open_pulls(&url.repo);
            let open = open.map_err(|why| piece.unread(&url, &why))?;
            if !open.iter().any(|one| one.pr == url) {
                return Err(open_no_more());
            }
        }
        // The commits stand there now: what fails from here on is said, and the rest still runs.
        let mut post = Post {
            place,
            out: &mut *ctx.out,
        };
        let reads = || {
            let open = github.open_pulls(&url.repo)?;
            let there = open.into_iter().find(|one| one.pr == url);
            there
                .map(|one| one.body)
                .ok_or_else(|| Refusal::new(format!("{url} is open no more")))
        };
        let edits = |text: &str| {
            let edit = ["pr", "edit", &url.to_string(), "--body-file", "-"];
            here.gh(&edit, text)
        };
        Post::landed(
            piece.writes(reads, edits),
            format!("the text of {url}, which names what was joined"),
        );
        if author != co.session.id {
            Post::landed(
                co.rows_of(&url).map_err(Refusal::from).and_then(|rows| {
                    let task = co.store.load(&rows.task)?;
                    post.tell_piece(
                        &co,
                        &task,
                        &rows.rows,
                        piece.told(&url),
                        Kind::Prompt,
                    )
                }),
                format!("the notice to the author of {url}"),
            );
        }
        if let Some(own) = &own {
            Post::landed(
                co.goes_into(&own.pr, &url).map_err(Refusal::from),
                format!("the record that {} went into {url}", own.pr),
            );
        }
        match co.rows_go_along(&along, (&url, state)) {
            Ok(rows) if rows.is_empty() => {}
            Ok(rows) => post
                .out
                .print(format_args!("{url} is for {} too now\n", rows.join(", ")))?,
            Err(why) => Post::landed(
                Err(why.into()),
                format!("the record of the rows that {url} is for"),
            ),
        }
        if let Some(own) = &own {
            let (link, why) = (own.pr.to_string(), format!("Joined into {url}."));
            Post::landed(
                here.gh(&["pr", "close", &link, "--comment", &why], ""),
                format!("the end of {link}"),
            );
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl JoinArgs {
    /// The call that ends a join into `url` for `rows` once its commits stand there, as a shell takes it.
    fn again(
        url: &PullRequestRef,
        rows: &[JoinedRows],
        because: Option<&str>,
    ) -> Result<String, Refusal> {
        let url = url.to_string();
        let mut words = vec!["co", "pr", "join", url.as_str()];
        for row in rows.iter().flat_map(|one| &one.rows) {
            words.extend(["--row", row.as_str()]);
        }
        words.extend(because.into_iter().flat_map(|why| ["--because", why]));
        shlex::try_join(words).map_err(|error| {
            Refusal::new(format!("the call that ends this join: {error}"))
        })
    }

    /// Each of `rows` with its task.
    fn named(rows: &JoinedRows) -> impl Iterator<Item = Subtask> {
        let task = rows.task.parse().ok();
        let named = rows.rows.iter();
        named.filter_map(move |row| {
            Some(Subtask {
                task: task.clone()?,
                row: row.clone(),
            })
        })
    }

    /// Records that `url`, which merged, brought the work of the caller's rows `named`: those rows.
    fn brought(
        co: &mut Company<'_>,
        url: &PullRequestRef,
        named: &[String],
    ) -> Result<Vec<String>, Refusal> {
        if named.is_empty() {
            return Err(Refusal::new(format!(
                "{url} merged, so it takes in no commit. Where it brought work of yours: `co pr join {url} --row <row>`"
            )));
        }
        let joined = Vec::from_iter(co.rows_to_join(url, named, JoinInto::Merged)?);
        Ok(co.rows_go_along(&joined, (url, PrState::Merged))?)
    }
}

/// git and gh, as a member's shell runs them in a folder: a push is searched and held as any other.
pub(crate) struct Tools<'a> {
    pub(crate) folder: &'a Path,
    pub(crate) env: &'a Env,
}

/// What a join put onto a branch.
struct Joined {
    /// The subjects of the commits it brought, the newest first.
    subjects: Vec<String>,
    /// The branch's head after it.
    head: String,
    /// How they came there.
    reached: Reached,
}

/// How the commits of a join stand on the branch.
#[derive(Debug, PartialEq, Eq)]
pub enum Reached {
    /// An earlier join pushed them.
    Before,
    /// This one pushed them: what the push said.
    Now(String),
    /// They are checked still, and nobody waits for that: what the push said.
    Waits(String),
}

impl Reached {
    /// What became of a push that `ran`. The checks of one that `is_checked` outlive the call that waited for them.
    pub fn of(
        ran: Result<Done, RunError>,
        is_checked: bool,
    ) -> Result<Reached, RunError> {
        let done = match ran {
            Err(RunError::Timeout { deadline, .. }) if is_checked => {
                return Ok(Reached::Waits(format!(
                    "The checks of the push go on: this call waited {deadline:?} for them"
                )));
            }
            ran => ran?,
        };
        let said = done.said();
        if done.code == Some(QUEUED.into()) {
            return Ok(Reached::Waits(said));
        }
        done.checked().map(|_| Reached::Now(said))
    }
}

impl Joined {
    fn counted(&self) -> String {
        if matches!(self.reached, Reached::Before) {
            return "nothing new".to_owned();
        }
        match self.subjects.len() {
            0 => "nothing new".to_owned(),
            1 => "1 commit".to_owned(),
            many => format!("{many} commits"),
        }
    }
}

impl Tools<'_> {
    /// The name of the member in whose clone `folder` stands, as the folder below `work` has it; none for one elsewhere.
    fn member_at(folder: &Path, work: &Path) -> Option<String> {
        let [folder, work] = [folder, work]
            .map(|path| path.canonicalize().unwrap_or_else(|_| path.into()));
        let below = folder.strip_prefix(work).ok()?.components().next()?;
        Some(below.as_os_str().to_str()?.to_owned())
    }

    fn ran(&self, command: Run<'_>) -> Result<Done, RunError> {
        System::default()
            .run(&command.cwd(self.folder))
            .and_then(Done::checked)
    }

    /// What `git <args>` prints, trimmed.
    fn git(&self, args: &[&str]) -> Result<String, RunError> {
        let done = self.ran(Run::git(args, CALL).env(self.env.clone()))?;
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
    }

    /// Runs `gh <args>` with `input` on its standard input.
    pub(crate) fn gh(&self, args: &[&str], input: &str) -> Result<(), Refusal> {
        let argv = ["gh"].iter().chain(args).map(|&word| word.to_owned());
        let env = self.env.clone().past_closed_login();
        self.ran(Run::new(argv, CALL).env(env).input(input))?;
        Ok(())
    }

    /// What this folder's commits change since they left origin's `base`.
    fn changed(&self, base: &str) -> Result<Changed, RunError> {
        let since = Changed::since(base);
        let told = self.git(&[&Changed::ARGS[..], &[&since]].concat())?;
        Ok(Changed::from(told.as_str()))
    }

    /// Puts this folder's commits onto the branch of `into` by a merge, made in a folder of its own. Where they stand there
    /// already, an earlier join pushed them: nothing is left to push, and it `goes_on` with what they
    /// brought or is refused. Nothing is pushed where `checks` refuses it.
    fn join(
        &self,
        (into, joins): (&OpenPull, &JoinedInto),
        is_checked: bool,
        goes_on: impl FnOnce(&[String]) -> bool,
        checks: impl FnOnce() -> Result<(), Refusal>,
    ) -> Result<Joined, Refusal> {
        if !self
            .git(&["status", "--porcelain", "--untracked-files=no"])?
            .is_empty()
        {
            return Err(Refusal::new(
                "this folder has changes that no commit holds: commit them first",
            ));
        }
        let [theirs, base] =
            [&into.branch, &into.base].map(|branch| format!("refs/heads/{branch}"));
        let fetch = ["fetch", "--quiet", "origin", &theirs, &base];
        self.folder.fetches_main(|| self.git(&fetch).map(drop))?;
        let (theirs, own) = (
            self.git(&["rev-parse", "FETCH_HEAD"])?,
            self.git(&["rev-parse", "HEAD"])?,
        );
        // What the base brought is no work of this branch, by a merge of it or because the branch began there later.
        let base = format!("^refs/remotes/origin/{}", into.base);
        let brought = |range: &str| {
            let log = ["log", "--first-parent", "--no-merges", "--format=%s"];
            let told = self.git(&[&log[..], &[range, &base]].concat())?;
            Ok::<_, RunError>(told.lines().map(str::to_owned).collect::<Vec<_>>())
        };
        let range = format!("{theirs}..{own}");
        if self.git(&["rev-list", "--count", &range])? == "0" {
            let subjects = brought(&own)?;
            if goes_on(&subjects) {
                self.drops_branch(into, &theirs);
                return Ok(Joined {
                    subjects,
                    head: theirs,
                    reached: Reached::Before,
                });
            }
            return Err(Refusal::new(format!(
                "{} has every commit of this folder's branch",
                into.pr
            )));
        }
        checks()?;
        let subjects = brought(&range)?;
        let folder = tempfile::tempdir()
            .map_err(|e| Refusal::new(format!("no folder to join in: {e}")))?;
        let tree = Tree {
            of: self,
            path: folder.path().join("tree"),
        };
        self.git(&[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            &tree.named(),
            &theirs,
        ])?;
        let head = tree.joins(into, &own);
        // Its folder goes with `folder`; git's list of trees names it no longer. The commit stays in the clone.
        let removed = self.git(&["worktree", "remove", "--force", &tree.named()]);
        Post::landed(
            removed.map(drop).map_err(Refusal::from),
            format!("the end of the tree {}", tree.named()),
        );
        let head = head?;
        // The run that checks a commit takes none that no branch holds.
        self.git(&["update-ref", &Self::branch_for(into), &head])?;
        let reached = self.pushes((into, joins), &head, is_checked);
        if !matches!(reached, Ok(Reached::Waits(_))) {
            self.drops_branch(into, &head);
        }
        let reached = reached?;
        Ok(Joined {
            subjects,
            head,
            reached,
        })
    }

    /// The branch of the clone that holds a join into `into` until its push is over.
    fn branch_for(into: &OpenPull) -> String {
        format!("refs/heads/co-join/{}", into.pr.number)
    }

    /// Removes the branch that held a join into `into`, where `pushed` has its commit: another work tree of the clone may
    /// have a join there whose push goes on.
    fn drops_branch(&self, into: &OpenPull, pushed: &str) {
        let branch = Self::branch_for(into);
        let merged = format!("--merged={pushed}");
        let dropped = self
            .git(&["for-each-ref", "--format=%(objectname)", &merged, &branch])
            .and_then(|held| match held.as_str() {
                "" => Ok(()),
                held => self.git(&["update-ref", "-d", &branch, held]).map(drop),
            });
        Post::landed(
            dropped.map_err(Refusal::from),
            format!("the end of the branch {branch}"),
        );
    }

    /// Pushes `head` to the branch of `into`, once it passed its checks where it has some. The run that checks it reads
    /// this folder, which outlives the call.
    fn pushes(
        &self,
        (into, joins): (&OpenPull, &JoinedInto),
        head: &str,
        is_checked: bool,
    ) -> Result<Reached, Refusal> {
        let most = if is_checked { CHECKED } else { CALL };
        let to = format!("{head}:refs/heads/{}", into.branch);
        let push = Run::git(["push", "--quiet", "origin", &to], most);
        let command = push.env(Taking::tells(self.env, joins)?).cwd(self.folder);
        Ok(Reached::of(System::default().run(&command), is_checked)?)
    }
}

/// The work tree a join is made in.
struct Tree<'a> {
    of: &'a Tools<'a>,
    path: PathBuf,
}

impl Tree<'_> {
    fn named(&self) -> String {
        self.path.display().to_string()
    }

    /// Merges `own` into the tree, for the branch of `into`: the commit that it makes.
    fn joins(&self, into: &OpenPull, own: &str) -> Result<String, Refusal> {
        let here = Tools {
            folder: &self.path,
            env: self.of.env,
        };
        let who = here.git(&["log", "-1", "--format=%an%n%ae", own])?;
        let (name, mail) = who.split_once('\n').unwrap_or((&who, ""));
        let (name, mail) = (format!("user.name={name}"), format!("user.email={mail}"));
        if let Err(why) = here.git(&[
            "-c",
            &name,
            "-c",
            &mail,
            "merge",
            "--quiet",
            "--no-edit",
            own,
        ]) {
            let files = here.git(&["diff", "--name-only", "-z", "--diff-filter=U"])?;
            if files.is_empty() {
                return Err(why.into());
            }
            let branch = &into.branch;
            return Err(Refusal::new(format!(
                "nothing is pushed: your commits and those of {} change the same lines of {}. Merge origin/{branch} into \
                 your branch, solve them there and run this again",
                into.pr,
                files.split_terminator('\0').collect::<Vec<_>>().join(", ")
            )));
        }
        Ok(here.git(&["rev-parse", "HEAD"])?)
    }
}

/// A joined change, as the request that took it in tells of it.
struct Piece<'a> {
    /// The request it had.
    own: Option<&'a OpenPull>,
    /// Its branch.
    branch: &'a str,
    joined: &'a Joined,
    /// Why it goes in whatever its size, by a team lead.
    because: Option<&'a str>,
}

impl Piece<'_> {
    /// Why a join ends with its commits on the branch of `into` and the rest undone: whether that is open did not read.
    fn unread(&self, into: &PullRequestRef, why: &GitHubError) -> Refusal {
        let left = match self.own {
            Some(own) => format!(
                "Run this again: it goes on with the text, the notice and the end of {}",
                own.pr
            ),
            None => {
                "Look there, name your piece in its text and tell its author".to_owned()
            }
        };
        Refusal::new(format!(
            "your commits stand on the branch of {into}, but whether it is still open did not read: {why}. {left}"
        ))
    }

    /// Has `edits` write the piece into the text that `reads` finds, and looks whether it stands there: another join that
    /// had read the text before may have written over it.
    fn writes(
        &self,
        reads: impl Fn() -> Result<String, Refusal>,
        edits: impl Fn(&str) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        let mut held = reads()?;
        for _ in 0..WRITES {
            let Some(text) = self.listed(&held) else {
                return Ok(());
            };
            edits(&text)?;
            let now = reads().map_err(|why| {
                Refusal::new(format!(
                    "it was written, and whether it still stands there did not read: {why}"
                ))
            })?;
            // GitHub answers with the text from before the write: written once more, it could end what came since.
            if now == held {
                return Ok(());
            }
            held = now;
        }
        match self.listed(&held) {
            None => Ok(()),
            Some(_) => Err(Refusal::new(format!(
                "others wrote over it {WRITES} times: add your piece there by hand"
            ))),
        }
    }

    /// `body` with the piece in its list of what was joined, which stands at its end; none where it stands there already.
    fn listed(&self, body: &str) -> Option<String> {
        let mut text = body.trim_end().to_owned();
        let first = self
            .joined
            .subjects
            .last()
            .map_or("Its commits", String::as_str);
        let (what, from) = match self.own {
            Some(own) => (own.title.as_str(), format!(", from {}", own.pr)),
            None => (first, FromBranch(self.branch).to_string()),
        };
        if text.lines().any(|had| had.ends_with(&from)) {
            return None;
        }
        if !text.contains(JOINED) {
            text.push_str("\n\n");
            text.push_str(JOINED);
            text.push('\n');
        }
        text.push('\n');
        text.push_str(&format!("- {what}{from}"));
        text.push('\n');
        Some(text)
    }

    /// What the author of `into` reads.
    fn told(&self, into: &PullRequestRef) -> String {
        let mut text = format!(
            "**My commits stand on the branch of {into} now**, at {}: fetch it before you push. The request is one for \
             both: one set of checks, one set of reviews, one merge.\n",
            self.joined.head
        );
        for subject in &self.joined.subjects {
            write!(text, "\n- {subject}").ok();
        }
        if let Some(own) = self.own {
            write!(text, "\n\n{} is closed with a link to it.", own.pr).ok();
        }
        if let Some(because) = self.because {
            write!(text, "\n\nIt goes in whatever its size: {because}").ok();
        }
        text
    }
}

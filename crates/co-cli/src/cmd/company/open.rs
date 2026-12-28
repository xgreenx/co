//! `co change open`: the branch of the working folder becomes a change of a task, and its reviewers are named.

use std::{
    env,
    path::Path,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    AnsweredPoint,
    ChangeName,
    GitDir,
    Refusal,
    Sha,
    ShortSha as _,
    TaskId,
    company::places,
};
use co_github::{
    FoundRepo,
    GitReads as _,
    NotFound,
};
use co_messages::queue::QueueCheck;
use co_review::{
    change::Checkout,
    opened::Branch,
    pr_row::OpenRow,
};
use co_store::task::{
    Tasks as _,
    Turn,
};

use super::Post;
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::{
        BodyFile,
        Print,
    },
};

/// Open the branch of the working folder as a change of a task, under a number, `C-0001`. Its reviewers read the commit it
/// stands at, and give their verdicts by that number: `co verdict <task> C-0001 approve --sha <commit>`. After more commits,
/// open it again: it keeps its number, and is read at the new commit. It ends by `co change merge`, or by the merge or the
/// close of the pull request that shows it: `co` does not see a merge by git.
#[derive(Debug, Args)]
pub struct OpenArgs {
    /// The task.
    id: TaskId,
    /// The row of the task's plan it is for, once for each of several, in place of those named before; your only open
    /// row there without it. It takes the row for you.
    #[arg(long)]
    row: Vec<String>,
    /// How you build a point of the owner that a row names which this takes for you, once for each, as `co take` asks:
    /// `P-0001.2=as asked`, `P-0001.2=changed: <what>; why: <why>` or `P-0001.2=in <row>: <why>`.
    #[arg(long = "point", value_name = "point=answer")]
    points: Vec<AnsweredPoint>,
    /// What the change is and why, for its reviewers; - reads standard input.
    #[arg(long)]
    body_file: BodyFile,
}

impl Command for OpenArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(About::requests([]).rows(&self.row).within(&self.id))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let OpenArgs {
            id,
            row,
            points,
            body_file,
        } = self;
        let place = &ctx.company;
        let text = body_file.read()?;
        let here = env::current_dir()
            .map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
        let branch = place.branch_in(&here)?;
        let co = &mut place.judging(place.store(&checked)?)?;
        let open = row
            .iter()
            .map(|one| Ok(co.open_row(&id, one)?.beside(&row)));
        let rows = open.collect::<Result<Vec<OpenRow>, Refusal>>()?;
        let known = co.store.load(id.as_str())?;
        let standing = known
            .opened_on(&branch.repo, &branch.name)
            .map(|opened| ChangeName::from(opened.change));
        let rows = co.rows_answered(&id, standing.as_ref(), rows, &points)?;
        let opened = co.open_change(&id, &branch, &text)?;
        let name = ChangeName::from(opened.change);
        let mut post = Post {
            place,
            out: &mut *ctx.out,
        };
        let at = branch.head.short_sha();
        let from = opened.before.filter(|before| *before != branch.head);
        post.out.print(match from {
            Some(before) => format!(
                "{name}, branch {}, stands at {at} now, no longer at {}: it is read again there.\n",
                branch.name,
                before.short_sha()
            ),
            None => format!("{name} is branch {} at {at}.\n", branch.name),
        })?;
        let turn = opened.task.turns(co.carry.as_mut()).turn(&name)?;
        let missing = turn.map(|turn| turn.missing).unwrap_or_default();
        if !missing.is_empty() {
            let yes = co.asks_a_yes(&name, &branch.head)?;
            post.out.print(format_args!(
                "It needs the approve of: {}.{yes}\n",
                Turn::positions(&missing)
            ))?;
        }
        if opened.routed {
            let task = &opened.task;
            let opener = task.member_of(&co.session).unwrap_or(&co.session.id);
            post.routed(task, &name, opener)?;
        }
        post.rows_of(co, &id, &name, rows)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl crate::Company<'_> {
    /// The branch that `folder` stands on, from where it left the repository's main branch to its newest commit.
    pub fn branch_in(&self, folder: &Path) -> Result<Branch, Refusal> {
        let git = self.git()?;
        let name = git.current_branch(folder)?;
        if name.is_empty() {
            return Err(Refusal::new(
                "this checkout is on no branch: `git switch -c <name>` makes one of its commits.",
            ));
        }
        let FoundRepo { repo, main } = self.repository_in(folder)?;
        let clone = Checkout::at(folder);
        let head = clone.resolve("HEAD")?;
        let tip = clone.resolve(&main.in_clone()).map_err(|_| {
            Refusal::new(format!(
                "this clone of {repo} has no {}, whose name {} gives as the default branch's: fetch it first.",
                main.in_clone(),
                main.by
            ))
        })?;
        let base = clone.merge_base(&tip, &head)?;
        let files = clone.files(&base, &head)?;
        let sha = |commit: String| commit.parse::<Sha>().map_err(Refusal::of);
        Ok(Branch {
            files,
            repo,
            name,
            main: main.name,
            base: sha(base)?,
            head: sha(head)?,
        })
    }

    /// What `folder` is a clone of, without a call to GitHub.
    fn repository_in(&self, folder: &Path) -> Result<FoundRepo, Refusal> {
        let here = GitDir::of(folder).ok_or_else(|| {
            Refusal::new(format!("{} is no checkout of git.", folder.display()))
        })?;
        // The home that the daemon merges by: `co init` writes a checkout below it, whatever `HOME` says.
        FoundRepo::in_clone(&here, places(), &self.records_home()?).map_err(|why| {
            Refusal::new(match why {
                NotFound::NoOrigin => format!(
                    "{why}, so co does not know whose change this is: open it from a clone of one of the task's repositories."
                ),
                NotFound::NoMain(_) => format!("{why}."),
            })
        })
    }
}

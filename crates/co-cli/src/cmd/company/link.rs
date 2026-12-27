//! `co pr link`: a pull request linked to a task by its author, and the questions it puts to them.

use std::{
    env,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    PullRequestRef,
    PushCounts,
    Refusal,
    Sha,
    ShortSha as _,
    TaskId,
};
use co_github::{
    GitHub as _,
    GitReads as _,
};
use co_ledger::Consent;
use co_messages::{
    envelope::Kind,
    queue::QueueCheck,
};
use co_review::{
    answers::{
        Answering,
        AskedAt,
        Callers,
        GivenAnswers,
        NoCallers,
    },
    link::{
        Link,
        LinkedFrom,
        Linking,
    },
    look::{
        LookWords,
        OneLine,
    },
    pr_row::OpenRow,
};

use super::Post;
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::{
        callers::InClone,
        msg::{
            BodyFile,
            Print,
        },
    },
};

/// Link a PR to a task as its author, from the checkout of its branch; on the task that links it already, in the
/// place of a member who linked it wrongly. An outside author's PR links from a detached checkout at its head too.
#[derive(Debug, Args)]
pub struct LinkArgs {
    /// The task.
    id: TaskId,
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
    /// The checkout's commit, with --branch, as a harness member's client reads them inside its sandbox; read from
    /// the working folder otherwise.
    #[arg(long)]
    head: Option<Sha>,
    /// The checkout's branch, empty when detached; goes with --head.
    #[arg(long, requires = "head")]
    branch: Option<String>,
    /// The row of the task's plan it is for, once for each of several, in place of those named before; your only open
    /// row there without it. The link takes it for you.
    #[arg(long)]
    row: Vec<String>,
    /// The merged request that this one repairs, whoever wrote it: it is then for the rows of that one, ended or not, and
    /// needs no row of yours. Work beyond the repair takes a row of its own.
    #[arg(long, value_name = "MERGED", conflicts_with = "row")]
    mends: Option<PullRequestRef>,
    /// How to see one row work once it is live, in one line: the command to run, or where to look. The reviewers read it
    /// with the change, and whoever looks at the end goes by it. The row is the one that --row names, or the only one of
    /// the PR; on a PR that is linked, whoever took the row says it, and nothing else of the link changes.
    #[arg(long, value_name = "command|where", requires = "shows")]
    look: Option<OneLine>,
    /// What that has to show, in one line.
    #[arg(long, value_name = "what", requires = "look")]
    shows: Option<OneLine>,
    /// Your answers to the questions the link printed, a JSON file of the list it printed; - reads standard input.
    #[arg(long)]
    answers: Option<BodyFile>,
    /// Print the questions past the limit too.
    #[arg(long)]
    all: bool,
}

impl Command for LinkArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(
            About::requests([&self.url])
                .rows(&self.row)
                .within(&self.id),
        )
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let LinkArgs {
            id,
            url,
            head,
            branch,
            row,
            mends,
            look,
            shows,
            answers,
            all,
        } = self;
        let words = look.zip(shows).map(|(how, shows)| LookWords { how, shows });
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        let cwd = env::current_dir()
            .map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
        let mut post = Post {
            place,
            out: &mut *ctx.out,
        };
        let answers = answers.as_ref().map(BodyFile::read).transpose()?;
        let answers: Option<GivenAnswers> = answers
            .map(|text| text.parse())
            .transpose()
            .map_err(|e| Refusal::new(format!("--answers {e}")))?;
        let followed = InClone::now(place);
        let callers: &dyn Callers = followed.as_ref().map_or(&NoCallers, |clone| clone);
        let co = &mut place.judging(place.store(&checked)?)?;
        if let Some(words) = &words
            && co.links(&id, &url)?
        {
            co.say_look(&id, &url, &row, words)?;
            post.out.print(co.asks_looks(&id, &url)?)?;
            return Ok(ExitCode::SUCCESS);
        }
        let open = row
            .iter()
            .map(|one| Ok(co.open_row(&id, one)?.beside(&row)));
        let rows = open.collect::<Result<Vec<OpenRow>, Refusal>>()?;
        let mended = mends.map(|merged| co.mended(&id, &merged)).transpose()?;
        let linking = co.may_link(id.as_str(), &url)?;
        if linking == Linking::Again {
            post.out
                .print(format_args!("{url} is linked to {id} already, by you.\n"))?;
            match &mended {
                Some(mended) => post.mends(co, &id, &url, mended)?,
                None => post.rows_of(co, &id, &url, rows)?,
            }
            if answers.is_some() || co.asks_authors()? {
                let pr = github.pull_request(Some(&url.to_string()), None, &cwd)?;
                let linted = post.linted(&pr)?;
                let sha = pr.head_sha;
                let at = AskedAt {
                    task_id: id.as_str(),
                    pr: &url,
                    sha: &sha,
                    callers,
                    linted: linted.as_ref(),
                };
                let given = answers.as_ref().map(|answers| Answering {
                    answers,
                    owner: place,
                });
                let asked = co.ask_author(&github, at, given, all)?;
                post.asked(co, &id, &url, &asked)?;
            }
            post.out.print(co.asks_looks(&id, &url)?)?;
            post.unagreed(Consent::questions(co.build, &github, &url, id.as_str()))?;
            return Ok(ExitCode::SUCCESS);
        }
        let named = |branch: String| Some(branch).filter(|branch| !branch.is_empty());
        let from = match head {
            Some(head) => LinkedFrom {
                branch: branch.and_then(named),
                head: Some(head),
            },
            None => {
                let git = place.git()?;
                LinkedFrom {
                    branch: named(git.current_branch(&cwd)?),
                    head: git.commit(&cwd, "HEAD")?,
                }
            }
        };
        let pr = github.pull_request(Some(&url.to_string()), None, &cwd)?;
        let default = if co.base_rule(&pr) {
            Some(github.repo_default_branch(&pr.reference.repo)?)
        } else {
            None
        };
        let files = github.changed_files(&pr)?;
        let pushed = co.read_on_push(&github, id.as_str(), &pr, &files)?;
        let linked = Link {
            files,
            default,
            pr,
            from,
            pushed: pushed.clone(),
        };
        let sha = linked.pr.head_sha.clone();
        let pr = linked.pr.clone();
        let linked = co.link(id.as_str(), &linked)?;
        let task = &linked.task;
        if let Some(PushCounts { push, sha, .. }) = &pushed {
            post.out.print(format_args!(
                "The verdicts on {push} at {} count on {url}, whose change is the same.\n",
                sha.short_sha()
            ))?;
        }
        if linked.routed {
            let linker = task.member_of(&co.session).unwrap_or(&co.session.id);
            post.routed(task, &url, linker)?;
        }
        match &mended {
            Some(mended) => post.mends(co, &id, &url, mended)?,
            None => post.rows_of(co, &id, &url, rows)?,
        }
        let author = co.session.id.clone();
        post.last_row(co, &id, &author, &[]);
        if let Linking::Corrects(before) = linking {
            let name = |member: &str| {
                task.names
                    .get(member)
                    .cloned()
                    .unwrap_or_else(|| member.to_owned())
            };
            let (was, author) = (name(&before), name(task.member_id(&co.session.id)));
            post.out.print(format_args!(
                "{url} is linked to {id} by you now, no longer by {was}: a verdict {was} gave there does not \
                 count; it records its review again.\n"
            ))?;
            let text = format!(
                "{id}: {author} is the author of {url} now, in your place, and a verdict you gave there does \
                 not count. If you review it, record your review again. If you wrote it, give no verdict: run \
                 `co pr link {id} {url}` from the checkout of its branch before {author} self-reviews it."
            );
            Post::landed(
                post.tell(&before, text, Kind::Notice),
                format!("the notice to {before}"),
            );
        }
        if let Some(words) = &words {
            co.say_look(&id, &url, &row, words)?;
        }
        let linted = post.linted(&pr)?;
        let at = AskedAt {
            task_id: id.as_str(),
            pr: &url,
            sha: &sha,
            callers,
            linted: linted.as_ref(),
        };
        let given = answers.as_ref().map(|answers| Answering {
            answers,
            owner: place,
        });
        let asked = co.ask_author(&github, at, given, all)?;
        post.asked(co, &id, &url, &asked)?;
        post.out.print(co.asks_looks(&id, &url)?)?;
        post.unagreed(Consent::questions(co.build, &github, &url, id.as_str()))?;
        Ok(ExitCode::SUCCESS)
    }
}

//! `co pr link`: a pull request linked to a task by its author, and the questions it puts to them.

use std::{
    env,
    path::Path,
    process::ExitCode,
    slice,
};

use clap::Args;
use co_core::{
    AnsweredPoint,
    ChangeName,
    DecisionId,
    LacksNote,
    NamesChange as _,
    PullRequestRef,
    PushCounts,
    Refusal,
    Sha,
    ShortSha as _,
    TaskId,
    company::PROGRAM_REPOSITORY,
};
use co_github::{
    Answers,
    GitHub,
    GitReads as _,
    PullRequest,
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
    company::Company,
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
use co_store::task::{
    Of,
    Tasks as _,
};

use super::{
    Post,
    Rows,
};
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
use co_review::own_piece::ActOn;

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
    pub(crate) row: Vec<String>,
    /// The merged request that this one repairs, whoever wrote it: it is then for the rows of that one, ended or not, and
    /// needs no row of yours. Work beyond the repair takes a row of its own.
    #[arg(long, value_name = "MERGED", conflicts_with = "row")]
    mends: Option<PullRequestRef>,
    /// The owner's decision by which it is to merge, where the merge is theirs: the architect and the security auditor say
    /// by it that its words cover the change. On a PR that is linked, whoever linked it, a team lead or a manager names it, and
    /// nothing else of the link changes.
    #[arg(long, value_name = "P-…")]
    decision: Option<DecisionId>,
    /// How you build a point of the owner that a row names which the link takes for you, once for each, as `co take` asks:
    /// `P-0001.2=as asked`, `P-0001.2=changed: <what>; why: <why>` or `P-0001.2=in <row>: <why>`.
    #[arg(long = "point", value_name = "point=answer", conflicts_with = "mends")]
    pub(crate) points: Vec<AnsweredPoint>,
    /// How to see one row work once it is live, in one line: the command to run, or where to look. The reviewers read it
    /// with the change, and whoever looks at the end goes by it. The row is the one that --row names, or the only one of
    /// the PR; on a PR that is linked, whoever took the row says it, and nothing else of the link changes.
    #[arg(long, value_name = "command|where", requires = "shows")]
    pub(crate) look: Option<OneLine>,
    /// What that has to show, in one line.
    #[arg(long, value_name = "what", requires = "look")]
    pub(crate) shows: Option<OneLine>,
    /// Your answers to the questions the link printed, a JSON file of the list it printed; - reads standard input.
    #[arg(long)]
    pub(crate) answers: Option<BodyFile>,
    /// Print the questions past the limit too.
    #[arg(long)]
    all: bool,
}

/// What the author of a linked request is asked, with the answers that this command brings.
struct AsksAuthor<'a, G> {
    id: &'a TaskId,
    url: &'a PullRequestRef,
    github: &'a G,
    callers: &'a dyn Callers,
    answers: Option<&'a GivenAnswers>,
    /// Whether the questions past the limit are printed too.
    all: bool,
}

impl<G: GitHub> AsksAuthor<'_, G> {
    /// Keeps the answers, whose changed points `post` puts to the owner, and prints the questions that are open at the head
    /// of `pr`.
    fn ask(
        &self,
        post: &mut Post<'_, '_>,
        co: &Company<'_>,
        pr: &PullRequest,
    ) -> Result<(), Refusal> {
        let linted = post.linted(pr)?;
        let kept = post.place.kept(pr)?;
        let at = AskedAt {
            task_id: self.id.as_str(),
            pr: self.url,
            sha: &pr.head_sha,
            callers: self.callers,
            linted: linted.as_ref(),
            kept: kept.as_ref(),
        };
        let owner = post.place;
        let given = self.answers.map(|answers| Answering { answers, owner });
        let told = co.ask_author(self.github, at, given, self.all)?;
        post.asked(co, at, &told)?;
        if pr.reference.repo.as_str() == PROGRAM_REPOSITORY {
            // A reminder alone: what was asked and kept above stands without it.
            match self.github.changed_files(pr) {
                Ok(files) => {
                    if let Some(lacks) = LacksNote::of(&files) {
                        post.out.print(format_args!("{lacks}\n"))?;
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "whether the change has a note is not known");
                }
            }
        }
        Ok(())
    }
}

impl LinkArgs {
    /// The link of `url` to `id`, with nothing said of it.
    pub(crate) fn of(id: TaskId, url: PullRequestRef) -> LinkArgs {
        LinkArgs {
            id,
            url,
            head: None,
            branch: None,
            row: Vec::new(),
            mends: None,
            decision: None,
            points: Vec::new(),
            look: None,
            shows: None,
            answers: None,
            all: false,
        }
    }

    /// What the checkout `folder` stands on.
    pub(crate) fn here(
        place: &crate::Company<'_>,
        folder: &Path,
    ) -> Result<LinkedFrom, Refusal> {
        let git = place.git()?;
        let branch = Some(git.current_branch(folder)?);
        Ok(LinkedFrom {
            branch: branch.filter(|branch| !branch.is_empty()),
            head: git.commit(folder, "HEAD")?,
        })
    }

    /// The link of `pr` to `id` from `from`, with what `github` tells of it.
    pub(crate) fn gathered(
        co: &Company<'_>,
        github: &impl GitHub,
        id: &TaskId,
        (pr, from): (PullRequest, LinkedFrom),
    ) -> Result<Link, Refusal> {
        let default = if co.base_rule(&pr) {
            Some(github.repo_default_branch(&pr.reference.repo)?)
        } else {
            None
        };
        let files = github.changed_files(&pr)?;
        let pushed = co.read_on_push(github, id.as_str(), &pr, &files)?;
        let coworkers = pr.outside() && {
            let of = &pr.reference;
            let heads = github.heads(slice::from_ref(of)).and_then(Answers::whole);
            // The daemon asks again where GitHub gives no answer.
            heads.is_ok_and(|heads| heads.get(of).is_some_and(|head| head.member))
        };
        Ok(Link {
            files,
            default,
            pr,
            from,
            pushed,
            coworkers,
        })
    }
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

    fn acts_on(&self) -> Option<ActOn> {
        let work = ActOn::work().rows(&self.id, &self.row);
        Some(work.change(self.url.clone().into()))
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
            decision,
            points,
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
        let asks = AsksAuthor {
            id: &id,
            url: &url,
            github: &github,
            callers: followed.as_ref().map_or(&NoCallers, |clone| clone),
            answers: answers.as_ref(),
            all,
        };
        let co = &mut place.judging(place.store(&checked)?)?;
        let decided =
            |co: &mut Company<'_>, post: &mut Post<'_, '_>| -> Result<(), Refusal> {
                if let Some(decision) = decision {
                    co.decides(&id, &url, decision)?;
                    post.out
                        .print(format_args!("{url} is to merge by {decision}.\n"))?;
                }
                Ok(())
            };
        let is_linked = co.links(&id, &url)?;
        let named = decision.is_some() && is_linked;
        // Before the first write: a link whose decision is refused is no link.
        if let Some(decision) = decision {
            co.may_decide(&id, &url, decision)?;
        }
        let links_more = !row.is_empty() || mends.is_some() || !points.is_empty();
        if named && words.is_none() && answers.is_none() && !links_more {
            decided(co, &mut post)?;
            return Ok(ExitCode::SUCCESS);
        }
        // Who may not name the decision goes on to the link: it may correct the author, who names it then.
        if let Some(words) = &words
            && is_linked
            && (!named || co.may_name_decision(&id, &url)?)
        {
            co.say_look(&id, &url, &row, words)?;
            decided(co, &mut post)?;
            post.out.print(co.asks_looks(&id, &url)?)?;
            return Ok(ExitCode::SUCCESS);
        }
        let rows = co.open_rows(&id, &row)?;
        let mended = mends.map(|merged| co.mended(&id, &merged)).transpose()?;
        let rows = match mended {
            Some(_) => rows,
            None => co.rows_answered(&id, Some(&url.name()), rows, &points)?,
        };
        if row.is_empty() {
            place.in_chat_of((&id, rows.iter().map(OpenRow::id)), Some(url.name()))?;
        }
        let linking = co.may_link(id.as_str(), &url)?;
        if linking == Linking::Again && !co.awaits_link(&id, &url.repo)? {
            if decision.is_some() {
                co.names_decision(&co.store.load(id.as_str())?, &url)?;
            }
            post.out
                .print(format_args!("{url} is linked to {id} already, by you.\n"))?;
            match &mended {
                Some(mended) => post.mends(co, &id, &url, mended)?,
                None => post.rows_of(co, &id, &url, rows)?,
            }
            decided(co, &mut post)?;
            if answers.is_some() || co.asks_authors(Some(&url.repo))? {
                let pr = github.pull_request(Some(&url.to_string()), None, &cwd)?;
                asks.ask(&mut post, co, &pr)?;
            }
            post.out.print(co.asks_looks(&id, &url)?)?;
            post.unagreed(Consent::questions(co.build, &github, &url, id.as_str()))?;
            return Ok(ExitCode::SUCCESS);
        }
        let from = match head {
            Some(head) => LinkedFrom {
                branch: branch.filter(|branch| !branch.is_empty()),
                head: Some(head),
            },
            None => LinkArgs::here(place, &cwd)?,
        };
        let pr = github.pull_request(Some(&url.to_string()), None, &cwd)?;
        // A link whose look is refused is no link either.
        if let Some(words) = &words {
            let task = co.store.load(id.as_str())?;
            let opened = task.opened_on(&url.repo, &pr.head_branch);
            // One from outside shows no change of the company's.
            let opened = opened.filter(|_| !pr.outside());
            let shown = opened.map(|opened| ChangeName::from(opened.change));
            let shown = shown
                .iter()
                .flat_map(|change| task.rows_of(change, Of::Any));
            let named = rows.iter().map(OpenRow::id);
            let mended = mended.iter().flat_map(|mended| &mended.rows);
            let more: Vec<String> = named
                .chain(mended.chain(shown).map(String::as_str))
                .map(str::to_owned)
                .collect();
            co.row_to_see(&id, &url, (&row, &more), words)?;
        }
        let linked = LinkArgs::gathered(co, &github, &id, (pr, from))?;
        let pushed = linked.pushed.clone();
        let pr = linked.pr.clone();
        let linked = co.link(id.as_str(), &linked)?;
        let task = &linked.task;
        if let Some(change) = linked.shows {
            post.out.print(format_args!(
                "{url} shows {change} from now on: both name one change, and the verdicts given on either count.\n"
            ))?;
        }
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
        // By now the caller is who linked it, who may name its decision.
        decided(co, &mut post)?;
        let author = co.session.id.clone();
        post.last_row(co, &id, &author);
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
                "{id}: {author} is the author of {url} now, in place of {was}, and a verdict {was} gave there does \
                 not count. If {was} wrote it, `co pr link {id} {url}` from the checkout of its branch sets that right, before \
                 {author} self-reviews it."
            );
            Post::landed(
                post.tell_piece(co, Rows::none(task), text, Kind::Notice),
                format!("the notice to {before}"),
            );
        }
        if let Some(words) = &words {
            co.say_look(&id, &url, &row, words)?;
        }
        asks.ask(&mut post, co, &pr)?;
        post.out.print(co.asks_looks(&id, &url)?)?;
        post.unagreed(Consent::questions(co.build, &github, &url, id.as_str()))?;
        Ok(ExitCode::SUCCESS)
    }
}

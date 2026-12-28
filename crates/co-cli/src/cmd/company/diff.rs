//! `co pr diff`: a pull request's change as its reviewer reads it.

use std::{
    env,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Args;
use co_callers::Shelf;
use co_core::{
    PullRequestRef,
    Refusal,
    Sha,
    Subject,
    SubjectError,
};
use co_github::{
    GitHub,
    Source,
};
use co_lints::LintRules;
use co_messages::queue::QueueCheck;
use co_review::{
    answers::{
        Callers,
        NoCallers,
    },
    change::{
        AtHand,
        Checkout,
    },
    company::Company,
    diff::{
        DiffAsk,
        Whole,
    },
};
use co_store::store::ReadStore;

use crate::{
    Checked,
    Command,
    Context,
    cmd::{
        callers::InClone,
        doers::FetchesAs as _,
        lints::LintsHere as _,
        msg::Print,
    },
};

/// The PR's change as a seat reviews it: its base, head, merge base, files and diff from a clone, and none
/// of its title, description or thread. A file that the `.gitattributes` of the default branch mark
/// `linguist-generated` is named with its size, in place of its text.
#[derive(Debug, Args)]
pub struct DiffArgs {
    /// PR link. A push has none: `co pr push` without --seen prints its change.
    #[arg(value_parser = DiffArgs::pull_request)]
    pr: PullRequestRef,
    /// A clone of the PR's repository; default: the current directory. A commit it lacks is fetched beside it.
    #[arg(long, default_value = ".")]
    clone: PathBuf,
    /// Only the change since the head of your own last typed verdict on the PR, while your since-reads in a row
    /// stay at most 3 and within 30% of the PR's patch; past that, or with no such verdict, the whole change under a
    /// line that says why.
    #[arg(long)]
    since: bool,
    /// Manager only: the position of the subagent it runs, whose verdicts `--since` and the printed findings
    /// follow.
    #[arg(long = "for")]
    on_behalf: Option<String>,
}

impl Command for DiffArgs {
    fn queue(&self) -> QueueCheck {
        // It records which questions it put, and waits on nothing.
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        let cwd = env::current_dir()
            .map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
        let co = place.showing()?;
        let acting = || place.judging(place.store(&checked)?);
        let source = Source::github(place.build().fetches_as());
        let followed = InClone::at(place, &cwd.join(&self.clone));
        ctx.out.print(self.diff(
            &co,
            acting,
            (&github, &source, followed),
            (&cwd, &place.state_dir()?),
        )?)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl DiffArgs {
    /// A PR link; a push is sent to the command that prints its change.
    fn pull_request(text: &str) -> Result<PullRequestRef, String> {
        match text.parse::<Subject>() {
            Ok(Subject::Push(push)) => Err(format!(
                "{push} has no pull request: `co pr push {push} --sha <commit> --from <clone>` without --seen prints its \
                 change, its commits and what it lacks, with the digest its pusher sees."
            )),
            _ => text.parse().map_err(|e: SubjectError| e.to_string()),
        }
    }

    /// The PR's change as `co pr diff` prints it, the PR read from `github` in the folder `cwd` and its commits, where the
    /// clone lacks one, from `source`. Behind it stand the questions its reader answers with a verdict, recorded in what
    /// `acting` gives, or why they were not put: the change is read all the same.
    pub fn diff<'c>(
        self,
        co: &Company<'_, ReadStore>,
        acting: impl FnOnce() -> Result<Company<'c>, Refusal>,
        (github, source, followed): (&impl GitHub, &Source, Option<InClone>),
        (cwd, state): (&Path, &Path),
    ) -> Result<String, Refusal> {
        let DiffArgs {
            pr,
            clone,
            since,
            on_behalf,
        } = self;
        let pull = github.pull_request(Some(&pr.to_string()), None, cwd)?;
        let commits: Vec<&Sha> =
            [&pull.head_sha].into_iter().chain(&pull.base_sha).collect();
        let clone = AtHand::of(Checkout::at(clone), source, &pr.repo, &commits).marked(
            github,
            &pr.repo,
            (&pull.base, pull.base_sha.as_ref()),
        );
        let whole = Whole::of(&pull, clone.checkout())?;
        let asked = DiffAsk {
            pr: &pull,
            clone: clone.checkout(),
            whole: &whole,
            since,
            on_behalf: on_behalf.as_deref(),
        };
        let mut change = co.diff(&asked)?;
        // The daemon parses no stranger's text, so what the lints find in a request from outside the company is read here.
        if pull.outside() {
            change.push_str(&match LintRules::of(co.build) {
                Ok(rules) => {
                    let shelf =
                        Shelf::of(state, &pr.repo).telling(pr.number, &pull.head_sha)?;
                    whole.linted_here((&pr.repo, clone.checkout().path()), &shelf, &rules)
                }
                Err(why) => format!("the lints did not read this request: {why}\n"),
            });
        }
        // The change is read all the same where what it is for does not read.
        let change = match co.handed(&asked) {
            Ok(Some(handed)) => handed + &change,
            Ok(None) => change,
            Err(why) => format!("what this change is for did not read: {why}\n{change}"),
        };
        let followed = followed.map(|one| one.over(clone.checkout(), &pull));
        let callers: &dyn Callers = followed.as_ref().map_or(&NoCallers, |one| one);
        let put = acting().and_then(|co| {
            Ok(co.ask_reader(github, &pull, callers, on_behalf.as_deref())?)
        });
        Ok(match put {
            Ok(None) => change,
            // Whoever sees the top of a long change alone knows of them too.
            Ok(Some(questions)) => {
                format!(
                    "read the end of this before your verdict: what to look at, and the questions it answers\n{change}\n{questions}"
                )
            }
            Err(why) => {
                format!("{change}\nthe questions of your role were not put: {why}\n")
            }
        })
    }
}

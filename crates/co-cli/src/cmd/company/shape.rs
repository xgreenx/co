//! `co shape`: a fresh architect's answer to one question about the design of a row.

use std::{
    env,
    fs,
    process::ExitCode,
    time::Instant,
};

use clap::{
    ArgGroup,
    Args,
    Subcommand,
};
use co_core::{
    ARCHITECT,
    PullRequestRef,
    Refusal,
    ShapeAsked,
    ShortSha as _,
    System,
    TaskId,
};
use co_github::{
    GitHub as _,
    GitReads as _,
};
use co_messages::queue::QueueCheck;
use co_review::shape::{
    Looked,
    ShapeCount,
    ShapeToml,
    Told,
};
use co_roles::roles::TaskPin;
use co_staff::{
    agent::Folders,
    architect::Architect,
};

use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::{
        BodyFile,
        Print as _,
    },
    main_head::MainHead,
};

/// Let a fresh architect look at the design of a row that you have, once on its shape in words before the code and once
/// on the code of its first request. It knows its card, what the row gives and what was decided of it, and gets one
/// question. Its answer is a proposal.
#[derive(Debug, Args)]
pub struct ShapeArgs {
    #[command(subcommand)]
    what: What,
}

#[derive(Debug, Subcommand)]
enum What {
    /// Ask about a row of yours, from a clone of its repository. It takes some two minutes.
    Ask(AskArgs),
    /// You take what the last answer proposes.
    Taken(ShapedRow),
    /// You don't, and why: the next question about the row says so.
    Not {
        #[command(flatten)]
        at: ShapedRow,
        /// Why, in one line.
        why: String,
    },
    /// What came of the questions: how many were asked, taken and not, what they took, and which rows were not asked about.
    /// It knows those alone that have as many points as `shape.toml` says.
    Count {
        /// Over how many days.
        #[arg(long, default_value_t = 30)]
        days: u16,
    },
}

/// The row a shape is of.
#[derive(Debug, Args)]
struct ShapedRow {
    /// The task.
    id: TaskId,
    /// The row's short name, the first word of its first cell.
    row: String,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("looked").required(true).args(["body_file", "code"])))]
struct AskArgs {
    #[command(flatten)]
    at: ShapedRow,
    /// The shape in words, before the code; - reads standard input.
    #[arg(long, value_name = "path")]
    body_file: Option<BodyFile>,
    /// The request whose code it reads, checked out here at its head.
    #[arg(long, value_name = "url")]
    code: Option<PullRequestRef>,
}

impl What {
    fn at(&self) -> Option<&ShapedRow> {
        match self {
            What::Ask(ask) => Some(&ask.at),
            What::Taken(at) | What::Not { at, .. } => Some(at),
            What::Count { .. } => None,
        }
    }
}

impl Command for ShapeArgs {
    /// A count writes nothing, so it waits on no queue.
    fn queue(&self) -> QueueCheck {
        match self.what {
            What::Count { .. } => QueueCheck::Read,
            _ => QueueCheck::Forward,
        }
    }

    fn about(&self) -> Option<About> {
        let at = self.what.at()?;
        Some(About::default().rows([&at.row]).within(&at.id))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let settings = ShapeToml::of(place.build())?;
        let unset = || Refusal::new("no settings say what is asked about a shape.");
        let out = &mut *ctx.out;
        match self.what {
            What::Count { days } => {
                let settings = settings.ok_or_else(unset)?;
                out.print(ShapeCount::of(place.reader()?, &settings, days)?)?;
            }
            What::Taken(at) => {
                place
                    .acting(place.store(&checked)?)?
                    .settle_shape(&at.id, &at.row, None)?;
                out.print(format_args!("Noted: taken.\n"))?;
            }
            What::Not { at, why } => {
                let mut co = place.acting(place.store(&checked)?)?;
                co.settle_shape(&at.id, &at.row, Some(&why))?;
                out.print(format_args!("Noted: not taken.\n"))?;
            }
            What::Ask(ask) => {
                let settings = settings.ok_or_else(unset)?;
                let mut co = place.acting(place.store(&checked)?)?;
                let ShapedRow { id, row } = &ask.at;
                let here = env::current_dir()
                    .map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
                let words = ask.body_file.as_ref().map(BodyFile::read).transpose()?;
                let files = match &ask.code {
                    None => Vec::new(),
                    Some(url) => {
                        let github = place.github()?;
                        let pr =
                            github.pull_request(Some(&url.to_string()), None, &here)?;
                        if place.git()?.commit(&here, "HEAD")?.as_ref()
                            != Some(&pr.head_sha)
                        {
                            return Err(Refusal::new(format!(
                                "check {url} out here at {} first: the architect reads this folder.",
                                pr.head_sha.short_sha()
                            )));
                        }
                        github.changed_files(&pr)?
                    }
                };
                let looked = match (&words, &ask.code) {
                    (_, Some(pr)) => Looked::Code { pr, files: &files },
                    (words, None) => Looked::Words(words.as_deref().unwrap_or_default()),
                };
                let posed = co.pose(&settings, id, row, looked)?;
                let main = place.main_checkout()?;
                let pin = MainHead::of(place.env(), &main).pin()?;
                let card = TaskPin::new(&main, &pin.parse().map_err(Refusal::of)?)
                    .card(ARCHITECT);
                let card = fs::read_to_string(&card).map_err(|e| {
                    Refusal::new(format!(
                        "the architect's card of main's newest commit: {e}: {}. `co roles card` puts it there.",
                        card.display()
                    ))
                })?;
                let home = place.home()?;
                let architect = Architect {
                    card,
                    text: posed.text,
                    folder: Folders::of(&[here], home).map_err(Refusal::of)?,
                    effort: settings.effort.clone(),
                    dollars: settings.dollars,
                    within: settings.within(),
                };
                let began = Instant::now();
                let answered = architect.answer(&System::default(), home, place.env());
                let seconds = began.elapsed().as_secs();
                let spent = match &answered {
                    Ok(answer) => Some(&answer.spent),
                    Err(error) => {
                        tracing::warn!(%error, "co shape: no answer came");
                        error.spent()
                    }
                };
                if let Some(spent) = spent {
                    place.add_job(&spent.job(place.now()))?;
                }
                let asked = ShapeAsked {
                    row: posed.row,
                    pr: ask.code.clone(),
                    seconds,
                    cents: spent
                        .map_or(0, |spent| (spent.tokens.usd * 100.0).round() as u64),
                    answer: answered.ok().map(|answer| answer.text),
                };
                out.print(Told {
                    task: id,
                    asked: &asked,
                })?;
                co.note_shape(id, asked)?;
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

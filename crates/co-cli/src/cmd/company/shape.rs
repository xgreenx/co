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
    ChangeName,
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
use co_messages::{
    envelope::Kind,
    queue::QueueCheck,
};
use co_review::shape::{
    Looked,
    ShapeToml,
    Told,
};
use co_roles::roles::TaskPin;
use co_staff::{
    agent::Folders,
    architect::Architect,
};
use co_store::roster::Roster;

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

/// Let an architect with an empty memory look at the design of a row, once on its shape in words before the code and once
/// on the code of a request. It knows its card, what the row gives and what was decided of it, and gets one question. Its
/// answer is a proposal, for whoever has the row and for the architect who reviews it.
#[derive(Debug, Args)]
pub struct ShapeArgs {
    #[command(subcommand)]
    what: What,
}

#[derive(Debug, Subcommand)]
enum What {
    /// Ask about a row, from a clone of its repository. It takes some two minutes.
    Ask(AskArgs),
    /// The proposal of the last answer is taken.
    Taken(ShapedRow),
    /// It is not, and why: the next question about the row says so.
    Not {
        #[command(flatten)]
        at: ShapedRow,
        /// Why, in one line.
        why: String,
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
    /// An architect that the shape goes to with the answer below it, as one message that asks for a yes.
    #[arg(long, value_name = "member", requires = "body_file")]
    to: Option<String>,
    /// The request whose code it reads, checked out here at its head.
    #[arg(long, value_name = "url")]
    code: Option<PullRequestRef>,
}

impl What {
    fn at(&self) -> &ShapedRow {
        match self {
            What::Ask(ask) => &ask.at,
            What::Taken(at) | What::Not { at, .. } => at,
        }
    }
}

impl Command for ShapeArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        let at = self.what.at();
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
                        let base = pr.base_sha.as_ref().ok_or_else(|| {
                            Refusal::new(format!(
                                "GitHub tells no base commit of {url}: ask again."
                            ))
                        })?;
                        let change =
                            github.whole_compare(&url.repo, base, &pr.head_sha)?;
                        if change.files.is_empty() {
                            return Err(Refusal::new(format!(
                                "{url} changes nothing beside its base."
                            )));
                        }
                        change.files
                    }
                };
                let looked = match (&words, &ask.code) {
                    (_, Some(pr)) => Looked::Code { pr, files: &files },
                    (words, None) => Looked::Words(words.as_deref().unwrap_or_default()),
                };
                if let Some(to) = &ask.to {
                    let staff = Roster::of(&**place.reader()?)?;
                    let member = staff.member(to).or_else(|| staff.by_session(to));
                    if to != ARCHITECT
                        && member.is_none_or(|member| member.role != ARCHITECT)
                    {
                        return Err(Refusal::new(format!("{to} is no architect.")));
                    }
                }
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
                    // The answer is paid for: it is told and kept all the same.
                    if let Err(error) = place.add_job(&spent.job(place.now())) {
                        tracing::warn!(%error, "co shape: `co usage` does not count this job");
                    }
                }
                let (answer, failed) = match answered {
                    Ok(answer) => (Some(answer.text), None),
                    Err(error) => (None, Some(error.to_string())),
                };
                let asked = ShapeAsked {
                    row: posed.row,
                    pr: ask.code.clone().map(|code| ChangeName::from(code).into()),
                    seconds,
                    answer,
                    failed,
                };
                let asked = co.without_credentials(asked);
                let told = Told {
                    task: id,
                    asked: &asked,
                    open: true,
                }
                .to_string();
                out.print(&told)?;
                co.note_shape(id, asked)?;
                if let Some((to, shape)) = ask.to.as_deref().zip(words) {
                    let text = format!("{}\n\n---\n\n{told}", shape.trim_end());
                    let sent = place.tell(to, text, Kind::Ask).map_err(|why| {
                        Refusal::new(format!(
                            "the answer is kept, the shape is not sent: {why}\nSend it by `co msg send {to}`."
                        ))
                    })?;
                    out.print(format_args!("sent to {sent}\n"))?;
                }
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

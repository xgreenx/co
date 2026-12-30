//! `co pr take` and `co change take`: a review taken; `co pr leave` and `co change leave`: one given back.

use std::{
    fmt::{
        self,
        Write as _,
    },
    fs,
    num::NonZeroUsize,
    path::Path,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    ChangeName,
    CompanyRoles,
    PullRequestRef,
    Refusal,
    ReviewLength,
    daemon::ask,
};
use co_github::{
    GitHub as _,
    Source,
};
use co_messages::queue::QueueCheck;
use co_review::reading::{
    Beside,
    Part,
    Printed,
    Reading,
};
use co_store::action::Action;
use co_watch::calls::{
    LeaveRoute,
    TakeRoute,
    Taken,
};

use super::{
    diff::DiffArgs,
    form::{
        Forms,
        Written,
    },
};
use crate::{
    Checked,
    Command,
    Context,
    Output,
    cmd::{
        doers::FetchesAs as _,
        hook::long::Whole,
        msg::{
            ANSWER,
            Print,
        },
    },
};

/// Take a review: the seat of this change that is open to your role, or without a link the one that has waited longest.
/// It prints what the ask says that you get for it, and your verdict ends that ask. It prints the change of a pull
/// request whole, what it rests on, and the form of its review, which lies in a file that `co verdict <link>` hands in.
/// What is longer than one command prints comes in parts, and the first names the commands for the others. A second
/// time, for a review of yours that takes longer, it keeps the seat for as long again, and writes the form anew with
/// all that you filled in and that is still asked.
#[derive(Debug, Args)]
pub struct SeatArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, or the number of a change, `C-0001`
    url: Option<ChangeName>,
    /// Print this part of what the take of the pull request had to say, from 2 on, or one again: it takes nothing.
    #[arg(long, value_name = "n", requires = "url")]
    part: Option<NonZeroUsize>,
}

/// The head of the form in what a take says.
const FORM: &str = "\n## The form of your review\n\n";
/// How many of the next parts are named by their commands.
const NAMED: usize = 3;

/// One part of what a take says, as it is printed.
struct Told<'p> {
    pr: &'p PullRequestRef,
    part: &'p Part,
    length: ReviewLength,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told { pr, part, length } = self;
        let Part {
            text,
            number,
            of,
            size,
        } = part;
        let tokens = length.tokens_in(usize::try_from(*size).unwrap_or(usize::MAX));
        write!(f, "The review of {pr}: about {tokens} tokens, ")?;
        match of {
            1 => f.write_str("all of them here.\n")?,
            _ => writeln!(f, "in {of} parts. This is part {number}.")?,
        }
        f.write_str(text)?;
        if !text.ends_with('\n') {
            f.write_str("\n")?;
        }
        if number == of {
            return Ok(());
        }
        let mut next: Vec<String> = (number + 1..=*of)
            .take(NAMED)
            .map(|part| format!("`co pr take {pr} --part {part}`"))
            .collect();
        if number + NAMED < *of {
            next.push(format!("and so on up to `--part {of}`"));
        }
        writeln!(
            f,
            "This was part {number} of {of}. The review needs all of them, so run these now, side by side, a call for each: {}",
            next.join(", ")
        )
    }
}

impl SeatArgs {
    /// What stands behind the change: the form of the review, and how it is handed in.
    fn form(form: &Written, pr: &PullRequestRef) -> Result<String, Refusal> {
        let path = form.path.display();
        let filled = fs::read_to_string(&form.path)
            .map_err(|e| Refusal::new(format!("{path} does not read: {e}")))?;
        let lacks = match form.lacks.as_str() {
            "" => String::new(),
            lacks => format!(
                "It may lack a trace of the change: `co pr take {pr}` writes it anew and keeps what you filled in.\n{lacks}"
            ),
        };
        Ok(format!(
            "{FORM}Your review's form: {path}\n{}{lacks}{filled}\nFill in that file, then `co verdict \
             {pr}` hands it in.\nThe diff stands above, so run no `gh pr diff` and no `co pr diff`.\nOther code at this head: `git \
             show '{}:<path>'`\n",
            form.look_again(),
            form.head()
        ))
    }

    /// Prints the part `number` of what the take of `pr` said, as it lies in the caller's `forms`.
    fn prints(
        out: &mut dyn Output,
        pr: &PullRequestRef,
        forms: &Forms<'_>,
        (number, length): (NonZeroUsize, ReviewLength),
    ) -> Result<(), Refusal> {
        let folder = forms.text(pr);
        let part = Reading::part(&folder, number).map_err(Refusal::of)?;
        let Some(mut part) = part else {
            return Err(Refusal::new(format!(
                "there is no part {number} of {pr}: `co pr take {pr}` prints the first and names the others."
            )));
        };
        let left = Reading::unprinted(&folder).map_err(Refusal::of)?;
        // Its reviewer may have filled the form in since.
        if !left.contains(&part.number)
            && let Some(at) = part.text.find(FORM)
        {
            part.text.truncate(at);
            let _ = writeln!(
                part.text,
                "{FORM}It was printed before, and lies in {} as you left it.",
                forms.path(pr).display()
            );
        }
        let told = Told {
            pr,
            part: &part,
            length,
        };
        out.print(Whole(told.to_string()))?;
        Reading::prints(&folder, part.number).map_err(Refusal::of)
    }
}

impl Command for SeatArgs {
    /// Someone else's request waits for it, so it waits on nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let store = place.store(&checked)?;
        if let Some(number) = self.part {
            let Some(ChangeName::PullRequest(pr)) = &self.url else {
                return Err(Refusal::new("only the text of a pull request has parts."));
            };
            let forms = Forms::of(place, store, None)?;
            let length = place.build().review_length()?;
            SeatArgs::prints(&mut *ctx.out, pr, &forms, (number, length))?;
            return Ok(ExitCode::SUCCESS);
        }
        let Taken {
            change,
            said,
            reads,
        } = ask::<TakeRoute>(place.daemon()?, &self.url, ANSWER)?;
        let own = &place.session()?.id;
        if let Some(member) = store.reading().roster()?.by_session(own) {
            let role = CompanyRoles::position_of(&member.role);
            let review = Action::review(role, change.clone());
            place.given(store, [review]);
        }
        let ChangeName::PullRequest(pr) = &change else {
            ctx.out.print(format_args!("{said}\n"))?;
            return Ok(ExitCode::SUCCESS);
        };
        // The seat is taken: without a text or a form its review is given all the same.
        let printed = Printed::of(place.env());
        let given = Forms::of(place, store, None).and_then(|forms| {
            let github = place.github()?.with_reserve();
            let source = Source::github(place.build().fetches_as());
            // Its text and its form are of one commit.
            let pull =
                github.pull_request(Some(&pr.to_string()), None, Path::new("."))?;
            let form = forms.written(&pull, (&github, &source))?;
            Ok((forms, pull, form))
        });
        let (forms, pull, mut form) = match given {
            Ok(given) => given,
            Err(why) => {
                ctx.out.print(format_args!(
                    "{said}\nThe change and its form are not here: {why}\n`co pr take {pr}` tries again, and `co pr diff {pr}` \
                     prints the change.\n"
                ))?;
                return Ok(ExitCode::SUCCESS);
            }
        };
        let folder = forms.text(pr);
        let first = Reading::part(&folder, NonZeroUsize::MIN).map_err(Refusal::of)?;
        if form.again && first.is_some() {
            let last = SeatArgs::form(&form, pr)?;
            ctx.out.print(format_args!(
                "{said}\nThe change at this commit was printed to you before: `co pr take {pr} --part 1` prints it again.\n{last}"
            ))?;
            return Ok(ExitCode::SUCCESS);
        }
        let said = format!("{said}\n\n");
        let follows = SeatArgs::form(&form, pr)?.len();
        let text = DiffArgs::to_read(place, pull, (&said, reads), (printed, follows));
        let (text, scope) = match text {
            Ok((text, scope)) => (text, Some(scope)),
            Err(why) => {
                let about = format!(
                    "{said}The change does not read: {why}\n`co pr diff {pr}` prints it.\n"
                );
                (Reading::of(&about, "", &Beside::default(), printed), None)
            }
        };
        // A take that is cut off here finds no text of an earlier commit when it is run again.
        Reading::remove(&folder).map_err(Refusal::of)?;
        if let Some(scope) = scope {
            form.gives(scope)?;
        }
        let text = text.ending(&SeatArgs::form(&form, pr)?, printed);
        text.write(&folder).map_err(Refusal::of)?;
        let length = place.build().review_length()?;
        SeatArgs::prints(&mut *ctx.out, pr, &forms, (NonZeroUsize::MIN, length))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// Give back a review that you took: its seat is open to your role again at once, and at this commit you hear no more of it.
#[derive(Debug, Args)]
pub struct SeatLeaveArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, or the number of a change, `C-0001`
    url: ChangeName,
}

impl Command for SeatLeaveArgs {
    /// Its role waits for the seat, so it waits on nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let said = ask::<LeaveRoute>(ctx.company.daemon()?, &self.url, ANSWER)?;
        ctx.out.print(format_args!("{said}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}

//! `co research`: which text makes an agent do better, tried on cases whose answer is known.

use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    fmt,
    process::ExitCode,
};

use clap::Subcommand;
use co_core::{
    Refusal,
    System,
};
use co_messages::queue::QueueCheck;
use co_research::{
    Ended,
    Name,
    Plan,
    Ran,
    Research,
    ResearchToml,
    RoundFolder,
    Start,
    WITHIN,
};
use co_review::sets::Questions;
use co_roles::roles::AGENTS;

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::msg::Print as _,
    main_head::MainHead,
};

/// The research commands.
#[derive(Debug, Subcommand)]
pub enum ResearchCommand {
    /// Makes the folder of a research, with its plan and each text still to write.
    New {
        /// Its name: lowercase letters, digits and dashes.
        name: Name,
    },
    /// Starts all agents of the first round at once and ends within eight minutes, with the answers that are there.
    Run {
        /// Its name.
        name: Name,
    },
    /// Prints what the first round of a research asks at once and costs, or all that its plan lacks.
    Show {
        /// Its name.
        name: Name,
    },
}

impl Command for ResearchCommand {
    /// It writes nothing of the store's, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let build = ctx.company.build();
        let settings = ResearchToml::of(build)?.ok_or_else(|| {
            Refusal::new(format!(
                "co research: {} is not there: it says where researches stand and what they may cost",
                build.path().join(ResearchToml::FILE).display()
            ))
        })?;
        let researches = settings.folder(ctx.company.home()?);
        match self {
            ResearchCommand::New { name } => {
                let research = Research::at(&researches, &name);
                research.create()?;
                ctx.out.print(format_args!(
                    "{} is made. Write its plan, {}, and the texts beside it; then `co research show {name}` says what \
                     it still lacks.\n",
                    research.folder().display(),
                    Research::FILE
                ))?;
            }
            ResearchCommand::Run { name } => {
                let research = Research::at(&researches, &name);
                let plan = research.plan(&build.roles()?)?;
                let round = plan.first_round();
                let dollars = round.dollars(&settings);
                if dollars > settings.round_dollars {
                    return Err(Refusal::new(format!(
                        "co research: this round costs about ${dollars:.2}, above the ${:.2} of {}: the manager says yes \
                         first.",
                        settings.round_dollars,
                        ResearchToml::FILE
                    )));
                }
                let cards = Cards::of(&ctx.company, &plan)?;
                let questions = Questions::of(build)?;
                let folder = research.next_round()?;
                let ran = round.run(
                    &folder,
                    &Start {
                        runner: &System::default(),
                        home: ctx.company.home()?,
                        env: ctx.company.env(),
                        cards: &cards.0,
                        questions: questions.as_ref(),
                        within: WITHIN,
                        each_step: round.step_share(&settings),
                    },
                )?;
                for spent in &ran.spent {
                    if let Err(error) = ctx.company.add_job(&spent.job(ctx.company.now()))
                    {
                        tracing::warn!(%error, "co research: `co usage` does not count a step");
                    }
                }
                ctx.out.print(format_args!(
                    "{}",
                    Told {
                        folder: &folder,
                        ran: &ran
                    }
                ))?;
            }
            ResearchCommand::Show { name } => {
                let plan = Research::at(&researches, &name).plan(&build.roles()?)?;
                ctx.out
                    .print(format_args!("{}", FirstRound(&plan).told(&settings)))?;
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// The card of each role that a plan's arms name, as main's head holds it, by the role's key.
struct Cards(HashMap<String, String>);

impl Cards {
    fn of(company: &Company<'_>, plan: &Plan) -> Result<Cards, Refusal> {
        let checkout = company.main_checkout()?;
        let main = MainHead::of(company.env(), &checkout);
        let head = main.pin()?;
        let roles: BTreeSet<&String> = plan.arms.iter().map(|arm| &arm.role).collect();
        let cards = roles.into_iter().map(|role| {
            let file = main.file(&head, &format!("{AGENTS}/{role}.md"))?;
            // What stands above the text tells claude how to list the role.
            let card = file
                .strip_prefix("---\n")
                .and_then(|rest| rest.split_once("\n---\n"));
            Ok((
                role.clone(),
                card.map_or(file.as_str(), |(_, card)| card).to_owned(),
            ))
        });
        cards.collect::<Result<_, Refusal>>().map(Cards)
    }
}

/// What `co research run` prints of a round that ended. It names no arm, so whoever scores the answers may read it.
struct Told<'r> {
    folder: &'r RoundFolder,
    ran: &'r Ran,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told { folder, ran } = self;
        let runs = &ran.drawn.runs;
        let answered = runs
            .iter()
            .filter(|run| run.ended == Ended::Answered)
            .count();
        let dollars: f64 = ran.spent.iter().map(|spent| spent.tokens.usd).sum();
        let seconds = runs.iter().map(|run| run.seconds).max().unwrap_or_default();
        writeln!(
            f,
            "{answered} of {} agents answered in {seconds} s, for ${dollars:.2}: {}",
            runs.len(),
            folder.path().display()
        )?;
        for run in runs {
            match &run.ended {
                Ended::Answered => {}
                Ended::Failed(why) => writeln!(f, "- {} failed: {why}", run.number)?,
                Ended::Late => {
                    writeln!(f, "- {} was cut off: its time was over", run.number)?
                }
                Ended::Over => {
                    writeln!(f, "- {} was cut off: its money was spent", run.number)?
                }
            }
        }
        Ok(())
    }
}

/// What `co research show` prints of a plan before its first round.
struct FirstRound<'p>(&'p Plan);

impl FirstRound<'_> {
    fn told(&self, settings: &ResearchToml) -> String {
        let plan = self.0;
        let round = plan.first_round();
        let dollars = round.dollars(settings);
        let mut told = format!(
            "{}\nThe first round asks for {} answers at once, for about ${dollars:.2}:\n",
            plan.question.trim(),
            round.asks().len()
        );
        let [first, kept]: [Vec<String>; 2] = [false, true].map(|decides| {
            let cases = plan.cases.iter().filter(|case| case.decides == decides);
            cases.map(|case| case.name.to_string()).collect()
        });
        for arm in &plan.arms {
            told += &format!(
                "- {}, {} times on each of {}\n",
                arm.name,
                arm.runs,
                first.join(", ")
            );
        }
        if !kept.is_empty() {
            told += &format!("Kept back: {}\n", kept.join(", "));
        }
        if let Some(why) = &plan.beside {
            told += &format!("Not all beside each other: {}\n", why.trim());
        }
        if dollars > settings.round_dollars {
            told += &format!(
                "That is above ${:.2}, so the manager says yes first.\n",
                settings.round_dollars
            );
        }
        told
    }
}

//! `co research`: which text makes an agent do better, tried on cases whose answer is known.

use std::process::ExitCode;

use clap::Subcommand;
use co_core::Refusal;
use co_messages::queue::QueueCheck;
use co_research::{
    Name,
    NoRound,
    Part,
    Past,
    Plan,
    Research,
    ResearchToml,
};

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::Print as _,
};

/// The research commands.
#[derive(Debug, Subcommand)]
pub enum ResearchCommand {
    /// Makes the folder of a research, with its plan and each text still to write.
    New {
        /// Its name: lowercase letters, digits and dashes.
        name: Name,
    },
    /// Prints what the next round of a research asks at once and costs, or all that its plan lacks.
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
            ResearchCommand::Show { name } => {
                let research = Research::at(&researches, &name);
                let plan = research.plan(&build.roles()?)?;
                let next = Next {
                    past: Past::of(&research, &plan)?,
                    plan: &plan,
                };
                ctx.out.print(next.told(&settings)?)?;
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// The next round of a plan, as `co research show` prints it.
struct Next<'p> {
    plan: &'p Plan,
    past: Past,
}

impl Next<'_> {
    fn told(&self, settings: &ResearchToml) -> Result<String, NoRound> {
        let Next { plan, past } = self;
        let round = plan.round(&Part::default(), past)?;
        let price = round.price(past, settings);
        let mut told = format!(
            "{}\nThe next round asks for {} answers at once, for about ${:.2}:\n",
            plan.question.trim(),
            round.asks().count(),
            price.round
        );
        for arm in &plan.arms {
            let pairs = round.pairs().iter().filter(|ask| ask.arm == arm);
            let cases: Vec<&str> = pairs.map(|ask| ask.case.name.as_str()).collect();
            if !cases.is_empty() {
                let (arm, runs, cases) = (&arm.name, arm.runs, cases.join(", "));
                told += &format!("- {arm}, {runs} times on each of {cases}\n");
            }
        }
        let kept = plan.cases.iter().filter(|case| case.decides);
        let kept: Vec<&str> = kept.map(|case| case.name.as_str()).collect();
        if !kept.is_empty() {
            told += &format!("Kept back: {}\n", kept.join(", "));
        }
        if let Some(why) = &plan.beside {
            told += &format!("Not all beside each other: {}\n", why.trim());
        }
        if let Some(over) = price.over(settings) {
            told += &format!("That is {over}, so the manager says yes first.\n");
        }
        Ok(told)
    }
}

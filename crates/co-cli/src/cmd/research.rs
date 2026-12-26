//! `co research`: which text makes an agent do better, tried on cases whose answer is known.

use std::process::ExitCode;

use clap::Subcommand;
use co_core::Refusal;
use co_messages::queue::QueueCheck;
use co_research::{
    Name,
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
            ResearchCommand::Show { name } => {
                let plan = Research::at(&researches, &name).plan(&build.roles()?)?;
                ctx.out
                    .print(format_args!("{}", FirstRound(&plan).told(&settings)))?;
            }
        }
        Ok(ExitCode::SUCCESS)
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

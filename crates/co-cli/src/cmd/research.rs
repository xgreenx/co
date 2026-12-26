//! `co research`: which text makes an agent do better, tried on cases whose answer is known.

use std::{
    fs,
    process::ExitCode,
};

use clap::Subcommand;
use co_core::{
    IfThere as _,
    Refusal,
};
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
use co_store::roster::Directory;
use co_watch::pace::{
    Ahead,
    Budget,
    PaceError,
};

use crate::{
    Checked,
    Command,
    Context,
    cmd::{
        msg::Print as _,
        settings::Setting,
    },
};

/// The research commands.
#[derive(Debug, Subcommand)]
pub enum ResearchCommand {
    /// Makes the folder of a research, with its plan and each text still to write.
    New {
        /// Its name: lowercase letters, digits and dashes.
        name: Name,
    },
    /// Says yes to the next round of a research, above a limit too, up to a price (manager).
    Agree {
        /// Its name.
        name: Name,
        /// The most the round may cost, in dollars at list price.
        #[arg(long)]
        dollars: f64,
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
        let home = ctx.company.home()?;
        let researches = settings.folder(home);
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
            ResearchCommand::Agree { name, dollars } => {
                let research = Research::at(&researches, &name);
                research.plan(&build.roles()?)?;
                let directory = Directory::load(ctx.company.reader()?)?;
                if !directory.manages(ctx.company.session()?) {
                    return Err(Refusal::new(
                        "co research: the manager alone says yes to what a round costs",
                    ));
                }
                let agreed = research.agree(dollars)?;
                ctx.out.print(format_args!(
                    "Round {} of {name} may cost ${dollars:.2}.\n",
                    agreed.round
                ))?;
            }
            ResearchCommand::Show { name } => {
                let research = Research::at(&researches, &name);
                let plan = research.plan(&build.roles()?)?;
                let questions = build.path().join(Setting::Questions.file());
                let ordinary = fs::read_to_string(&questions).if_there();
                let ordinary = ordinary
                    .map_err(|e| Refusal::new(format!("{}: {e}", questions.display())))?
                    .unwrap_or_default();
                let next = Next {
                    past: Past::of(&research, &plan)?,
                    plan: &plan,
                    ahead: Budget::of(build)?.ahead(home, ctx.company.now()),
                    ordinary,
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
    /// How far the accounts are ahead of their weeks.
    ahead: Result<Option<Ahead>, PaceError>,
    /// The questions that the company asks anyway.
    ordinary: String,
}

impl Next<'_> {
    fn told(&self, settings: &ResearchToml) -> Result<String, NoRound> {
        let Next {
            plan,
            past,
            ahead,
            ordinary,
        } = self;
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
        for hint in plan.hints(ordinary) {
            told += &format!("Look again: {hint}\n");
        }
        let over = price.over(settings).map(|over| format!("that is {over}"));
        let ahead = match ahead {
            Ok(ahead) => {
                ahead.map(|ahead| format!("the week's budget runs out early: {ahead}"))
            }
            Err(error) => {
                Some(format!("what the accounts have left is not known: {error}"))
            }
        };
        let why: Vec<String> = over.into_iter().chain(ahead).collect();
        if !why.is_empty() {
            told += &format!("The manager says yes first: {}.\n", why.join("; "));
        }
        Ok(told)
    }
}

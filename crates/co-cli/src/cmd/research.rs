//! `co research`: which text makes an agent do better, tried on cases whose answer is known.

use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    fmt,
    fs,
    process::ExitCode,
    slice,
    time::{
        Duration,
        Instant,
    },
};

use clap::Subcommand;
use co_core::{
    IfThere as _,
    Refusal,
    System,
};
use co_messages::queue::QueueCheck;
use co_research::{
    Dollars,
    Ended,
    Judged,
    Name,
    NoRound,
    Part,
    Past,
    Plan,
    Price,
    ROUND,
    Ran,
    Research,
    ResearchToml,
    RoundFolder,
    Start,
    WITHIN,
};
use co_review::sets::Questions;
use co_roles::roles::AGENTS;
use co_staff::agent::Cents;
use co_store::roster::{
    Agreed,
    Change,
    Directory,
};
use co_watch::pace::{
    Ahead,
    Budget,
    PaceError,
};

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::{
        msg::Print as _,
        settings::Setting,
    },
    main_head::MainHead,
};

/// What the store's commit calls the manager's yes.
const AGREED: &str = "agreed";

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
        dollars: Dollars,
    },
    /// Starts all agents of the next round at once, then a judge for each answer, and prints the table. It ends within ten
    /// minutes, with what is there.
    Run {
        /// Its name.
        name: Name,
        /// These arms alone, commas between them; today's joins on each case that it was not asked about.
        #[arg(long, value_delimiter = ',')]
        arms: Vec<Name>,
        /// These cases alone, commas between them: the one way to ask about a case that is kept back.
        #[arg(long, value_delimiter = ',')]
        cases: Vec<Name>,
    },
    /// Prints what the next round of a research asks at once and costs, or all that its plan lacks.
    Show {
        /// Its name.
        name: Name,
    },
}

impl Command for ResearchCommand {
    /// The manager's yes alone writes the store.
    fn queue(&self) -> QueueCheck {
        match self {
            ResearchCommand::Agree { .. } => QueueCheck::Forward,
            ResearchCommand::New { .. }
            | ResearchCommand::Run { .. }
            | ResearchCommand::Show { .. } => QueueCheck::Read,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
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
                let store = ctx.company.store(&checked)?;
                let session = ctx.company.session()?;
                if !Directory::managed_by(store, session)? {
                    return Err(Refusal::new(
                        "co research: the manager alone says yes to what a round costs",
                    ));
                }
                let agreed = Agreed {
                    at: ctx.company.now().into(),
                    research: name.to_string(),
                    round: research.next_number()?,
                    cents: dollars.0.0,
                    by: session.id.clone(),
                };
                let round = agreed.round;
                let agreed = Change::Agreed(agreed);
                store.write(|write| write.add_rows(slice::from_ref(&agreed), AGREED))?;
                ctx.out.print(format_args!(
                    "Round {round} of {name} may cost ${:.2}.\n",
                    f64::from(dollars)
                ))?;
            }
            ResearchCommand::Run { name, arms, cases } => {
                let research = Research::at(&researches, &name);
                let plan = research.plan(&build.roles()?)?;
                let past = Past::of(&research, &plan)?;
                let part = Part { arms, cases };
                let price = plan.round(&part, &past)?.price(&past, &settings);
                let ahead = Budget::of(build)?.ahead(home, ctx.company.now());
                let roster = ctx.company.reader()?.roster()?;
                let agreed = roster
                    .agreed
                    .get(&(name.to_string(), research.next_number()?))
                    .map(|agreed| Dollars(Cents(agreed.cents)));
                let yes = Yes::to(&price, &settings, &ahead);
                let cap = match (&yes, agreed) {
                    (Some(_), None) => None,
                    _ => price.cap(&settings, agreed),
                };
                let Some(cap) = cap else {
                    let yes = yes.map_or_else(
                        || "The manager agreed to less than it may need.".to_owned(),
                        |yes| yes.to_string(),
                    );
                    return Err(Refusal::new(format!(
                        "co research: {yes} It is said with `co research agree {name} --dollars {}`.",
                        price.most().ceil()
                    )));
                };
                let cards = Cards::of(&ctx.company, &plan)?;
                let questions = Questions::of(build)?;
                let round = research.begin(&plan, &part, &past)?;
                let shares = round.shares(cap);
                let folder = research.next_round()?;
                let began = Instant::now();
                let start = Start {
                    runner: &System::default(),
                    home,
                    env: ctx.company.env(),
                    cards: &cards.0,
                    questions: questions.as_ref(),
                    within: WITHIN,
                    each_step: shares.step,
                };
                let ran = round.run(&folder, &start)?;
                let judges = Start {
                    within: ROUND.saturating_sub(began.elapsed()),
                    each_step: shares.judge,
                    ..start
                };
                let judged = folder.judge(&plan, &ran.drawn, &judges)?;
                for spent in ran.spent.iter().chain(&judged.spent) {
                    if let Err(error) = ctx.company.add_job(&spent.job(ctx.company.now()))
                    {
                        tracing::warn!(%error, "co research: `co usage` does not count a step");
                    }
                }
                let told = Told {
                    folder: &folder,
                    ran: &ran,
                    judged: &judged,
                    took: began.elapsed(),
                };
                let table = folder.table(&plan, &ran.drawn)?;
                ctx.out.print(format_args!("{told}{table}"))?;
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
            "{}\nThe next round asks for {} answers at once, for about ${:.2}, at most ${:.2}:\n",
            plan.question.trim(),
            round.asks().count(),
            price.round,
            price.most()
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
        if let Some(yes) = Yes::to(&price, settings, ahead) {
            told += &format!("{yes}\n");
        }
        Ok(told)
    }
}

/// The yes that a round waits for, with each reason.
struct Yes(Vec<String>);

impl Yes {
    /// What a round at `price` waits for; none where it may start.
    fn to(
        price: &Price,
        settings: &ResearchToml,
        ahead: &Result<Option<Ahead>, PaceError>,
    ) -> Option<Yes> {
        let over = price.over(settings).map(|over| format!("that is {over}"));
        let ahead = match ahead {
            Ok(ahead) => ahead
                .as_ref()
                .map(|ahead| format!("the week's budget runs out early: {ahead}")),
            Err(error) => {
                Some(format!("what the accounts have left is not known: {error}"))
            }
        };
        let why: Vec<String> = over.into_iter().chain(ahead).collect();
        (!why.is_empty()).then_some(Yes(why))
    }
}

impl fmt::Display for Yes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The manager says yes first: {}.", self.0.join("; "))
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

/// What `co research run` prints of a round above its table.
struct Told<'r> {
    folder: &'r RoundFolder,
    ran: &'r Ran,
    judged: &'r Judged,
    took: Duration,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told {
            folder,
            ran,
            judged,
            took,
        } = self;
        let runs = &ran.drawn.runs;
        let answered = runs
            .iter()
            .filter(|run| run.ended == Ended::Answered)
            .count();
        let dollars: f64 = ran
            .spent
            .iter()
            .chain(&judged.spent)
            .map(|spent| spent.tokens.usd)
            .sum();
        let seconds = took.as_secs();
        writeln!(
            f,
            "{answered} of {} agents answered. The round took {seconds} s and ${dollars:.2}: {}",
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
        for (number, why) in &judged.missed {
            writeln!(f, "- {number} has no score: {why}")?;
        }
        Ok(())
    }
}

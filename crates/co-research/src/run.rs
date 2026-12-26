//! A round: an agent for each answer, all started at once, and ended with what is there.

use std::{
    collections::HashMap,
    fs,
    hash::{
        BuildHasher as _,
        RandomState,
    },
    sync::mpsc,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    CommandRunner,
    Env,
    Home,
    RoleKey,
    RunError,
};
use co_review::sets::Questions;
use co_staff::agent::{
    AgentError,
    Answer,
    Cents,
    Folders,
    Job,
    Model,
    Spent,
};

use crate::{
    Ask,
    Asks,
    Case,
    Drawn,
    Ended,
    Name,
    ResearchError,
    ResearchToml,
    Round,
    RoundError,
    RoundFolder,
    Run,
    code::{
        Added,
        Code,
        Room,
    },
};

/// How long an agent has for all its steps: with the judges after it, a round takes ten minutes at most.
pub const WITHIN: Duration = Duration::from_secs(8 * 60);

/// What the agents of a round start with, beside what the plan says.
pub struct Start<'s> {
    /// Runs claude.
    pub runner: &'s (dyn CommandRunner + Sync),
    /// The home that claude signs in from.
    pub home: &'s Home,
    /// The caller's environment, of which an agent gets what it needs to sign in.
    pub env: &'s Env,
    /// The card of each role that an arm names, by the role's key.
    pub cards: &'s HashMap<String, String>,
    /// What the company asks its reviewers today; none where it asks nothing.
    pub questions: Option<&'s Questions>,
    /// How long each agent has: [`WITHIN`].
    pub within: Duration,
    /// The most that an agent may spend for each of its steps, one that costs less leaving more to the next.
    pub each_step: Cents,
}

/// A round that ended.
#[derive(Debug)]
pub struct Ran {
    /// Whose each answer is.
    pub drawn: Drawn,
    /// What each step spent that told it.
    pub spent: Vec<Spent>,
}

/// What an agent is started with.
struct Agent<'p> {
    number: usize,
    /// Which of its arm's runs on its case it is.
    run: usize,
    ask: Ask<'p>,
    card: &'p str,
    /// Its questions, one for each step.
    steps: Vec<&'p str>,
    folders: Folders,
}

/// An agent's end.
struct End {
    run: Run,
    text: Option<String>,
    spent: Vec<Spent>,
}

impl Round<'_> {
    /// Starts every agent at once and writes each answer into `folder` as it comes. It ends with the last of them, or once
    /// their time is over.
    pub fn run(
        &self,
        folder: &RoundFolder,
        start: &Start<'_>,
    ) -> Result<Ran, RoundError> {
        let mut room = Room::open()?;
        let mut codes: HashMap<&Name, Code> = HashMap::new();
        for Ask { case, .. } in self.asks() {
            if !codes.contains_key(&case.name) {
                codes.insert(&case.name, room.code(&case.code)?);
            }
        }
        // What co asks today, by the role and the case.
        let mut today: HashMap<(&str, &Name), String> = HashMap::new();
        for Ask { arm, case } in self.asks() {
            if arm.asks == Asks::Today
                && !today.contains_key(&(arm.role.as_str(), &case.name))
            {
                let role = RoleKey::from(arm.role.as_str());
                let mut asked = String::new();
                if let (Some(all), Some(code)) = (start.questions, codes.get(&case.name))
                {
                    let texts = code.texts()?;
                    let change: Vec<_> = texts.iter().map(Added::file).collect();
                    asked = all.first_look(&role, &change);
                }
                if asked.is_empty() {
                    return Err(RoundError::Unasked(arm.role.clone()));
                }
                today.insert((&arm.role, &case.name), asked);
            }
        }
        let mut agents = Vec::new();
        for (Ask { arm, case }, (number, run)) in self.asks().iter().zip(self.numbers()) {
            let card = start.cards.get(&arm.role);
            let code = codes.get(&case.name);
            let (Some(card), Some(code)) = (card, code) else {
                return Err(RoundError::Cardless(arm.role.clone()));
            };
            let steps = match &arm.asks {
                Asks::Today => today
                    .get(&(arm.role.as_str(), &case.name))
                    .map(String::as_str)
                    .into_iter()
                    .collect(),
                Asks::Steps(steps) => steps.iter().map(String::as_str).collect(),
            };
            agents.push(Agent {
                number,
                run,
                ask: Ask { arm, case },
                card,
                steps,
                folders: Folders::of(&[code.folder().to_owned()], start.home)?,
            });
        }
        let until = Instant::now() + start.within;
        let mut ran = Ran {
            drawn: Drawn::default(),
            spent: Vec::new(),
        };
        thread::scope(|scope| {
            let (ends, came) = mpsc::channel();
            for agent in &agents {
                let ends = ends.clone();
                scope.spawn(move || {
                    // Nobody hears it where an answer before it could not be written.
                    ends.send(agent.answer(start, until)).ok();
                });
            }
            drop(ends);
            for End { run, text, spent } in came {
                if let Some(text) = text {
                    let file = folder.answer(run.number);
                    fs::write(&file, text).map_err(ResearchError::unread(&file))?;
                }
                ran.drawn.runs.push(run);
                ran.drawn.runs.sort_by_key(|run| run.number);
                ran.spent.extend(spent);
                // Told anew after each, so what is there counts whatever ends this process.
                folder.tell(&ran.drawn)?;
            }
            Ok(ran)
        })
    }

    /// What each step may cost for the whole round to cost no more than `settings` let one.
    pub fn step_share(&self, settings: &ResearchToml) -> Cents {
        let steps: usize = self.asks().iter().map(|ask| ask.arm.asks.steps()).sum();
        Cents((settings.round_dollars * 100.0 / steps as f64) as u32)
    }

    /// A number for each answer, drawn at random from 1 on, and which of its arm's runs on its case it is.
    fn numbers(&self) -> Vec<(usize, usize)> {
        let random = RandomState::new();
        let mut drawn: Vec<usize> = (0..self.asks().len()).collect();
        drawn.sort_by_cached_key(|place| random.hash_one(place));
        let mut numbers = vec![(0, 0); drawn.len()];
        for (number, place) in (1..).zip(drawn) {
            numbers[place].0 = number;
        }
        let mut runs: HashMap<(&Name, &Name), usize> = HashMap::new();
        for (Ask { arm, case }, (_, run)) in self.asks().iter().zip(&mut numbers) {
            let before = runs.entry((&arm.name, &case.name)).or_default();
            *before += 1;
            *run = *before;
        }
        numbers
    }
}

impl Agent<'_> {
    /// Its steps, one after the other, until `until`.
    fn answer(&self, start: &Start<'_>, until: Instant) -> End {
        let began = Instant::now();
        let mut end = End {
            run: Run {
                number: self.number,
                arm: self.ask.arm.name.clone(),
                case: self.ask.case.name.clone(),
                run: self.run,
                seconds: 0,
                cents: None,
                ended: Ended::Answered,
            },
            text: None,
            spent: Vec::new(),
        };
        let most = start.each_step.0.saturating_mul(self.steps.len() as u32);
        // Whether each step that ran told what it cost.
        let mut told = true;
        for step in &self.steps {
            let time = until.saturating_duration_since(Instant::now());
            let left = Cents(most.saturating_sub(end.cents()));
            let text = self.ask.case.text(step, end.text.take().as_deref());
            if time.is_zero() || left == Cents(0) {
                end.run.ended = if time.is_zero() {
                    Ended::Late
                } else {
                    Ended::Over
                };
                break;
            }
            let job = Job::of(text, Model::Member, false, self.folders.clone());
            let answer = job.and_then(|job| {
                job.system(self.card.to_owned())
                    .within(time)
                    .at_most(left)
                    .answer(start.runner, start.home, start.env)
            });
            match answer {
                Ok(Answer { text, spent }) => {
                    end.text = Some(text);
                    end.spent.push(spent);
                }
                Err(error) => {
                    told = error.spent().is_some();
                    end.spent.extend(error.spent().cloned());
                    let over = end.cents() >= most;
                    end.run.ended = match error {
                        AgentError::Run(RunError::Timeout { .. }) => Ended::Late,
                        _ if over => Ended::Over,
                        error => Ended::Failed(error.to_string()),
                    };
                    break;
                }
            }
        }
        end.run.cents = told.then(|| end.cents());
        end.run.seconds = began.elapsed().as_secs();
        end
    }
}

impl End {
    /// What its steps told that they cost.
    fn cents(&self) -> u32 {
        let dollars: f64 = self.spent.iter().map(|spent| spent.tokens.usd).sum();
        (dollars * 100.0).ceil() as u32
    }
}

impl Case {
    /// What an agent is given to answer `question`, with what it said to the one `before`.
    fn text(&self, question: &str, before: Option<&str>) -> String {
        let Case {
            goals, accepted, ..
        } = self;
        let before = before.map_or(String::new(), |before| {
            format!(
                "# Your answer to the question before\n\n{}\n\n",
                before.trim()
            )
        });
        format!(
            "The code is in the current folder. You can read it and nothing else.\n\n\
             # What it has to do\n\n{}\n\n# What its owner accepted already\n\n{}\n\n{before}# The question\n\n{}\n",
            goals.trim(),
            accepted.trim(),
            question.trim()
        )
    }
}

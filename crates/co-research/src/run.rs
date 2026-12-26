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
    Arm,
    Ask,
    Asks,
    Case,
    Drawn,
    Ended,
    Name,
    Research,
    ResearchError,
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

/// How long a round takes at most, its judges included.
pub const ROUND: Duration = Duration::from_secs(10 * 60);
/// How long an agent has for all its steps.
pub const WITHIN: Duration = Duration::from_secs(8 * 60);

/// What the agents and the judges of a round start with, beside what the plan says.
pub struct Start<'s> {
    /// Runs claude.
    pub runner: &'s (dyn CommandRunner + Sync),
    /// The home that claude signs in from.
    pub home: &'s Home,
    /// The caller's environment, of which an agent gets what it needs to sign in.
    pub env: &'s Env,
    /// The card of each role that an arm names, by the role's key.
    pub cards: &'s HashMap<String, String>,
    /// How long each has.
    pub within: Duration,
    /// The most that each may spend: an agent for each of its steps, one that costs less leaving more to the next.
    pub each_step: Cents,
}

/// A round whose agents have all they are given but the time and the money: a copy of each case's code, and what co asks
/// today about it.
pub struct Ready<'p> {
    round: Round<'p>,
    codes: HashMap<&'p Name, Code>,
    /// What co asks today, by the role and the case.
    today: HashMap<(&'p str, &'p Name), String>,
    /// Holds the copies.
    _room: Room,
}

/// A round that ended.
#[derive(Debug)]
pub struct Ran {
    /// Where its answers lie.
    pub folder: RoundFolder,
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

impl<'p> Round<'p> {
    /// Gives each case's code its copy, and today's arm what the company asks by `questions`. What refuses the round here
    /// has started no agent and left nothing in the research.
    pub fn ready(self, questions: Option<&Questions>) -> Result<Ready<'p>, RoundError> {
        let mut room = Room::open()?;
        let mut codes: HashMap<&Name, Code> = HashMap::new();
        for Ask { case, .. } in self.pairs() {
            if !codes.contains_key(&case.name) {
                codes.insert(&case.name, room.code(&case.code)?);
            }
        }
        let mut today: HashMap<(&str, &Name), String> = HashMap::new();
        for Ask { arm, case } in self.pairs() {
            if arm.asks == Asks::Today {
                let role = RoleKey::from(arm.role.as_str());
                let mut asked = String::new();
                if let (Some(all), Some(code)) = (questions, codes.get(&case.name)) {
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
        Ok(Ready {
            round: self,
            codes,
            today,
            _room: room,
        })
    }

    /// A number for each answer, drawn at random from 1 on, and which of its arm's runs on its case it is.
    fn numbers(&self) -> Vec<(usize, usize)> {
        let random = RandomState::new();
        let mut drawn: Vec<usize> = (0..self.asks().count()).collect();
        drawn.sort_by_cached_key(|place| random.hash_one(place));
        let mut numbers = vec![(0, 0); drawn.len()];
        for (number, place) in (1..).zip(drawn) {
            numbers[place].0 = number;
        }
        let mut runs: HashMap<(&Name, &Name), usize> = HashMap::new();
        for (Ask { arm, case }, (_, run)) in self.asks().zip(&mut numbers) {
            let before = runs.entry((&arm.name, &case.name)).or_default();
            *before += 1;
            *run = *before;
        }
        numbers
    }
}

impl Ready<'_> {
    /// Makes the folder of the next round of `research`, starts every agent at once and writes each answer as it comes. It
    /// ends with the last of them, or once their time is over.
    pub fn run(&self, research: &Research, start: &Start<'_>) -> Result<Ran, RoundError> {
        let mut agents = Vec::new();
        for (Ask { arm, case }, (number, run)) in
            self.round.asks().zip(self.round.numbers())
        {
            let card = start.cards.get(&arm.role);
            let code = self.codes.get(&case.name);
            let (Some(card), Some(code)) = (card, code) else {
                return Err(RoundError::Cardless(arm.role.clone()));
            };
            let steps = match &arm.asks {
                Asks::Today => self
                    .today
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
        let folder = research.next_round()?;
        // Each counts as cut off with all it may spend until it ends, whatever ends this process before.
        let mut runs: Vec<Run> = agents.iter().map(|agent| agent.cut(start)).collect();
        runs.sort_by_key(|run| run.number);
        let mut ran = Ran {
            folder,
            drawn: Drawn { runs },
            spent: Vec::new(),
        };
        ran.folder.tell(&ran.drawn)?;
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
                    let file = ran.folder.answer(run.number);
                    fs::write(&file, text).map_err(ResearchError::unread(&file))?;
                }
                if let Some(cut) = ran.drawn.run(run.number) {
                    *cut = run;
                }
                ran.spent.extend(spent);
                ran.folder.tell(&ran.drawn)?;
            }
            Ok(ran)
        })
    }
}

impl Agent<'_> {
    /// The most that all its steps may spend.
    fn most(&self, start: &Start<'_>) -> u32 {
        start.each_step.0.saturating_mul(self.steps.len() as u32)
    }

    /// Its run where it never ends.
    fn cut(&self, start: &Start<'_>) -> Run {
        Run {
            number: self.number,
            arm: self.ask.arm.name.clone(),
            case: self.ask.case.name.clone(),
            asked: Arm::hash_of(self.steps.iter().copied()),
            run: self.run,
            seconds: 0,
            cents: self.most(start),
            ended: Ended::Late,
        }
    }

    /// Its steps, one after the other, until `until`.
    fn answer(&self, start: &Start<'_>, until: Instant) -> End {
        let began = Instant::now();
        let mut end = End {
            run: Run {
                cents: 0,
                ended: Ended::Answered,
                ..self.cut(start)
            },
            text: None,
            spent: Vec::new(),
        };
        let most = self.most(start);
        for step in &self.steps {
            let time = until.saturating_duration_since(Instant::now());
            let left = Cents(most.saturating_sub(end.run.cents));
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
                    end.run.cents += spent.cents().0;
                    end.spent.push(spent);
                }
                Err(error) => {
                    end.run.cents += error.cents(left).0;
                    end.spent.extend(error.spent().cloned());
                    let over = end.run.cents >= most;
                    end.run.ended = match error {
                        AgentError::Run(RunError::Timeout { .. }) => Ended::Late,
                        _ if over => Ended::Over,
                        error => Ended::Failed(error.to_string()),
                    };
                    break;
                }
            }
        }
        end.run.seconds = began.elapsed().as_secs();
        end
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

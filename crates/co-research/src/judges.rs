//! The judges of a round at work: one for each answer, all started at once.

use std::{
    collections::HashMap,
    fmt,
    sync::mpsc,
    thread,
};

use co_staff::agent::{
    Answer,
    Folders,
    Job,
    Model,
    Spent,
};

use co_sys::FileLock;

use crate::{
    AnswerMark,
    Drawn,
    Name,
    Plan,
    Research,
    ResearchError,
    RoundError,
    RoundFolder,
    Start,
    code::{
        Code,
        Room,
    },
};

/// A judge's whole system prompt.
const SYSTEM: &str = "You judge one answer by what you are told counts. The code is in the current folder: read it before \
you call a change false. You can read nothing else.";

/// Why an answer has no judge.
const NO_TIME: &str = "no time was left for its judge";

/// What the judges of a round came to.
#[derive(Debug, Default)]
pub struct Judged {
    /// The answers without a score, by their numbers, each with why.
    pub missed: Vec<(usize, String)>,
    /// What each judge spent that told it.
    pub spent: Vec<Spent>,
}

impl fmt::Display for Judged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (number, why) in &self.missed {
            writeln!(f, "- {number} has no score: {why}")?;
        }
        Ok(())
    }
}

impl Research {
    const HELD: &str = "held";

    /// Holds it until the lock is dropped, so that no two runs judge one answer or make one round; refused while another run
    /// holds it.
    pub fn hold(&self) -> Result<FileLock, ResearchError> {
        let path = self.folder().join(Research::HELD);
        let held = FileLock::try_open(&path).map_err(ResearchError::unread(&path))?;
        held.ok_or_else(|| ResearchError::Running(self.folder().to_owned()))
    }

    /// Each round with answers that no judge has scored yet.
    pub fn left(&self, plan: &Plan) -> Result<Vec<Left>, RoundError> {
        let mut left = Vec::new();
        for folder in self.rounds()? {
            let Some(drawn) = folder.drawn()? else {
                continue;
            };
            let answers = folder.unscored(plan, &drawn)?.len();
            if answers > 0 {
                left.push(Left {
                    folder,
                    drawn,
                    answers,
                });
            }
        }
        Ok(left)
    }
}

/// A round with answers that no judge has scored yet.
#[derive(Debug)]
pub struct Left {
    /// The round.
    pub folder: RoundFolder,
    /// Whose its answers are.
    pub drawn: Drawn,
    /// How many lack their score.
    pub answers: usize,
}

impl RoundFolder {
    /// Starts a judge for each answer of `drawn` that has no score yet, keeps each score as it comes, and adds what its
    /// judge cost to its run. It ends with the last of them, or once their time is over; without any time none starts.
    pub fn judge(
        &self,
        plan: &Plan,
        drawn: &mut Drawn,
        start: &Start<'_>,
    ) -> Result<Judged, RoundError> {
        let unscored = self.unscored(plan, drawn)?;
        if start.within.is_zero() {
            let missed = unscored.iter().map(|one| (one.number, NO_TIME.to_owned()));
            return Ok(Judged {
                missed: missed.collect(),
                ..Judged::default()
            });
        }
        let mut room = Room::open()?;
        let mut codes: HashMap<&Name, Code> = HashMap::new();
        let mut jobs = Vec::new();
        for one in &unscored {
            let name = &one.case.name;
            if !codes.contains_key(name) {
                codes.insert(name, room.code(&one.case.code)?);
            }
            let folder = codes.get(name).map(|code| code.folder().to_owned());
            let folders = Folders::of(folder.as_slice(), start.home)?;
            let job = Job::of(one.judging().text(), Model::Member, false, folders)?;
            let job = job.system(SYSTEM.to_owned());
            jobs.push((
                one.number,
                job.within(start.within).at_most(start.each_step),
            ));
        }
        // Each judge counts as all it may spend until it ends, whatever ends this process before.
        for (number, _) in &jobs {
            if let Some(run) = drawn.run(*number) {
                run.cents += start.each_step.0;
            }
        }
        self.tell(drawn)?;
        let mut judged = Judged::default();
        thread::scope(|scope| {
            let (ends, came) = mpsc::channel();
            for (number, job) in &jobs {
                let ends = ends.clone();
                scope.spawn(move || {
                    let answer = job.answer(start.runner, start.home, start.env);
                    // Nobody hears it where a score before it could not be written.
                    ends.send((*number, answer)).ok();
                });
            }
            drop(ends);
            for (number, answer) in came {
                let cost = match &answer {
                    Ok(Answer { spent, .. }) => spent.cents(),
                    Err(error) => error.cents(start.each_step),
                };
                if let Some(run) = drawn.run(number) {
                    run.cents = run.cents.saturating_sub(start.each_step.0) + cost.0;
                }
                self.tell(drawn)?;
                let why = match answer {
                    Ok(Answer { text, spent }) => {
                        judged.spent.push(spent);
                        match AnswerMark::of_reply(&text) {
                            Ok(mark) => {
                                self.keep(number, &mark)?;
                                continue;
                            }
                            Err(error) => error.to_string(),
                        }
                    }
                    Err(error) => {
                        judged.spent.extend(error.spent().cloned());
                        error.to_string()
                    }
                };
                judged.missed.push((number, why));
            }
            judged.missed.sort();
            Ok(judged)
        })
    }
}

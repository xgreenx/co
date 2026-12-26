//! The judges of a round at work: one for each answer, all started at once.

use std::{
    collections::HashMap,
    fs::{
        File,
        TryLockError,
    },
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

/// What the judges of a round came to.
#[derive(Debug, Default)]
pub struct Judged {
    /// The answers without a score, by their numbers, each with why.
    pub missed: Vec<(usize, String)>,
    /// What each judge spent that told it.
    pub spent: Vec<Spent>,
}

/// Holds a research for one run, until it is dropped or its process ends.
#[derive(Debug)]
pub struct Held(File);

impl Research {
    const HELD: &str = "held";

    /// Holds it, so that no two runs judge one answer or make one round; refused while another run holds it.
    pub fn hold(&self) -> Result<Held, ResearchError> {
        let path = self.folder().join(Research::HELD);
        let file = File::create(&path).map_err(ResearchError::unread(&path))?;
        match file.try_lock() {
            Ok(()) => Ok(Held(file)),
            Err(TryLockError::WouldBlock) => {
                Err(ResearchError::Running(self.folder().to_owned()))
            }
            Err(TryLockError::Error(source)) => Err(ResearchError::unread(&path)(source)),
        }
    }

    /// Each round with an answer that no judge has scored yet, with whose its answers are.
    pub fn left(&self, plan: &Plan) -> Result<Vec<(RoundFolder, Drawn)>, RoundError> {
        let mut left = Vec::new();
        for round in self.rounds()? {
            if let Some(drawn) = round.drawn()?
                && !round.unscored(plan, &drawn)?.is_empty()
            {
                left.push((round, drawn));
            }
        }
        Ok(left)
    }
}

impl RoundFolder {
    /// Starts a judge for each answer of `drawn` that has no score yet, keeps each score as it comes, and adds what its
    /// judge cost to its run. It ends with the last of them, or once their time is over.
    pub fn judge(
        &self,
        plan: &Plan,
        drawn: &mut Drawn,
        start: &Start<'_>,
    ) -> Result<Judged, RoundError> {
        let unscored = self.unscored(plan, drawn)?;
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
                let mut runs = drawn.runs.iter_mut();
                if let Some(run) = runs.find(|run| run.number == number) {
                    run.cents += cost.0;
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

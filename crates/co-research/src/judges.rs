//! The judges of a round at work: one for each answer, all started at once.

use std::{
    collections::HashMap,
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

impl RoundFolder {
    /// Starts a judge for each answer of `drawn` that has no score yet, and keeps each score as it comes. It ends with the
    /// last of them, or once their time is over.
    pub fn judge(
        &self,
        plan: &Plan,
        drawn: &Drawn,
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

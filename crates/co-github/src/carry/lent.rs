//! `carry`: what the daemon has read of GitHub to tell which earlier verdicts count, lent to a command. The daemon hears
//! of each push, so its answer is as new as the command's own read and costs no call.

use std::convert::Infallible;
use std::mem;
use std::time::Duration;

use co_core::daemon::{Daemon, Route, Serves, Unanswered, ask};
use co_core::{PullRequestRef, Sha, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::{Carried, Carries, Carry, CarryError, KeptCarry, Recorder, Step, Untold};
use crate::github::pull_request::Tips;

/// How long a command waits for one answer: the daemon may be reading the same request, and the command may hold the
/// store's lock.
const ANSWERS: Duration = Duration::from_secs(2);

/// `carry`: one question of a carry. None where GitHub did not answer the daemon.
pub struct CarryRoute;

impl Route for CarryRoute {
    const NAME: &'static str = "carry";
    type Ask = CarryAsk;
    type Answer = Option<CarryAnswer>;
    const WRITES: bool = false;
}

/// A question about a request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CarryAsk {
    /// The request.
    pub pr: PullRequestRef,
    /// The question.
    pub asked: CarryQuestion,
}

/// What a carry is asked, as [`Carries`] has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CarryQuestion {
    /// [`Carries::heads`].
    Heads(Sha),
    /// [`Carries::kept`].
    Kept(Sha, Box<Verdict>),
    /// [`Carries::step`].
    Step(Sha, Box<Verdict>),
    /// [`Carries::on_base`].
    OnBase(Box<Verdict>),
    /// [`Carries::reads_on`].
    ReadsOn(Box<Verdict>, Box<Verdict>),
}

/// The answer to an [`CarryQuestion`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CarryAnswer {
    /// The earlier heads.
    Heads(Vec<Sha>),
    /// Yes or no.
    Counts(bool),
    /// What the request changes otherwise.
    Step(Option<Step>),
}

impl Serves for KeptCarry {
    type Route = CarryRoute;
    type Error = Infallible;

    fn serve(&self, CarryAsk { pr, asked }: CarryAsk) -> Result<Option<CarryAnswer>, Infallible> {
        let answer = self.lend(|carry| {
            Ok::<CarryAnswer, CarryError>(match &asked {
                CarryQuestion::Heads(sha) => CarryAnswer::Heads(Carries::heads(carry, &pr, sha)?),
                CarryQuestion::Kept(sha, verdict) => CarryAnswer::Counts(Carries::kept(carry, &pr, sha, verdict)?),
                CarryQuestion::Step(sha, verdict) => CarryAnswer::Step(Carries::step(carry, &pr, sha, verdict)?),
                CarryQuestion::OnBase(verdict) => CarryAnswer::Counts(Carries::on_base(carry, &pr, verdict)?),
                CarryQuestion::ReadsOn(before, after) => {
                    CarryAnswer::Counts(Carries::reads_on(carry, &pr, before, after)?)
                }
            })
        });
        Ok(answer.ok())
    }
}

/// The carry of the daemon, asked over its socket.
struct Asking<'a>(&'a dyn Daemon);

/// The daemon, whose restart nobody waits for: the command reads GitHub itself sooner.
impl Daemon for Asking<'_> {
    fn ask_line(&self, route: &str, ask: &RawValue, deadline: Duration) -> Result<Box<RawValue>, Unanswered> {
        self.0.ask_line(route, ask, deadline)
    }
}

impl Asking<'_> {
    fn ask<T>(
        &self,
        pr: &PullRequestRef,
        asked: CarryQuestion,
        read: impl FnOnce(CarryAnswer) -> Option<T>,
    ) -> Result<T, Untold> {
        let pr = pr.clone();
        let answer = ask::<CarryRoute>(self, &CarryAsk { pr, asked }, ANSWERS);
        answer.ok().flatten().and_then(read).ok_or(Untold)
    }

    fn counts(&self, pr: &PullRequestRef, asked: CarryQuestion) -> Result<bool, Untold> {
        self.ask(pr, asked, |answer| match answer {
            CarryAnswer::Counts(counts) => Some(counts),
            CarryAnswer::Heads(_) | CarryAnswer::Step(_) => None,
        })
    }
}

impl Carries for Asking<'_> {
    type Error = Untold;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, Untold> {
        self.ask(pr, CarryQuestion::Heads(sha.clone()), |answer| match answer {
            CarryAnswer::Heads(heads) => Some(heads),
            CarryAnswer::Counts(_) | CarryAnswer::Step(_) => None,
        })
    }

    fn kept(&mut self, pr: &PullRequestRef, sha: &Sha, verdict: &Verdict) -> Result<bool, Untold> {
        self.counts(pr, CarryQuestion::Kept(sha.clone(), Box::new(verdict.clone())))
    }

    fn step(&mut self, pr: &PullRequestRef, sha: &Sha, verdict: &Verdict) -> Result<Option<Step>, Untold> {
        self.ask(
            pr,
            CarryQuestion::Step(sha.clone(), Box::new(verdict.clone())),
            |answer| match answer {
                CarryAnswer::Step(step) => Some(step),
                CarryAnswer::Heads(_) | CarryAnswer::Counts(_) => None,
            },
        )
    }

    fn on_base(&mut self, pr: &PullRequestRef, verdict: &Verdict) -> Result<bool, Untold> {
        self.counts(pr, CarryQuestion::OnBase(Box::new(verdict.clone())))
    }

    fn reads_on(&mut self, pr: &PullRequestRef, before: &Verdict, after: &Verdict) -> Result<bool, Untold> {
        self.counts(
            pr,
            CarryQuestion::ReadsOn(Box::new(before.clone()), Box::new(after.clone())),
        )
    }

    /// The daemon keeps its answers by its own rule.
    fn hold(&mut self, _held: bool) {}

    fn expect(&mut self, _prs: &[&PullRequestRef]) {}

    fn told(&mut self, _pr: &PullRequestRef, _tips: &Tips, _age: Duration) {}
}

/// The carry of a command: what the daemon answers, each question once, until it leaves one unanswered. From then on it is
/// the command's own, and nothing that the daemon said before counts beside it.
pub struct Lent<'a> {
    daemon: Option<&'a dyn Daemon>,
    carried: Carried,
    own: Carry<'a>,
}

impl<'a> Lent<'a> {
    /// What `daemon` answers, else `own`.
    pub fn new(daemon: Option<&'a dyn Daemon>, own: Carry<'a>) -> Lent<'a> {
        Lent {
            daemon,
            carried: Carried::default(),
            own,
        }
    }

    /// The answer to `question`, which `own` asks of the command's own carry.
    fn answer<T>(
        &mut self,
        question: impl Fn(&mut dyn Carries<Error = Untold>) -> Result<T, Untold>,
        own: impl FnOnce(&mut Carry<'a>) -> Result<T, CarryError>,
    ) -> Result<T, CarryError> {
        if let Some(daemon) = self.daemon {
            if let Ok(answer) = question(&mut &self.carried) {
                return Ok(answer);
            }
            let mut recorder = Recorder {
                carry: &mut Asking(daemon),
                carried: mem::take(&mut self.carried),
            };
            let answer = question(&mut recorder);
            self.carried = recorder.carried;
            if let Ok(answer) = answer {
                return Ok(answer);
            }
            self.daemon = None;
            self.carried = Carried::default();
        }
        own(&mut self.own)
    }
}

impl Carries for Lent<'_> {
    type Error = CarryError;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, CarryError> {
        self.answer(|carry| carry.heads(pr, sha), |own| own.heads(pr, sha))
    }

    fn kept(&mut self, pr: &PullRequestRef, sha: &Sha, verdict: &Verdict) -> Result<bool, CarryError> {
        self.answer(|carry| carry.kept(pr, sha, verdict), |own| own.kept(pr, sha, verdict))
    }

    fn step(&mut self, pr: &PullRequestRef, sha: &Sha, verdict: &Verdict) -> Result<Option<Step>, CarryError> {
        self.answer(
            |carry| carry.step(pr, sha, verdict),
            |own| Carries::step(own, pr, sha, verdict),
        )
    }

    fn on_base(&mut self, pr: &PullRequestRef, verdict: &Verdict) -> Result<bool, CarryError> {
        self.answer(|carry| carry.on_base(pr, verdict), |own| own.on_base(pr, verdict))
    }

    fn reads_on(&mut self, pr: &PullRequestRef, before: &Verdict, after: &Verdict) -> Result<bool, CarryError> {
        self.answer(
            |carry| carry.reads_on(pr, before, after),
            |own| own.reads_on(pr, before, after),
        )
    }

    fn hold(&mut self, held: bool) {
        self.own.hold(held);
    }

    fn expect(&mut self, prs: &[&PullRequestRef]) {
        self.own.expect(prs);
    }

    fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration) {
        self.own.told(pr, tips, age);
    }
}

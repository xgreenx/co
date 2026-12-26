//! `carry`: which earlier verdicts count, as the daemon alone works it out and keeps it. A command asks it and reckons
//! nothing itself. The daemon hears of each push, so its answer is as new as a read of GitHub and costs no call.

use std::{
    convert::Infallible,
    mem,
    sync::Arc,
    time::Duration,
};

use co_core::{
    PullRequestRef,
    Sha,
    Verdict,
    daemon::{
        self,
        Daemon,
        Route,
        Serves,
        Unanswered,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Carried,
    Carries,
    Carry,
    CarryError,
    Clock,
    FRESH,
    KeptCarry,
    Recorder,
    Step,
    Untold,
};
use crate::github::{
    error::GitHubError,
    pull_request::Tips,
};

/// How long a command waits for one answer: the daemon may be reading the request, and its copy of a large repository
/// first has to fetch.
const ANSWERS: Duration = Duration::from_secs(20);
/// How long one that holds the store's lock waits.
const LOCKED: Duration = Duration::from_secs(2);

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
    /// For who merges: how long ago it began, a minute at most. Nothing read before then answers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Duration>,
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

    fn serve(
        &self,
        CarryAsk { pr, asked, since }: CarryAsk,
    ) -> Result<Option<CarryAnswer>, Infallible> {
        let tell = |carry: &mut Carry<'_>| {
            Ok::<CarryAnswer, CarryError>(match &asked {
                CarryQuestion::Heads(sha) => {
                    CarryAnswer::Heads(Carries::heads(carry, &pr, sha)?)
                }
                CarryQuestion::Kept(sha, verdict) => {
                    CarryAnswer::Counts(Carries::kept(carry, &pr, sha, verdict)?)
                }
                CarryQuestion::Step(sha, verdict) => {
                    CarryAnswer::Step(Carries::step(carry, &pr, sha, verdict)?)
                }
                CarryQuestion::OnBase(verdict) => {
                    CarryAnswer::Counts(Carries::on_base(carry, &pr, verdict)?)
                }
                CarryQuestion::ReadsOn(before, after) => {
                    CarryAnswer::Counts(Carries::reads_on(carry, &pr, before, after)?)
                }
            })
        };
        let answer = match since {
            Some(age) => self.lend_anew(age, tell),
            None => self.lend(tell),
        };
        let told =
            answer.inspect_err(|error| tracing::warn!(%error, "co daemon: a command hears of no earlier verdict"));
        Ok(told.ok())
    }
}

/// One question of a command to the daemon.
struct Asking<'a> {
    daemon: &'a dyn Daemon,
    /// How long ago who merges began.
    since: Option<Duration>,
    within: Duration,
    /// Why the daemon gave no answer.
    silent: Option<Unanswered>,
}

impl Asking<'_> {
    fn ask<T>(
        &mut self,
        pr: &PullRequestRef,
        asked: CarryQuestion,
        read: impl FnOnce(CarryAnswer) -> Option<T>,
    ) -> Result<T, Untold> {
        let ask = CarryAsk {
            pr: pr.clone(),
            asked,
            since: self.since,
        };
        match daemon::ask::<CarryRoute>(self.daemon, &ask, self.within) {
            Ok(answer) => answer.and_then(read).ok_or(Untold),
            Err(why) => {
                self.silent = Some(why);
                Err(Untold)
            }
        }
    }

    fn counts(
        &mut self,
        pr: &PullRequestRef,
        asked: CarryQuestion,
    ) -> Result<bool, Untold> {
        self.ask(pr, asked, |answer| match answer {
            CarryAnswer::Counts(counts) => Some(counts),
            CarryAnswer::Heads(_) | CarryAnswer::Step(_) => None,
        })
    }
}

impl Carries for Asking<'_> {
    type Error = Untold;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, Untold> {
        self.ask(
            pr,
            CarryQuestion::Heads(sha.clone()),
            |answer| match answer {
                CarryAnswer::Heads(heads) => Some(heads),
                CarryAnswer::Counts(_) | CarryAnswer::Step(_) => None,
            },
        )
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, Untold> {
        self.counts(
            pr,
            CarryQuestion::Kept(sha.clone(), Box::new(verdict.clone())),
        )
    }

    fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, Untold> {
        self.ask(
            pr,
            CarryQuestion::Step(sha.clone(), Box::new(verdict.clone())),
            |answer| match answer {
                CarryAnswer::Step(step) => Some(step),
                CarryAnswer::Heads(_) | CarryAnswer::Counts(_) => None,
            },
        )
    }

    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, Untold> {
        self.counts(pr, CarryQuestion::OnBase(Box::new(verdict.clone())))
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, Untold> {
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

/// The carry of a command: what the daemon answers, each question once in [`FRESH`]. A daemon that gave no answer is
/// asked nothing more.
pub struct Lent<'a> {
    daemon: &'a dyn Daemon,
    clock: Clock<'a>,
    carried: Carried,
    /// When the first of `carried` was asked at the earliest.
    asked: Duration,
    /// When who merges began.
    since: Option<Duration>,
    /// Whether no earlier verdict counts where no answer comes, in place of an error.
    lenient: bool,
    held: bool,
    silent: Option<Arc<GitHubError>>,
}

impl<'a> Lent<'a> {
    /// What `daemon` answers, timed by `clock`.
    pub fn new(daemon: &'a dyn Daemon, clock: Clock<'a>) -> Lent<'a> {
        Lent {
            daemon,
            asked: clock(),
            clock,
            carried: Carried::default(),
            since: None,
            lenient: false,
            held: false,
            silent: None,
        }
    }

    /// The same for who merges from now on: the daemon answers from what it reads of the request from this moment.
    pub fn anew(self) -> Lent<'a> {
        Lent {
            since: Some((self.clock)()),
            ..self
        }
    }

    /// The same for a record that a merge judges again: without an answer it is made, and no earlier verdict counts.
    pub fn lenient(self) -> Lent<'a> {
        Lent {
            lenient: true,
            ..self
        }
    }

    /// The answer to `question` about `pr` at `sha`; `none` is what stands where no earlier verdict counts.
    fn answer<T>(
        &mut self,
        (pr, sha): (&PullRequestRef, &Sha),
        none: T,
        question: impl Fn(&mut dyn Carries<Error = Untold>) -> Result<T, Untold>,
    ) -> Result<T, CarryError> {
        let now = (self.clock)();
        if !self.held && now.saturating_sub(self.asked) >= FRESH {
            self.carried = Carried::default();
            self.asked = now;
        }
        if let Ok(answer) = question(&mut &self.carried) {
            return Ok(answer);
        }
        let source = match &self.silent {
            Some(why) => Arc::clone(why),
            None => {
                let mut asking = Asking {
                    daemon: self.daemon,
                    // A longer age would let the daemon answer by a read from the merge's start.
                    since: self.since.map(|began| now.saturating_sub(began).min(FRESH)),
                    within: if self.held { LOCKED } else { ANSWERS },
                    silent: None,
                };
                let mut recorder = Recorder {
                    carry: &mut asking,
                    carried: mem::take(&mut self.carried),
                };
                let answer = question(&mut recorder);
                self.carried = recorder.carried;
                if let Ok(answer) = answer {
                    return Ok(answer);
                }
                let why = Arc::new(GitHubError::Untold(match &asking.silent {
                    Some(why) => why.to_string(),
                    None => "GitHub did not answer it".to_owned(),
                }));
                if asking.silent.is_some() {
                    self.silent = Some(Arc::clone(&why));
                }
                why
            }
        };
        let error = CarryError {
            pr: pr.clone(),
            sha: sha.clone(),
            source,
        };
        if self.lenient {
            tracing::warn!("{error}. No earlier verdict counts here; a merge asks again");
            return Ok(none);
        }
        Err(error)
    }
}

impl Carries for Lent<'_> {
    type Error = CarryError;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, CarryError> {
        self.answer((pr, sha), Vec::new(), |carry| carry.heads(pr, sha))
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        self.answer((pr, sha), false, |carry| carry.kept(pr, sha, verdict))
    }

    fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, CarryError> {
        self.answer((pr, sha), None, |carry| carry.step(pr, sha, verdict))
    }

    /// One given at no commit counts on none.
    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        let Some(given) = &verdict.sha else {
            return Ok(false)
        };
        self.answer((pr, given), false, |carry| carry.on_base(pr, verdict))
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, CarryError> {
        let Some(given) = &after.sha else {
            return Ok(false)
        };
        self.answer((pr, given), false, |carry| {
            carry.reads_on(pr, before, after)
        })
    }

    fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// The daemon reads the open requests ahead by itself.
    fn expect(&mut self, _prs: &[&PullRequestRef]) {}

    /// The daemon takes no fact from a command.
    fn told(&mut self, _pr: &PullRequestRef, _tips: &Tips, _age: Duration) {}
}

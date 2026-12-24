//! Who does an act: `co` on an account, or a program of the company's own. Whatever a doer says, GitHub is read after it.

use std::fs::{self, File, TryLockError};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::PathBuf;
use std::time::Duration;

use co_core::company::{APP_LOGIN, OWNER_LOGIN};
use co_core::{Account, At, Clock, Doer, Repo, RunError};
use jiff::Timestamp;

use crate::act::program::Programs;
use crate::act::pull_request::OnPull;
use crate::act::release::OnRelease;
use crate::act::workflow::OnRun;
use crate::act::{Act, ActError, Acting, Before, Ended, OnGitHub, Seen, Stood};
use crate::github::error::GitHubError;
use crate::github::gh::Sign;
use crate::{AskAgain, Gh};

/// How long after its start an act may still show on GitHub, where its doer was slow or failed.
const LATE: Duration = Duration::from_secs(600);

/// Signs the company's App in.
pub trait AppSignIn {
    /// A token of the App for `repo` alone, or why there is none.
    fn token(&self, repo: &Repo) -> Result<String, String>;
}

/// The doers of the company's acts.
pub struct Doers<'a, S, C> {
    /// Reads GitHub, and acts there on the owner's account.
    pub github: &'a Gh,
    /// The App's sign-in.
    pub app: S,
    /// The company's own programs.
    pub programs: Programs<'a>,
    /// The folder of the locks: whoever starts an act holds the one of its page, in whatever process.
    pub locks: PathBuf,
    /// How GitHub is asked again whether a pull request merges, or for a run it has just made.
    pub again: AskAgain,
    /// The time.
    pub clock: C,
}

/// The lock of an act's page, held until dropped.
struct PageLock(File);

impl AsFd for PageLock {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl Drop for PageLock {
    /// Closing the file would not do: a child that another thread starts holds a copy of it until it runs its program,
    /// and the next start would be refused for as long.
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            tracing::warn!(%error, "co_github::act::doers::PageLock::drop: the lock stays until its file closes");
        }
    }
}

/// One start of an act.
#[derive(Clone, Copy)]
struct Start<'s> {
    act: &'s Act,
    doer: &'s Doer,
    /// What stood there at the look before it.
    before: &'s Before,
}

impl Act {
    /// It as GitHub takes it; none for an act of several steps.
    fn on_github(&self) -> Option<Box<dyn OnGitHub + '_>> {
        if let Some(on) = OnPull::of(self) {
            return Some(Box::new(on));
        }
        if let Some(on) = OnRun::of(self) {
            return Some(Box::new(on));
        }
        OnRelease::of(self).map(|on| Box::new(on) as Box<dyn OnGitHub + '_>)
    }
}

impl<S: AppSignIn, C: Clock> Doers<'_, S, C> {
    /// The lock of `act`'s page; none while another start holds it.
    fn lock(&self, act: &Act) -> io::Result<Option<PageLock>> {
        fs::create_dir_all(&self.locks)?;
        let name: String = act
            .page()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.locks.join(name))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(PageLock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }

    /// Has the doer of `start` do its act, which is `on`, while `lock` is held.
    fn run(&self, start: Start<'_>, on: &dyn OnGitHub, lock: BorrowedFd<'_>) -> Ended {
        let Start { act, doer, before } = start;
        let token = match doer {
            Doer::Program { file, .. } => return self.programs.run(file, act, lock),
            Doer::Account(Account::Owner) => None,
            Doer::Account(Account::App) => match self.app.token(act.repo()) {
                Ok(token) => Some(token),
                Err(why) => return Ended::Refused(ActError::SignIn(why).to_string()),
            },
        };
        let sign = Sign {
            token: token.as_deref(),
            lock,
        };
        match on.prepare(self.github, self.again, sign, before) {
            Ok(None) => {}
            Ok(Some(why)) => return Ended::Refused(why),
            Err(e) => return Ended::Refused(format!("GitHub did not make it ready for the act: {e}")),
        }
        match on.send(self.github, self.again, sign) {
            Ok(link) => Ended::Took { link },
            Err(GitHubError::Failed { stderr, .. }) => {
                let why = self.programs.told(&stderr);
                // An answer of 400 to 499 is GitHub's no; after any other failure the call may have arrived.
                match stderr.contains("(HTTP 4") {
                    true => Ended::Refused(format!("GitHub refused it: {why}")),
                    false => Ended::Open(why),
                }
            }
            Err(
                e @ GitHubError::Run {
                    source: RunError::Spawn { .. },
                    ..
                },
            ) => Ended::Refused(e.to_string()),
            Err(e) => Ended::Open(e.to_string()),
        }
    }

    /// Until when a trace of what began at `from` may still come.
    fn late(from: At) -> At {
        let from = Timestamp::from(from);
        from.checked_add(LATE).unwrap_or(from).into()
    }

    /// `stood` as the caller stores it. What isn't there yet is not done once its time is over.
    fn told(&self, stood: Stood, before: &Before) -> Seen {
        let until = Self::late(before.at);
        match stood {
            Stood::Done { link, by } => Seen::Done { link: Some(link), by },
            Stood::Runs { link, waits } => Seen::Runs { link, waits },
            Stood::Never(why) => Seen::NotDone { why },
            Stood::Waits(why) if self.clock.now() >= Timestamp::from(until) => Seen::NotDone {
                why: why.unwrap_or_else(|| "GitHub shows nothing of it".into()),
            },
            Stood::Waits(why) => Seen::Unknown {
                why: why.unwrap_or_else(|| "GitHub shows nothing of it yet".into()),
                until: Some(until),
            },
            Stood::Unclear { why, again } => Seen::Unknown {
                why,
                until: again.then(|| Self::late(self.clock.now().into())),
            },
        }
    }

    /// What is known where GitHub gave no answer.
    fn unread(&self, error: &GitHubError) -> Seen {
        Seen::Unknown {
            why: format!("GitHub did not say what stands there: {error}"),
            until: Some(Self::late(self.clock.now().into())),
        }
    }
}

impl<S: AppSignIn, C: Clock> Acting for Doers<'_, S, C> {
    fn before(&self, act: &Act, doer: &Doer) -> Result<Before, ActError> {
        let on = act.on_github().ok_or(ActError::NoStart)?;
        let by = match doer {
            Doer::Account(Account::Owner) => Some(OWNER_LOGIN.to_owned()),
            Doer::Account(Account::App) => {
                self.app.token(act.repo()).map_err(ActError::SignIn)?;
                Some(APP_LOGIN.to_owned())
            }
            Doer::Program { file, login } => {
                self.programs.ready(file)?;
                login.clone()
            }
        };
        let empty = Before {
            at: self.clock.now().into(),
            by,
            program: matches!(doer, Doer::Program { .. }),
            newest: None,
            approvals: Vec::new(),
            base: None,
            draft: false,
        };
        on.before(self.github, self.again, empty)
    }

    fn start(&self, act: &Act, doer: &Doer, before: &Before) -> Seen {
        let not_done = |why: String| Seen::NotDone { why };
        let Some(on) = act.on_github() else {
            return not_done(ActError::NoStart.to_string());
        };
        let lock = match self.lock(act) {
            Ok(Some(lock)) => lock,
            Ok(None) => return not_done("another start on the same page still runs, so nothing was started".into()),
            Err(e) => return not_done(format!("its lock can't be taken, so nothing was started: {e}")),
        };
        // Read again under the lock: whoever held it before may have done the same act.
        match on.stood(self.github, before, None) {
            Ok(Stood::Waits(None)) => {}
            Ok(Stood::Never(why) | Stood::Waits(Some(why))) => return not_done(why),
            Ok(stood) => return self.told(stood, before),
            Err(e) => {
                return not_done(format!(
                    "GitHub did not say what stands there, so nothing was started: {e}"
                ));
            }
        }
        let ended = self.run(Start { act, doer, before }, on.as_ref(), lock.as_fd());
        let link = match &ended {
            Ended::Took { link } => link.clone(),
            _ => None,
        };
        match (on.stood(self.github, before, link.as_deref()), ended) {
            (Ok(Stood::Waits(_)), Ended::Refused(why)) => not_done(why),
            (Ok(Stood::Waits(_)), Ended::Open(why)) => self.told(Stood::Unclear { why, again: true }, before),
            (Ok(Stood::Waits(_)), Ended::Took { .. }) => {
                let why = "GitHub took it and doesn't show it yet".into();
                self.told(Stood::Unclear { why, again: true }, before)
            }
            (Ok(stood), _) => self.told(stood, before),
            // The run is there, though GitHub didn't say how it stands.
            (Err(_), Ended::Took { link: Some(link) }) => Seen::Runs { link, waits: false },
            (Err(e), _) => self.unread(&e),
        }
    }

    fn seen(&self, act: &Act, before: &Before, link: Option<&str>) -> Seen {
        let Some(on) = act.on_github() else {
            return Seen::Unknown {
                why: ActError::NoStart.to_string(),
                until: None,
            };
        };
        match on.stood(self.github, before, link) {
            Ok(stood) => self.told(stood, before),
            Err(e) => self.unread(&e),
        }
    }
}

//! Who does an act: `co` on an account, or a program of the company's own. Whatever a doer says, GitHub is read after it.

use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    io,
    os::fd::{
        AsFd as _,
        BorrowedFd,
    },
    path::PathBuf,
    slice,
    time::Duration,
};

use co_core::{
    Account,
    At,
    Clock,
    Doer,
    PrState,
    PullRequestRef,
    Repo,
    RunError,
    Sha,
    company::{
        APP_LOGIN,
        OWNER_LOGIN,
    },
};
use co_sys::FileLock;
use jiff::Timestamp;

use crate::{
    AskAgain,
    Gh,
    GitHub as _,
    act::{
        Act,
        ActError,
        Acting,
        Before,
        Ended,
        HeldBack,
        OnGitHub,
        Prepared,
        Ready,
        Rules,
        Seen,
        Stood,
        WaitsOn,
        comment::OnConversation,
        program::{
            Programs,
            Runnable as _,
        },
        pull_request::{
            Approvals as _,
            OnPull,
            UNMERGED,
        },
        release::OnRelease,
        workflow::OnRun,
    },
    github::{
        answers::Answers,
        error::GitHubError,
        gh::Sign,
        reader::AppLogin,
    },
};

/// How long after its start an act may still show on GitHub, where its doer was slow or failed.
const LATE: Duration = Duration::from_secs(600);

/// Signs the company's App in.
pub trait AppSignIn {
    /// Why there is no token.
    type Error: Error + Send + Sync + 'static;

    /// A token of the App for `repo` alone.
    fn token(&self, repo: &Repo) -> Result<String, Self::Error>;

    /// Whether `error` says that GitHub gave no answer, so that another try may bring a token.
    fn unanswered(error: &Self::Error) -> bool;
}

/// The doers of the company's acts.
pub struct Doers<'a, S, C> {
    /// Reads GitHub, and acts there on the owner's account.
    pub github: &'a Gh,
    /// The App's sign-in.
    pub app: S,
    /// The company's own programs.
    pub programs: Programs,
    /// The folder of the locks: whoever starts an act holds the one of its page, in whatever process.
    pub locks: PathBuf,
    /// How GitHub is asked again whether a pull request merges, or for a run it has just made.
    pub again: AskAgain,
    /// How long a merge waits for the end of another act on its pull request.
    pub waits: Duration,
    /// The time.
    pub clock: C,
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
        if let Some(on) = OnConversation::of(self) {
            return Some(Box::new(on));
        }
        if let Some(on) = OnRun::of(self) {
            return Some(Box::new(on));
        }
        OnRelease::of(self).map(|on| Box::new(on) as Box<dyn OnGitHub + '_>)
    }
}

impl<S: AppSignIn, C: Clock> Doers<'_, S, C> {
    /// The lock of `name`, such as an act's page; none while another holds it.
    fn lock(&self, name: &str) -> io::Result<Option<FileLock>> {
        fs::create_dir_all(&self.locks)?;
        FileLock::try_open(&self.lock_file(name))
    }

    /// The file of the lock of `name`, which stays once it was taken.
    fn lock_file(&self, name: &str) -> PathBuf {
        let name: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        self.locks.join(name)
    }

    /// The lock of the page of `act`.
    fn lock_of(&self, act: &Act) -> Result<FileLock, ActError> {
        match self.lock(&act.page()) {
            Ok(Some(lock)) => Ok(lock),
            Ok(None) => Err(ActError::Stands("another act on it still runs".to_owned())),
            Err(e) => Err(ActError::Stands(format!("its lock can't be had: {e}"))),
        }
    }

    /// The name of the lock that a run holds while it approves `pr` from the owner's account and merges it.
    fn approval(pr: &PullRequestRef) -> String {
        format!("approval {pr}")
    }

    /// A token of the App for `repo` alone.
    fn token(&self, repo: &Repo) -> Result<String, ActError> {
        self.app
            .token(repo)
            .map_err(|why| match S::unanswered(&why) {
                true => ActError::Unanswered(Box::new(why)),
                false => ActError::SignIn(Box::new(why)),
            })
    }

    /// The App signed in for `repo`.
    fn login(&self, repo: &Repo) -> Result<AppLogin, ActError> {
        Ok(AppLogin {
            account: repo.owner().to_owned(),
            token: self.token(repo)?,
        })
    }

    /// Has the doer of `start` do its act, which is `on`, while `lock` is held.
    fn run(&self, start: Start<'_>, on: &dyn OnGitHub, lock: BorrowedFd<'_>) -> Ended {
        let Start { act, doer, before } = start;
        let app = match doer {
            Doer::Program { file, .. } => return self.programs.run(file, act, lock),
            Doer::Account(Account::Owner) => None,
            Doer::Account(Account::App) => match self.login(act.repo()) {
                Ok(login) => Some(login),
                Err(why) => return Ended::Refused(why.to_string()),
            },
        };
        let sign = Sign {
            app: app.as_ref(),
            lock,
        };
        // With 405 and 409 GitHub answers how the pull request stands; any other no is to the call itself.
        let refuses =
            |status| (400..500).contains(&status) && ![405, 409].contains(&status);
        let text = match on.prepare(self.github, self.again, sign, before) {
            Ok(Prepared::Goes { text }) => text,
            Ok(Prepared::Stopped(why)) => return Ended::HeldBack(why),
            Err(e) => {
                let why = format!("GitHub did not make it ready for the act: {e}");
                return match e.refused(refuses) {
                    _ if e.limited() => Ended::Limited(why),
                    true => Ended::Refused(why),
                    false => Ended::HeldBack(why),
                };
            }
        };
        match on.send(self.github, self.again, sign, Ready { before, text }) {
            Ok(link) => Ended::Took { link },
            Err(e @ GitHubError::Paused { .. }) => Ended::Limited(e.to_string()),
            Err(ref e @ GitHubError::Failed { ref stderr, .. }) => {
                let why = self.programs.told(stderr);
                // An answer of 400 to 499 is GitHub's no; after any other failure the call may have arrived.
                if e.limited() {
                    Ended::Limited(format!("GitHub refused it: {why}"))
                } else if e.refused(refuses) {
                    Ended::Refused(format!("GitHub refused it: {why}"))
                } else if e.refused(|status| (400..500).contains(&status)) {
                    Ended::HeldBack(format!("GitHub refused it: {why}"))
                } else {
                    Ended::Open(why)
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
            Stood::Done { link, by } => Seen::Done {
                link: Some(link),
                by,
            },
            Stood::Runs { link, waits } => Seen::Runs { link, waits },
            Stood::Never(why) => Seen::NotDone { why },
            Stood::Waits(why) if self.clock.now() >= Timestamp::from(until) => {
                Seen::NotDone {
                    why: why.unwrap_or_else(|| "GitHub shows nothing of it".into()),
                }
            }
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
    fn before(&self, act: &Act, doer: &Doer, pressed: bool) -> Result<Before, ActError> {
        let on = act.on_github().ok_or(ActError::NoStart)?;
        let by = match doer {
            Doer::Account(Account::Owner) => {
                Some(OWNER_LOGIN.get().ok_or(ActError::NoOwnerLogin)?.to_owned())
            }
            Doer::Account(Account::App) => {
                self.token(act.repo())?;
                APP_LOGIN.get().map(str::to_owned)
            }
            Doer::Program { file, login } => {
                file.ready(&self.programs.folder)?;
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
            pressed,
        };
        on.before(self.github, self.again, empty)
    }

    fn start(&self, act: &Act, doer: &Doer, before: &Before) -> Seen {
        let not_done = |why: String| Seen::NotDone { why };
        let Some(on) = act.on_github() else {
            return not_done(ActError::NoStart.to_string());
        };
        let lock = match self.lock(&act.page()) {
            Ok(Some(lock)) => lock,
            Ok(None) if matches!(act, Act::Merge { .. }) => {
                return self.after_another(act, on.as_ref(), before);
            }
            Ok(None) => {
                return not_done(
                    "an earlier press on it is still running, so nothing was started"
                        .into(),
                )
            }
            Err(e) => {
                return not_done(format!("it couldn't be started. Press again: {e}"))
            }
        };
        self.started(Start { act, doer, before }, on.as_ref(), &lock)
    }

    fn waits(&self, act: &Act, before: &Before) -> Option<HeldBack> {
        let on = act.on_github()?;
        let back = on.waits(self.github, before)?;
        let ruled = on.ruled().filter(|_| back.on == WaitsOn::Rule);
        Some(HeldBack {
            rules: ruled.and_then(|pr| self.rules(pr)),
            ..back
        })
    }

    fn reserve(&self, pr: &PullRequestRef) -> Result<FileLock, ActError> {
        // Each start inside it takes the lock of the page.
        match self.lock(&Self::approval(pr)) {
            Ok(Some(lock)) => Ok(lock),
            Ok(None) => Err(ActError::Stands("another run approves it now".to_owned())),
            Err(e) => Err(ActError::Stands(format!("it couldn't be reserved: {e}"))),
        }
    }

    fn withdraw(&self, act: &Act) -> Result<(), ActError> {
        let on = OnPull::of(act).ok_or(ActError::NoStart)?;
        let lock = self.lock_of(act)?;
        let sign = Sign {
            app: None,
            lock: lock.file().as_fd(),
        };
        on.withdraw(self.github, sign)
    }

    fn approve(&self, pr: &PullRequestRef, head: &Sha) -> Result<(), ActError> {
        self.as_app(pr, head, |act, on, sign| {
            let before = self.before(act, &Doer::Account(Account::App), false)?;
            let ready = Ready {
                before: &before,
                text: None,
            };
            on.send(self.github, self.again, sign, ready)?;
            Ok(())
        })
    }

    fn retract(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
        approvals: &BTreeSet<u64>,
    ) -> Result<bool, ActError> {
        self.as_app(pr, head, |_, on, sign| {
            on.retract(self.github, approvals, sign)
        })
    }

    fn take_back_left(&self, pr: &PullRequestRef) -> Result<Vec<Sha>, ActError> {
        let unread = |e: io::Error| {
            ActError::Stands(format!("the lock of its approval can't be had: {e}"))
        };
        let name = Self::approval(pr);
        // Every approval takes the lock first, and its file stays: without one GitHub isn't asked.
        if !self.lock_file(&name).try_exists().map_err(unread)?
            || pr.by_company(self.github)?.is_empty()
        {
            return Ok(Vec::new());
        }
        // The run that holds it takes its own approval back.
        let Some(lock) = self.lock(&name).map_err(unread)? else {
            return Ok(Vec::new());
        };
        let left = pr.by_company(self.github)?;
        if left.is_empty() || self.github.pulled(pr)?.state != PrState::Open {
            return Ok(Vec::new());
        }
        for (id, _) in &left {
            let sign = Sign {
                app: None,
                lock: lock.file().as_fd(),
            };
            pr.dismiss(self.github, *id, UNMERGED, sign)?;
        }
        Ok(left.into_iter().map(|(_, head)| head).collect())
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

impl<S: AppSignIn, C: Clock> Doers<'_, S, C> {
    /// Has the App do `does` about its approval of `head` of `pr`, while no other act on the page runs.
    fn as_app<T>(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
        does: impl FnOnce(&Act, OnPull<'_>, Sign<'_>) -> Result<T, ActError>,
    ) -> Result<T, ActError> {
        let act = Act::Approve {
            pr: pr.clone(),
            head: head.clone(),
        };
        let on = OnPull::of(&act).ok_or(ActError::NoStart)?;
        let lock = self.lock_of(&act)?;
        let app = self.login(&pr.repo)?;
        let sign = Sign {
            app: Some(&app),
            lock: lock.file().as_fd(),
        };
        does(&act, on, sign)
    }

    /// How `pr` stands before the rules of its branch; none where GitHub doesn't say.
    fn rules(&self, pr: &PullRequestRef) -> Option<Rules> {
        let one = slice::from_ref(pr);
        let checks = self
            .github
            .checks_now(one)
            .and_then(Answers::whole)
            .ok()?
            .get(pr)?
            .required_checks();
        let decision = self
            .github
            .merge_states(one)
            .and_then(Answers::whole)
            .ok()?
            .get(pr)?
            .decision;
        Some(Rules { checks, decision })
    }

    /// What became of the merge `act`, which is `on`, once the act on its page ended that runs now. It starts nothing itself: what
    /// was judged before that wait may be old, and whoever pressed it judges it anew.
    fn after_another(&self, act: &Act, on: &dyn OnGitHub, before: &Before) -> Seen {
        match FileLock::open_within(&self.lock_file(&act.page()), self.waits) {
            Ok(Some(ended)) => drop(ended),
            Ok(None) => {
                return Seen::Unknown {
                    why: "an earlier press on it is still running".to_owned(),
                    until: Some(Self::late(self.clock.now().into())),
                };
            }
            Err(e) => {
                return Seen::NotDone {
                    why: format!("the end of an earlier press on it is not known: {e}"),
                };
            }
        }
        let mut stood = on.stood(self.github, before, None);
        // The other press lets go of the lock once GitHub took its merge, which may show a few seconds later.
        if matches!(stood, Ok(Stood::Waits(_))) {
            self.again.until(|| {
                stood = on.stood(self.github, before, None);
                !matches!(stood, Ok(Stood::Waits(_)))
            });
        }
        match stood {
            Ok(Stood::Waits(None)) => Seen::NotDone {
                why: "an earlier press on it ended and did not merge it".to_owned(),
            },
            Ok(Stood::Waits(Some(why))) => self.held_back(on, before, why),
            Ok(stood) => self.told(stood, before),
            Err(e) => self.unread(&e),
        }
    }

    /// How a start of `on` that did nothing ends, for `why`: it waits where what stopped it can pass.
    fn held_back(&self, on: &dyn OnGitHub, before: &Before, why: String) -> Seen {
        match on.waits(self.github, before) {
            Some(back) => Seen::Waits { on: back.on, why },
            None => Seen::NotDone { why },
        }
    }

    /// Has the doer of `start` do its act, which is `on`, once while `lock` is held, then reads what became of it.
    fn started(&self, start: Start<'_>, on: &dyn OnGitHub, lock: &FileLock) -> Seen {
        let not_done = |why: String| Seen::NotDone { why };
        let before = start.before;
        // Read again under the lock: whoever held it before may have done the same act.
        match on.stood(self.github, before, None) {
            Ok(Stood::Waits(None)) => {}
            Ok(Stood::Never(why)) => return not_done(why),
            Ok(Stood::Waits(Some(why))) => return self.held_back(on, before, why),
            Ok(stood) => return self.told(stood, before),
            Err(e) => {
                let why = format!(
                    "GitHub did not say what stands there, so nothing was started: {e}"
                );
                return self.held_back(on, before, why);
            }
        }
        // GitHub's own call lets an account pass that the rule doesn't bind.
        match on.unpassed(self.github, before) {
            Ok(None) => {}
            Ok(Some(why)) => return not_done(why),
            Err(e) => {
                return not_done(format!(
                    "GitHub did not say how its checks stand, so nothing was started: {e}"
                ));
            }
        }
        let ended = self.run(start, on, lock.file().as_fd());
        let link = match &ended {
            Ended::Took { link } => link.clone(),
            _ => None,
        };
        match (on.stood(self.github, before, link.as_deref()), ended) {
            (Ok(Stood::Waits(_)), Ended::Refused(why)) => not_done(why),
            (Ok(Stood::Waits(_)), Ended::HeldBack(why)) => {
                self.held_back(on, before, why)
            }
            (Ok(Stood::Waits(_)) | Err(_), Ended::Limited(why)) => {
                match on.may_wait(before) {
                    true => Seen::Waits {
                        on: WaitsOn::Github,
                        why,
                    },
                    false => not_done(why),
                }
            }
            (Ok(Stood::Waits(_)), Ended::Open(why)) => {
                self.told(Stood::Unclear { why, again: true }, before)
            }
            (Ok(Stood::Waits(_)), Ended::Took { .. }) => {
                let why = "GitHub took it and doesn't show it yet".into();
                self.told(Stood::Unclear { why, again: true }, before)
            }
            (Ok(stood), _) => self.told(stood, before),
            // The run is there, though GitHub didn't say how it stands.
            (Err(_), Ended::Took { link: Some(link) }) => {
                Seen::Runs { link, waits: false }
            }
            (Err(e), _) => self.unread(&e),
        }
    }
}

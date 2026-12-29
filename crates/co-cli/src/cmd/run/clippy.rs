//! What Clippy finds in a commit that is about to be pushed, as the daemon tells it by the build of the commit's index.

use std::{
    io::Write,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_callers::Remarks;
use co_core::{
    Refusal,
    System,
    daemon::ask,
};
use co_run::{
    OfPush,
    Offers,
    Said,
    SaysClippy,
    What,
};
use co_watch::{
    pointed::Pointed,
    pushed::{
        ClippyRoute,
        Looked,
        Pushed,
    },
};

use super::Queue;
use crate::cmd::callers::Here;

/// How long a push waits for the build of its commit: past the longest that one takes, with one before it.
const LONGEST: Duration = Duration::from_secs(15 * 60);

/// The least time between two asks for one build.
const PAUSE: Duration = Duration::from_secs(2);

/// Asks the daemon of the queue's company.
pub(crate) struct AsksDaemon<'q, 'c, 'e>(pub(crate) &'q Queue<'c, 'e>);

impl AsksDaemon<'_, '_, '_> {
    /// The commit of `what`, with the branch that its push goes to.
    fn pushed(&self, what: &What) -> Result<Pushed, Refusal> {
        let lacks = |part: &str| Refusal::new(format!("the run names no {part}"));
        let repo = what.repo.clone().ok_or_else(|| lacks("repository"))?;
        let head = what.commit.clone().ok_or_else(|| lacks("commit"))?;
        let Some(OfPush::Checks(push)) = what.push else {
            return Err(lacks("push"));
        };
        let push = self.0.runs.one(push)?.entry;
        let branch = push.target().ok_or_else(|| lacks("branch"))?.to_string();
        let here = Here {
            clone: what.clone.clone(),
            repo: repo.clone(),
        };
        let base = here.base(&head)?;
        let commits = here.since(&base, &head)?;
        Ok(Pushed {
            change: Pointed { repo, base, head },
            branch,
            commits,
        })
    }

    /// What the daemon says of `pushed`, which `clone` holds, once that is built.
    #[expect(
        clippy::disallowed_methods,
        reason = "one that waits beside too many others is answered at once, and nothing tells it of the build's end"
    )]
    fn looked(&self, pushed: &Pushed, what: &What) -> Result<Remarks, Refusal> {
        let company = self.0.company;
        let began = Instant::now();
        let mut is_handed = false;
        loop {
            let asked = Instant::now();
            let looked = ask::<ClippyRoute>(company.daemon()?, pushed, Pushed::DEADLINE);
            match looked.map_err(Refusal::of)? {
                Looked::Said(remarks) => return Ok(remarks),
                Looked::NotHere(why) => return Err(Refusal::new(why)),
                Looked::Unknown if is_handed => {
                    return Err(Refusal::new("what was handed over is gone"));
                }
                Looked::Unknown => {
                    pushed
                        .hand_over(
                            &what.clone,
                            &company.members_dir()?,
                            &System::default(),
                        )
                        .map_err(Refusal::of)?;
                    is_handed = true;
                }
                Looked::UnderWay if began.elapsed() > LONGEST => {
                    return Err(Refusal::new(format!(
                        "its build did not end in {} minutes",
                        LONGEST.as_secs() / 60
                    )));
                }
                Looked::UnderWay => thread::sleep(PAUSE.saturating_sub(asked.elapsed())),
            }
        }
    }
}

impl SaysClippy for AsksDaemon<'_, '_, '_> {
    fn said(&self, what: &What, log: &mut dyn Write) -> Result<Said, Refusal> {
        let remarks = self.looked(&self.pushed(what)?, what)?;
        write!(log, "{}", remarks.refused())
            .map_err(|error| Refusal::new(format!("the run's log: {error}")))?;
        Ok(Said {
            is_clean: remarks.is_clean(),
            patch: Offers::patch_of(&remarks.offers, what, &System::default()),
        })
    }
}

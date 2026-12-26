//! The company's main checkout follows main: every session and the daemon read the settings there, so what merged holds
//! only once it lies there. This duty has it moved at each push to main, and asks a team lead once where something holds
//! it back that a person has to end.

use std::collections::BTreeSet;
use std::io;
use std::process::Child;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use co_core::{Refusal, Repo, Sha, TEAM_LEAD, Whole as _};
use co_messages::messages::record::Wake;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::duty::{Duty, News, Tell};
use crate::event::GitHubEvent;
use crate::hook::Kind;
use crate::prs::Hears;

/// How often it looks with no news, for a push that nobody told of.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How soon it looks again while something holds the checkout back: nothing tells when a person has ended it.
const AGAIN: Duration = Duration::from_secs(5 * 60);
/// The branch that the checkout follows.
pub(crate) const MAIN: &str = "main";

/// Where the main checkout stands after a look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Followed {
    /// At main.
    AtMain,
    /// It stays behind main for this reason, which ends by itself.
    Waits(String),
    /// It stays behind main, for this reason, until somebody ends it.
    Held(String),
}

/// Who moves the main checkout.
pub trait Follows: Send + 'static {
    /// Moves it to main where nothing holds it back.
    fn follow(&self) -> Result<Followed, Refusal>;

    /// What its settings name that the company's staff lacks, a line each; none where the staff does not read.
    fn strangers(&self) -> Option<Vec<String>>;
}

/// Who knows how a commit came to main.
pub trait Comes: Send + 'static {
    /// Which of `commits`, main's newest first, came otherwise than by a merge of the company's own, and why; none where
    /// each did. What cannot be told counts as otherwise.
    fn otherwise(&self, commits: &[Sha]) -> Option<String>;
}

/// Hears a push to main of the company's repository, and the end of a call that held the checkout back.
pub struct MainNews {
    company: Repo,
    bell: SyncSender<()>,
}

/// The bell that [`MainNews`] rings; the first who waits on it takes it.
#[derive(Clone)]
pub struct MainBell(Arc<Mutex<Option<Receiver<()>>>>);

impl MainNews {
    /// What hears of `company`, and what the duty waits on.
    pub fn of(company: Repo) -> (MainNews, MainBell) {
        // One place: news that waits already covers the next.
        let (bell, rung) = mpsc::sync_channel(1);
        (MainNews { company, bell }, MainBell(Arc::new(Mutex::new(Some(rung)))))
    }

    /// Has the duty look once `call` has ended: a `co version` holds the checkout back as long as it runs, also one that
    /// finds nothing to bring.
    pub fn after(self: Arc<Self>, mut call: Child) -> io::Result<()> {
        thread::Builder::new()
            .name("co version".to_owned())
            .spawn(move || {
                let ended = call.wait();
                self.ring();
                ended
            })
            .map(drop)
    }

    fn ring(&self) {
        // Full or closed: a look is due already, or nobody looks.
        let _ = self.bell.try_send(());
    }
}

impl Hears for MainNews {
    fn hear(&self, event: &GitHubEvent) {
        if event.kind == Kind::Push && event.repo == self.company && event.branch.as_deref() == Some(MAIN) {
            self.ring();
        }
    }
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowTold {
    /// What a lead was told holds the checkout back; none once it stands at main.
    held: Option<String>,
    /// What the settings at main name that the staff lacks, as a lead was told of it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    strangers: BTreeSet<String>,
}

/// The duty.
pub struct FollowMain<F> {
    follows: F,
    bell: MainBell,
    /// Whether the last look left the checkout behind main.
    behind: bool,
    /// What held it back at the last look, and since when. GitHub may tell of a merge a little after its push, so a cause
    /// counts once it has stood for [`AGAIN`], however often it was looked at meanwhile.
    seen: Option<(String, Timestamp)>,
}

impl<F: Follows> FollowMain<F> {
    /// The duty that has `follows` move the checkout as `bell` rings.
    pub fn of(follows: F, bell: MainBell) -> FollowMain<F> {
        FollowMain {
            follows,
            bell,
            behind: false,
            seen: None,
        }
    }
}

impl<F: Follows> FollowMain<F> {
    /// What a lead hears of the names that the settings at main hold and the staff lacks: each once.
    fn strangers(&self, told: &mut FollowTold) -> Vec<Tell> {
        told.held = None;
        // A staff that does not read leaves what was told as it is.
        let Some(strangers) = self.follows.strangers() else {
            return Vec::new();
        };
        let strangers: BTreeSet<String> = strangers.into_iter().collect();
        let new: Vec<&str> = strangers.difference(&told.strangers).map(String::as_str).collect();
        let tells = (!new.is_empty()).then(|| {
            let text = format!(
                "**The settings on main name somebody the staff lacks.** `co settings check` tells it and refuses \
                 nothing:\n- {}\nHire the member, or take the name out of the settings.",
                new.join("\n- ")
            );
            Tell::ask(TEAM_LEAD, text, Wake::Now)
        });
        told.strangers = strangers;
        tells.into_iter().collect()
    }
}

impl<F: Follows> Duty for FollowMain<F> {
    const NAME: &'static str = "follow-main";
    const EVERY: Duration = EVERY;
    type Told = FollowTold;
    type Error = Refusal;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.behind.then(|| now + AGAIN)
    }

    /// The first call takes the bell.
    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let bell = self.bell.0.lock().whole().take();
        Ok(bell.map(|bell| Box::new(bell) as Box<dyn News>))
    }

    fn pass(&mut self, told: &mut FollowTold, now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        let followed = self.follows.follow()?;
        self.behind = followed != Followed::AtMain;
        let held = match followed {
            Followed::AtMain => {
                self.seen = None;
                return Ok(self.strangers(told));
            }
            Followed::Waits(why) => {
                tracing::info!(%why, "the main checkout waits behind main");
                return Ok(Vec::new());
            }
            Followed::Held(why) => Some(why),
        };
        let since = match &self.seen {
            Some((seen, since)) if held.as_ref() == Some(seen) => *since,
            _ => now,
        };
        self.seen = held.clone().map(|why| (why, since));
        if held.is_some() && now < since + AGAIN {
            return Ok(Vec::new());
        }
        let new = held.as_ref().filter(|why| told.held.as_ref() != Some(why));
        let tells = new.map(|why| {
            let text = format!(
                "**The main checkout stays behind main, so what merged does not hold yet.** {why}\nIt follows by itself \
                 within {} minutes once that is over.",
                AGAIN.as_secs() / 60
            );
            Tell::ask(TEAM_LEAD, text, Wake::Now)
        });
        let tells = tells.into_iter().collect();
        told.held = held;
        Ok(tells)
    }
}

//! The door of the owner's page. A browser is let in once: it shows a code, the owner types that code to a manager, and
//! the manager lets the browser in under a name. From then on the browser proves itself with two passes, one to look and
//! one to press, which nobody else holds.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{fmt, fs, io};

use co_core::daemon::{Route, Serves};
use co_core::{At, Clock, Refusal, Replace as _};
use co_session::prompt::Prompted;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::answer::{Answer, Asking};
use crate::members::Staff;

mod desk;
mod pass;
mod passkey;
mod provider;
mod signed_in;

pub use desk::{
    BringRoute, Brings, BroughtBy, CloseRoute, DoorNews, EnrollRoute, JoinsRoute, LeaveRoute, Leaving, NoSignIn,
    ProveRoute, ProvenWith, Proves, ProviderButton, ReopenRoute, SignInDesk, SignInStart, SignOut, SignOutRoute,
    SignedInRoute, SignsOut, StartRoute, TakeNewRoute, TakeOffRoute,
};
pub(crate) use pass::Random;
use pass::Salt;
pub use pass::{BrowserLabel, EntryCode, NotABrowserLabel, NotAPass, NotAnEntryCode, Pass, PassDigest};
pub use passkey::{Encoded, Made, Passkey, PasskeyError, PasskeyKey, Passkeys, Purpose, Signed, Told};
pub use provider::{
    BACK, Claim, Code, Errand, Leaves, NotACode, NotASecret, PageSecret, ProviderError, Providers, Returns, Trip,
    Vouched,
};
pub use signed_in::{
    Brought, BrowserHere, Closed, Company, Enrolled, Holds, Joined, Joins, Let, Listed, NewProof, Proof, ProofKind,
    Proven, SignInError, SignIns, SignedIn, Stood,
};

/// How many browsers wait for their code at once; one more pushes the oldest out.
const WAITING: usize = 5;

/// How long a code can be typed, and how long the browser then has to come in.
const CODE_LASTS: SignedDuration = SignedDuration::from_mins(10);

/// How long a browser stays let in without being used.
const UNUSED: SignedDuration = SignedDuration::from_hours(30 * 24);

/// How far apart two uses are written down.
const USED_EVERY: SignedDuration = SignedDuration::from_hours(24);

/// The version of the file.
const VERSION: u8 = 1;

/// What a person typed to a member, as the member's own conversation holds it.
pub trait Chats: Send + Sync {
    /// The prompts of `member`'s conversation, oldest first.
    fn typed(&self, member: &str) -> Result<Vec<Prompted>, Refusal>;

    /// The prompt in which a person typed `code` to the member `asking`, at `since` or later.
    fn types(&self, asking: &Asking, code: &EntryCode, since: Timestamp) -> Result<String, DoorError> {
        let typed = self.typed(asking.member.as_str())?;
        let mut shown = typed
            .iter()
            .filter(|prompt| prompt.person && Timestamp::try_from(prompt.at).is_ok_and(|at| at >= since))
            .filter(|prompt| code.stands_in(&prompt.words));
        let pasted = shown.clone().next().is_some();
        let prompt = shown.find(|prompt| code.stands_in(&prompt.own()));
        prompt.map(|prompt| prompt.uuid.clone()).ok_or_else(|| {
            let why = if pasted { DoorError::Pasted } else { DoorError::Untyped };
            why(code.clone())
        })
    }
}

/// A browser that asks to be let in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Knock {
    /// The device it runs on, as the network names it.
    pub device: BrowserLabel,
    /// What the browser calls itself.
    pub browser: BrowserLabel,
}

/// What a browser that knocked is given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Knocked {
    /// What the browser shows and the owner types.
    pub code: EntryCode,
    /// What the browser alone holds, and enters with.
    pub pass: Pass,
    /// Until when the code can be typed.
    pub until: At,
}

/// Where a browser that knocked stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case", deny_unknown_fields)]
pub enum Entered {
    /// Nobody let it in yet.
    Waits {
        /// Until when its code can be typed.
        until: At,
    },
    /// It is let in.
    In {
        /// The name it was given.
        name: BrowserLabel,
        /// What it looks with.
        look: Pass,
        /// What it presses with.
        press: Pass,
    },
    /// Its code has run out, it was taken out, or it has looked already.
    Gone,
}

/// What a manager lets a browser in with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LetIn {
    /// The code the owner typed.
    pub code: EntryCode,
    /// The name the browser gets.
    pub name: BrowserLabel,
}

/// A browser that is let in, as a manager reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserIn {
    /// Its name.
    pub name: BrowserLabel,
    /// What it said of itself: a claim, which nobody checked.
    pub knock: Knock,
    /// When it asked for its code.
    pub knocked: At,
    /// Since when it is let in.
    pub since: At,
    /// When it was last used, to the day.
    pub used: At,
}

/// A browser that is let in. When it was let in tells it apart from an earlier one of its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Browser {
    /// Its name.
    pub name: BrowserLabel,
    /// Since when it is let in.
    pub since: At,
}

impl From<&BrowserIn> for Browser {
    fn from(inside: &BrowserIn) -> Browser {
        Browser {
            name: inside.name.clone(),
            since: inside.since,
        }
    }
}

/// A browser that waits for its code, as a manager reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserOut {
    /// What it said of itself: a claim, which nobody checked.
    pub knock: Knock,
    /// When it asked for its code.
    pub since: At,
}

/// The browsers at the door.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtTheDoor {
    /// Those let in.
    pub inside: Vec<BrowserIn>,
    /// Those that wait, without their codes: a code counts only from the owner.
    pub waiting: Vec<BrowserOut>,
}

/// A browser asks for a code.
pub struct KnockRoute;

impl Route for KnockRoute {
    const NAME: &'static str = "door.knock";
    type Ask = Knock;
    type Answer = Knocked;
}

/// A browser asks, with the pass of its knock, whether it is let in.
pub struct EnterRoute;

impl Route for EnterRoute {
    const NAME: &'static str = "door.enter";
    type Ask = Pass;
    type Answer = Entered;
    const WRITES: bool = false;
}

/// A look at the owner's page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// The pass the browser looks with.
    pub pass: Pass,
    /// Whether the owner does something, as loading the page. A page that stands open asks by itself, which keeps no
    /// browser let in.
    pub uses: bool,
}

/// Whether a pass lets its browser look: the browser's name, or none.
pub struct LookRoute;

impl Route for LookRoute {
    const NAME: &'static str = "door.look";
    type Ask = Look;
    type Answer = Option<BrowserLabel>;
}

/// A manager lets a browser in, on the code the owner typed.
pub struct LetInRoute;

impl Route for LetInRoute {
    const NAME: &'static str = "door.let_in";
    type Ask = LetIn;
    type Answer = BrowserIn;
}

/// A manager takes a browser out.
pub struct PutOutRoute;

impl Route for PutOutRoute {
    const NAME: &'static str = "door.put_out";
    type Ask = BrowserLabel;
    type Answer = BrowserIn;
}

/// A manager reads who is let in and who waits.
pub struct DoorListRoute;

impl Route for DoorListRoute {
    const NAME: &'static str = "door.list";
    type Ask = ();
    type Answer = AtTheDoor;
    const WRITES: bool = false;
}

/// Why the door stays as it is.
#[derive(Debug, Error)]
pub enum DoorError {
    /// The caller is no manager.
    #[error("the door of the owner's page is a manager's")]
    NotManager,
    /// No browser shows that code now.
    #[error("no browser waits with the code {0}: a code lasts ten minutes and lets in one browser")]
    NoCode(EntryCode),
    /// The owner did not type it to this manager.
    #[error("nobody typed {0} into your session since that browser asked: a code counts only as the owner types it")]
    Untyped(EntryCode),
    /// It stands in what the owner sent this manager, but pasted.
    #[error("{0} was pasted into your session: a code counts only as the owner types it, so ask them to type it")]
    Pasted(EntryCode),
    /// Another browser has the name.
    #[error("another browser is let in as {0}")]
    Taken(BrowserLabel),
    /// No browser has the name.
    #[error("no browser is let in as {0}")]
    NoBrowser(BrowserLabel),
    /// The file of the browsers does not read, so nobody passes.
    #[error("{0}")]
    Unread(String),
    /// The file can't be written, or the system gives no random bytes.
    #[error("{place}: {source}")]
    Io {
        /// What was read or written.
        place: PathBuf,
        /// Why it failed.
        source: io::Error,
    },
    /// What the caller or the conversation is does not read.
    #[error(transparent)]
    Refused(#[from] Refusal),
}

impl DoorError {
    /// The system gave no random bytes.
    fn undrawn(source: io::Error) -> DoorError {
        DoorError::Io {
            place: pass::RANDOM.into(),
            source,
        }
    }
}

impl From<DoorError> for Refusal {
    fn from(error: DoorError) -> Refusal {
        match error {
            DoorError::Refused(refusal) => refusal,
            other => Refusal::new(other.to_string()),
        }
    }
}

/// A browser that is let in, as the file keeps it: the digests of its passes, never a pass.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Inside {
    #[serde(flatten)]
    browser: BrowserIn,
    look: PassDigest,
    press: PassDigest,
    /// How the pass of its knock gives it the other two; none once it has looked.
    entry: Option<Entry>,
    /// The prompt the owner typed its code in.
    prompt: String,
}

impl Inside {
    /// Whether it is still in at `now`: it looked in time after it was let in, and was used lately enough.
    fn lives(&self, now: Timestamp) -> bool {
        let entered = self.entry.as_ref().is_none_or(|entry| now < entry.until.into());
        entered && now.duration_since(self.browser.used.into()) < UNUSED
    }
}

/// What turns the pass of a knock into the other two, and until when.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    pass: PassDigest,
    salt: Salt,
    until: At,
}

/// The file of the browsers.
#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    v: u8,
    browsers: Vec<Inside>,
}

/// A browser that waits for its code. It stands in memory alone.
struct Outside {
    code: EntryCode,
    entry: Entry,
    look: PassDigest,
    press: PassDigest,
    knock: Knock,
    since: Timestamp,
}

impl Outside {
    fn until(&self) -> Timestamp {
        self.entry.until.into()
    }
}

/// Who is let in, and who waits.
#[derive(Default)]
struct Guests {
    inside: Vec<Inside>,
    waiting: Vec<Outside>,
}

/// The door, kept by the daemon alone.
pub struct Door {
    file: PathBuf,
    /// The browsers, or why their file does not read: the daemon serves everything else meanwhile.
    guests: Result<Mutex<Guests>, String>,
    staff: Arc<dyn Staff>,
    chats: Arc<dyn Chats>,
    clock: Arc<dyn Clock + Send + Sync>,
}

impl Door {
    /// The name of its file.
    pub const FILE: &'static str = "browsers.json";

    /// The door whose browsers `file` keeps; its folder must stand.
    pub fn open(
        file: PathBuf,
        staff: Arc<dyn Staff>,
        chats: Arc<dyn Chats>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Door {
        let guests = Door::read(&file).map(|inside| {
            Mutex::new(Guests {
                inside,
                waiting: Vec::new(),
            })
        });
        if let Err(why) = &guests {
            tracing::error!(%why, "co daemon: no browser is let onto the owner's page");
        }
        Door {
            file,
            guests,
            staff,
            chats,
            clock,
        }
    }

    fn read(file: &Path) -> Result<Vec<Inside>, String> {
        let unread = |why: &dyn fmt::Display| format!("{}: {why}", file.display());
        let bytes = match fs::read(file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            read => read.map_err(|e| unread(&e))?,
        };
        let kept: Kept = serde_json::from_slice(&bytes).map_err(|e| unread(&e))?;
        match kept.v {
            VERSION => Ok(kept.browsers),
            other => Err(unread(&format!("version {other}, and this co reads {VERSION}"))),
        }
    }

    fn guests(&self) -> Result<MutexGuard<'_, Guests>, DoorError> {
        match &self.guests {
            Ok(guests) => Ok(guests.lock().unwrap_or_else(PoisonError::into_inner)),
            Err(why) => Err(DoorError::Unread(why.clone())),
        }
    }

    /// Puts `inside` in the file, then in `guests`: a change that is not written lets nobody in or out.
    fn keep(&self, guests: &mut Guests, inside: Vec<Inside>) -> Result<(), DoorError> {
        let io = |source| DoorError::Io {
            place: self.file.clone(),
            source,
        };
        let kept = Kept {
            v: VERSION,
            browsers: inside,
        };
        let bytes = serde_json::to_vec(&kept).map_err(|e| io(e.into()))?;
        self.file.replace_with(&bytes).map_err(io)?;
        guests.inside = kept.browsers;
        Ok(())
    }

    /// A code and a pass for the browser that knocks.
    pub fn knock(&self, knock: Knock) -> Result<Knocked, DoorError> {
        let pass = Pass::draw().map_err(DoorError::undrawn)?;
        let salt = Salt::draw().map_err(DoorError::undrawn)?;
        let code = EntryCode::draw().map_err(DoorError::undrawn)?;
        let since = self.clock.now();
        let mut guests = self.guests()?;
        guests.waiting.retain(|waiting| since < waiting.until());
        let over = (guests.waiting.len() + 1).saturating_sub(WAITING);
        guests.waiting.drain(..over);
        let until = At::from(since + CODE_LASTS);
        guests.waiting.push(Outside {
            code: code.clone(),
            look: pass.to_look(&salt).digest(),
            press: pass.to_press(&salt).digest(),
            entry: Entry {
                pass: pass.digest(),
                salt,
                until,
            },
            knock,
            since,
        });
        Ok(Knocked { code, pass, until })
    }

    /// Where the browser that knocked with `pass` stands. Once it is let in, each ask gives the same passes, so an
    /// answer that got lost is asked for again, until its first look: from then on that pass is worth nothing.
    pub fn enter(&self, pass: &Pass) -> Result<Entered, DoorError> {
        let now = self.clock.now();
        let mine = pass.digest();
        let opens = |entry: &Entry| entry.pass == mine && now < entry.until.into();
        let guests = self.guests()?;
        for inside in &guests.inside {
            if let Some(entry) = inside.entry.as_ref().filter(|entry| opens(entry)) {
                return Ok(Entered::In {
                    name: inside.browser.name.clone(),
                    look: pass.to_look(&entry.salt),
                    press: pass.to_press(&entry.salt),
                });
            }
        }
        let waiting = guests.waiting.iter().find(|waiting| opens(&waiting.entry));
        Ok(waiting.map_or(Entered::Gone, |waiting| Entered::Waits {
            until: waiting.entry.until,
        }))
    }

    /// The name of the browser that looks with `pass`; none for a pass no browser holds.
    pub fn look(&self, Look { pass, uses }: &Look) -> Result<Option<BrowserLabel>, DoorError> {
        let mine = pass.digest();
        let browser = self.known(*uses, |inside| inside.look == mine)?;
        Ok(browser.map(|browser| browser.name))
    }

    /// The browser that presses with `pass`; none for a pass no browser holds. A press is a use.
    pub fn press(&self, pass: &Pass) -> Result<Option<Browser>, DoorError> {
        let mine = pass.digest();
        self.known(true, |inside| inside.press == mine)
    }

    /// Whether `browser` is still let in.
    pub fn holds(&self, browser: &Browser) -> Result<bool, DoorError> {
        let now = self.clock.now();
        let guests = self.guests()?;
        let mut inside = guests.inside.iter().filter(|inside| inside.lives(now));
        Ok(inside.any(|inside| Browser::from(&inside.browser) == *browser))
    }

    /// The browser let in that `is` picks, once it showed a pass of its own.
    fn known(&self, uses: bool, is: impl Fn(&Inside) -> bool) -> Result<Option<Browser>, DoorError> {
        let now = self.clock.now();
        let mut guests = self.guests()?;
        let Some(at) = guests.inside.iter().position(is) else {
            return Ok(None);
        };
        let mut found = guests.inside[at].clone();
        if !found.lives(now) {
            return Ok(None);
        }
        let browser = Browser::from(&found.browser);
        let first = found.entry.take().is_some();
        let again = uses && now.duration_since(found.browser.used.into()) >= USED_EVERY;
        if again {
            found.browser.used = now.into();
        }
        if first || again {
            let mut inside = guests.inside.clone();
            inside[at] = found;
            self.keep(&mut guests, inside)?;
        }
        Ok(Some(browser))
    }

    /// The browser that shows `code`, let in under `name`: the owner typed the code into the conversation of the manager
    /// `asking` after the browser knocked.
    pub fn let_in(&self, asking: &Asking, LetIn { code, name }: LetIn) -> Result<BrowserIn, DoorError> {
        asking.manages(&*self.staff)?;
        let prompt = self.chats.types(asking, &code, self.shown(&code)?)?;

        let now = self.clock.now();
        let mut guests = self.guests()?;
        let mut inside: Vec<Inside> = guests
            .inside
            .iter()
            .filter(|inside| inside.lives(now))
            .cloned()
            .collect();
        if inside.iter().any(|inside| inside.browser.name == name) {
            return Err(DoorError::Taken(name));
        }
        let at = guests
            .waiting
            .iter()
            .position(|waiting| waiting.code == code && now < waiting.until())
            .ok_or(DoorError::NoCode(code))?;
        let waiting = &guests.waiting[at];
        let browser = BrowserIn {
            name,
            knock: waiting.knock.clone(),
            knocked: waiting.since.into(),
            since: now.into(),
            used: now.into(),
        };
        inside.push(Inside {
            browser: browser.clone(),
            look: waiting.look.clone(),
            press: waiting.press.clone(),
            entry: Some(Entry {
                until: (now + CODE_LASTS).into(),
                ..waiting.entry.clone()
            }),
            prompt,
        });
        self.keep(&mut guests, inside)?;
        guests.waiting.remove(at);
        Ok(browser)
    }

    /// When the browser that shows `code` knocked.
    fn shown(&self, code: &EntryCode) -> Result<Timestamp, DoorError> {
        let now = self.clock.now();
        let guests = self.guests()?;
        let mut waiting = guests.waiting.iter().filter(|waiting| now < waiting.until());
        let waiting = waiting.find(|waiting| waiting.code == *code);
        waiting
            .map(|waiting| waiting.since)
            .ok_or_else(|| DoorError::NoCode(code.clone()))
    }

    /// Takes the browser `name` out: neither of its passes opens anything from here on.
    pub fn put_out(&self, asking: &Asking, name: &BrowserLabel) -> Result<BrowserIn, DoorError> {
        asking.manages(&*self.staff)?;
        let mut guests = self.guests()?;
        let (out, inside): (Vec<Inside>, Vec<Inside>) = guests
            .inside
            .iter()
            .cloned()
            .partition(|inside| inside.browser.name == *name);
        let gone = out
            .into_iter()
            .next()
            .ok_or_else(|| DoorError::NoBrowser(name.clone()))?;
        self.keep(&mut guests, inside)?;
        Ok(gone.browser)
    }

    /// Who is let in and who waits, for a manager.
    pub fn list(&self, asking: &Asking) -> Result<AtTheDoor, DoorError> {
        asking.manages(&*self.staff)?;
        let now = self.clock.now();
        let guests = self.guests()?;
        let inside = guests.inside.iter().filter(|inside| inside.lives(now));
        let waiting = guests.waiting.iter().filter(|waiting| now < waiting.until());
        Ok(AtTheDoor {
            inside: inside.map(|inside| inside.browser.clone()).collect(),
            waiting: waiting
                .map(|waiting| BrowserOut {
                    knock: waiting.knock.clone(),
                    since: waiting.since.into(),
                })
                .collect(),
        })
    }
}

impl Asking {
    /// Refuses whoever is no manager.
    fn manages(&self, staff: &dyn Staff) -> Result<(), DoorError> {
        match staff.reach()?.directory.is_manager(self.member.as_str()) {
            true => Ok(()),
            false => Err(DoorError::NotManager),
        }
    }
}

/// The door as a browser meets it, through the page's server: these routes answer any peer of the socket, since each
/// gives something for a pass alone, or a code that opens nothing until the owner types it.
pub struct Knocks(pub Arc<Door>);

impl Serves for Knocks {
    type Route = KnockRoute;
    type Error = DoorError;

    fn serve(&self, ask: Knock) -> Result<Knocked, DoorError> {
        self.0.knock(ask)
    }
}

/// [`Door::enter`], for any peer of the socket.
pub struct Enters(pub Arc<Door>);

impl Serves for Enters {
    type Route = EnterRoute;
    type Error = DoorError;

    fn serve(&self, ask: Pass) -> Result<Entered, DoorError> {
        self.0.enter(&ask)
    }
}

/// [`Door::look`], for any peer of the socket.
pub struct DoorLooks(pub Arc<Door>);

impl Serves for DoorLooks {
    type Route = LookRoute;
    type Error = DoorError;

    fn serve(&self, ask: Look) -> Result<Option<BrowserLabel>, DoorError> {
        self.0.look(&ask)
    }
}

impl Answer<LetInRoute> for Arc<Door> {
    fn answer(&self, asking: &Asking, ask: LetIn) -> Result<BrowserIn, Refusal> {
        Ok(self.let_in(asking, ask)?)
    }
}

impl Answer<PutOutRoute> for Arc<Door> {
    fn answer(&self, asking: &Asking, ask: BrowserLabel) -> Result<BrowserIn, Refusal> {
        Ok(self.put_out(asking, &ask)?)
    }
}

impl Answer<DoorListRoute> for Arc<Door> {
    fn answer(&self, asking: &Asking, (): ()) -> Result<AtTheDoor, Refusal> {
        Ok(self.list(asking)?)
    }
}

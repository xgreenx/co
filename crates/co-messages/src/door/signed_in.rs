//! Who is signed in at the owner's page: the owner's list of proofs, and the browsers that showed enough of them.
//!
//! A proof is an account at a provider, or a passkey. It joins the list on a code that the owner types to a manager, and
//! no other way. A browser signs in by showing proofs of the list, of as many kinds as the settings ask for.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{fmt, fs, io};

use co_core::{At, Clock, Identity, Line, ProviderId, Refusal, Replace as _, SignIn};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::answer::Asking;
use crate::door::{
    Browser, Chats, DoorError, Encoded, EntryCode, Knock, Made, Pass, PassDigest, Passkey, PasskeyError, Passkeys,
    Purpose, Signed, Vouched,
};
use crate::members::Staff;

/// How long the page for new proofs stays open, how long the code it shows can be typed, and how long the browser then
/// has to come in.
const JOINING: SignedDuration = SignedDuration::from_mins(10);
/// How long a browser that showed too few proofs has to show another.
const HALFWAY: SignedDuration = SignedDuration::from_mins(10);
/// How long a browser stays signed in without being used.
const UNUSED: SignedDuration = SignedDuration::from_hours(24);
/// How long it stays signed in at most.
const LONGEST: SignedDuration = SignedDuration::from_hours(7 * 24);
/// How long after its last use a browser is still a known one.
const KNOWN: SignedDuration = SignedDuration::from_hours(30 * 24);
/// How far apart two uses are written down.
const USED_EVERY: SignedDuration = SignedDuration::from_hours(1);
/// How many browsers wait at once for a code to be typed, each on a device of its own, or for another proof; one more
/// pushes the oldest out.
const WAITING: usize = 5;
/// The version of the file.
const VERSION: u8 = 1;

/// Something by which the owner proves who they are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proof {
    /// An account at a provider.
    Account(Identity),
    /// A passkey.
    Passkey(Passkey),
}

/// What kind a proof is of: two of one kind count as one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofKind {
    /// An account at this provider.
    Account(ProviderId),
    /// A passkey.
    Passkey,
}

/// A proof on the owner's list, as a manager reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listed {
    /// Its number on the list, which no later one gets.
    pub n: u32,
    /// Its kind.
    pub kind: ProofKind,
    /// Since when it is on the list.
    pub since: At,
}

impl fmt::Display for ProofKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProofKind::Account(provider) => write!(f, "the account at {}", provider.as_str()),
            ProofKind::Passkey => f.write_str("a passkey"),
        }
    }
}

impl fmt::Display for Listed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.kind, self.n)
    }
}

/// A proof that is not on the list yet, as the owner reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brought {
    /// Its kind.
    pub kind: ProofKind,
    /// What its provider calls the account, for the owner to know it by. It is kept in no file.
    pub called: Option<Line>,
}

/// A proof that is to join the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewProof {
    /// An account, as its provider vouched for it to this program.
    Account(Vouched),
    /// A passkey the browser has just made.
    Passkey(Made),
}

/// A proof that a browser shows to sign in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proven {
    /// An account, as its provider named it to this program.
    Account(Identity),
    /// What a passkey signed.
    Passkey(Signed),
}

/// What a browser holds from earlier.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Holds {
    /// The pass of a sign-in that still lacks a proof.
    pub halfway: Option<Pass>,
    /// The pass that tells a browser which signed in before.
    pub known: Option<Pass>,
}

/// What a browser is given as it signs in. Each sign-in draws them anew and ends the ones before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Let {
    /// What it looks with.
    pub look: Pass,
    /// What it presses with.
    pub press: Pass,
    /// What tells it at its next sign-in.
    pub known: Pass,
}

/// Where a browser stands that showed a proof of the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case", deny_unknown_fields)]
pub enum Stood {
    /// It has to show another kind.
    OneMore {
        /// What it shows with the next proof.
        halfway: Pass,
        /// The kinds it showed.
        shown: BTreeSet<ProofKind>,
        /// Until when another counts beside them.
        until: At,
    },
    /// It is signed in.
    In {
        /// What it was given.
        passes: Let,
        /// The kinds it showed.
        shown: BTreeSet<ProofKind>,
    },
}

/// What a browser is given that brought a new proof.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Joined {
    /// The code for exactly the proofs in `brought`, for the owner to type.
    pub code: EntryCode,
    /// What the browser alone holds, to add another proof and to come in with.
    pub pass: Pass,
    /// The proofs it brought.
    pub brought: Vec<Brought>,
    /// Until when the code can be typed.
    pub until: At,
}

/// Where a browser stands that brought new proofs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case", deny_unknown_fields)]
pub enum Joins {
    /// Nobody typed its code yet.
    Waits {
        /// Until when it can be typed.
        until: At,
    },
    /// Its proofs are on the list, and it is signed in.
    In {
        /// What it was given.
        passes: Let,
    },
    /// Its code has run out, another took its place, or it came in already.
    Gone,
}

/// What joined the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enrolled {
    /// The proofs that are new on the list, each with what its account is called.
    pub added: Vec<(Listed, Option<Line>)>,
    /// The browser that brought them.
    pub knock: Knock,
}

/// A page that answers nobody on the internet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Closed {
    /// Since when.
    pub since: At,
    /// What the owner types to a manager to open it again.
    pub code: EntryCode,
}

/// A browser that signed in before, as a manager reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserHere {
    /// It, by its name and since when.
    pub browser: Browser,
    /// What it said of itself: a claim, which nobody checked.
    pub knock: Knock,
    /// The kinds it showed.
    pub showed: BTreeSet<ProofKind>,
    /// When it was last used, to the hour.
    pub used: At,
    /// Whether it is signed in now, and not only known.
    pub is_in: bool,
}

/// The owner's list and the browsers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedIn {
    /// The proofs.
    pub proofs: Vec<Listed>,
    /// The browsers.
    pub browsers: Vec<BrowserHere>,
    /// How the page is closed to the internet; none while it is not.
    pub closed: Option<Closed>,
}

impl From<SignInError> for Refusal {
    fn from(error: SignInError) -> Refusal {
        match error {
            SignInError::Door(error) => error.into(),
            other => Refusal::new(other.to_string()),
        }
    }
}

/// Why nobody signs in, joins or opens.
#[derive(Debug, Error)]
pub enum SignInError {
    /// The caller, or what the owner typed, does not do.
    #[error(transparent)]
    Door(#[from] DoorError),
    /// The passkey does not count.
    #[error(transparent)]
    Passkey(#[from] PasskeyError),
    /// The proof is not the owner's.
    #[error("that is on no list here")]
    Unlisted,
    /// The list has a passkey of the same number, which its browser chose.
    #[error("the passkey {0} on the list has the same number: take that one off first")]
    Listed(u32),
    /// Nobody opened the page for new proofs.
    #[error("new proofs are taken only for ten minutes after a manager opened the page for them")]
    NotJoining,
    /// The page is not closed.
    #[error("the page is not closed to the internet")]
    NotClosed,
    /// The list has no such number.
    #[error("no proof has the number {0}")]
    NoProof(u32),
}

/// A proof, as the file keeps it.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    n: u32,
    proof: Proof,
    since: At,
    /// The prompt the owner typed its code in.
    prompt: String,
}

/// A browser that signed in, as the file keeps it: the digests of its passes, never a pass.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Known {
    browser: Browser,
    knock: Knock,
    look: PassDigest,
    press: PassDigest,
    known: PassDigest,
    /// The numbers of the proofs it showed: once one is off the list, so is the browser.
    showed: BTreeSet<u32>,
    used: At,
}

impl Known {
    /// Whether it is signed in at `now`.
    fn is_in(&self, now: Timestamp) -> bool {
        now.duration_since(self.used.into()) < UNUSED && now.duration_since(self.browser.since.into()) < LONGEST
    }

    /// Whether it is still a known one at `now`.
    fn is_known(&self, now: Timestamp) -> bool {
        now.duration_since(self.used.into()) < KNOWN
    }
}

/// The file.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct File {
    v: u8,
    /// The number the next proof gets.
    next: u32,
    proofs: Vec<Kept>,
    browsers: Vec<Known>,
    closed: Option<Closed>,
}

/// A browser that brought new proofs. It stands in memory alone.
struct Joining {
    pass: PassDigest,
    code: EntryCode,
    knock: Knock,
    /// Its proofs, each with what its account is called.
    proofs: Vec<(Proof, Option<Line>)>,
    since: Timestamp,
    until: Timestamp,
    /// The numbers its proofs got on the list, once the owner typed the code.
    typed: Option<BTreeSet<u32>>,
}

/// A browser that showed too few proofs. It stands in memory alone.
struct Halfway {
    pass: PassDigest,
    showed: BTreeSet<u32>,
    until: Timestamp,
}

/// All that is known of the browsers.
struct State {
    file: File,
    /// Until when the page for new proofs is open.
    joins_until: Option<Timestamp>,
    joining: Vec<Joining>,
    halfway: Vec<Halfway>,
}

/// The sign-ins at the owner's page, kept by the daemon alone.
pub struct SignIns {
    path: PathBuf,
    /// The state, or why the file does not read: then nobody is signed in, and nothing answers the internet.
    state: Result<Mutex<State>, String>,
    asks: SignIn,
    passkeys: Passkeys,
    company: Company,
}

/// Whom the sign-ins ask: who a manager is, what the owner typed, and what time it is.
pub struct Company {
    /// The members.
    pub staff: Arc<dyn Staff>,
    /// Their conversations.
    pub chats: Arc<dyn Chats>,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Proof {
    /// Its kind.
    pub fn kind(&self) -> ProofKind {
        match self {
            Proof::Account(identity) => ProofKind::Account(identity.provider.clone()),
            Proof::Passkey(_) => ProofKind::Passkey,
        }
    }
}

impl From<&Kept> for Listed {
    fn from(kept: &Kept) -> Listed {
        Listed {
            n: kept.n,
            kind: kept.proof.kind(),
            since: kept.since,
        }
    }
}

impl From<&(Proof, Option<Line>)> for Brought {
    fn from((proof, called): &(Proof, Option<Line>)) -> Brought {
        Brought {
            kind: proof.kind(),
            called: called.clone(),
        }
    }
}

impl State {
    fn takes_new(&self, now: Timestamp) -> Result<(), SignInError> {
        match self.joins_until {
            Some(until) if now < until => Ok(()),
            _ => Err(SignInError::NotJoining),
        }
    }

    /// Forgets every browser that is on its way in, one whose code was typed too.
    fn lets_nobody_in(&mut self) {
        self.halfway.clear();
        self.joining.clear();
        self.joins_until = None;
    }
}

impl File {
    fn read(path: &Path) -> Result<File, String> {
        let unread = |why: &dyn std::fmt::Display| format!("{}: {why}", path.display());
        let bytes = match fs::read(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(File {
                    v: VERSION,
                    next: 1,
                    proofs: Vec::new(),
                    browsers: Vec::new(),
                    closed: None,
                });
            }
            read => read.map_err(|e| unread(&e))?,
        };
        let file: File = serde_json::from_slice(&bytes).map_err(|e| unread(&e))?;
        match file.v {
            VERSION => Ok(file),
            other => Err(unread(&format!("version {other}, and this co reads {VERSION}"))),
        }
    }

    fn kinds(&self, showed: &BTreeSet<u32>) -> BTreeSet<ProofKind> {
        let proofs = self.proofs.iter().filter(|kept| showed.contains(&kept.n));
        proofs.map(|kept| kept.proof.kind()).collect()
    }
}

impl SignIns {
    /// The name of its file.
    pub const FILE: &'static str = "signed-in.json";

    /// The sign-ins that `path` keeps, by the numbers in `asks`; its folder must stand.
    pub fn open(path: PathBuf, asks: SignIn, passkeys: Passkeys, company: Company) -> SignIns {
        let state = File::read(&path).map(|file| {
            Mutex::new(State {
                file,
                joins_until: None,
                joining: Vec::new(),
                halfway: Vec::new(),
            })
        });
        if let Err(why) = &state {
            tracing::error!(%why, "co daemon: nobody signs in at the owner's page");
        }
        SignIns {
            path,
            state,
            asks,
            passkeys,
            company,
        }
    }

    fn state(&self) -> Result<MutexGuard<'_, State>, SignInError> {
        match &self.state {
            Ok(state) => Ok(state.lock().unwrap_or_else(PoisonError::into_inner)),
            Err(why) => Err(DoorError::Unread(why.clone()).into()),
        }
    }

    /// Writes `file`, then puts it in `state`: a change that is not written changes nothing.
    fn keep(&self, state: &mut State, file: File) -> Result<(), SignInError> {
        let io = |source| DoorError::Io {
            place: self.path.clone(),
            source,
        };
        let bytes = serde_json::to_vec(&file).map_err(|e| io(e.into()))?;
        self.path.replace_with(&bytes).map_err(io)?;
        state.file = file;
        Ok(())
    }

    /// Whether new proofs are taken now.
    pub fn takes_new(&self) -> Result<(), SignInError> {
        self.state()?.takes_new(self.company.clock.now())
    }

    /// What a passkey signs for `purpose`; none for a new one while new proofs are not taken.
    pub fn challenge(&self, purpose: &Purpose) -> Result<Encoded, SignInError> {
        if *purpose == Purpose::Join {
            self.takes_new()?;
        }
        Ok(self.passkeys.challenge(purpose).map_err(DoorError::undrawn)?)
    }

    /// Opens the page for new proofs, for a manager. What earlier browsers brought to it is gone.
    pub fn take_new(&self, asking: &Asking) -> Result<At, SignInError> {
        asking.manages(&*self.company.staff)?;
        let until = self.company.clock.now() + JOINING;
        let mut state = self.state()?;
        state.joining.clear();
        state.joins_until = Some(until);
        Ok(until.into())
    }

    /// Takes a new proof from the browser of `knock`, beside those it brought with `pass`. The code stands for exactly
    /// the proofs in the answer: one more gives a new code, and the old one is worth nothing. It takes the place of what
    /// another browser brought from the same device, so that no device fills the places of the others.
    pub fn join(&self, knock: Knock, pass: Option<&Pass>, new: NewProof) -> Result<Joined, SignInError> {
        let now = self.company.clock.now();
        let mut state = self.state()?;
        state.takes_new(now)?;
        let new = match new {
            NewProof::Account(Vouched { account, called }) => (Proof::Account(account), called),
            NewProof::Passkey(made) => {
                let passkey = self.passkeys.join(made)?;
                let mut kept = state.file.proofs.iter();
                let same = |kept: &&Kept| matches!(&kept.proof, Proof::Passkey(own) if own.number == passkey.number);
                if let Some(kept) = kept.find(same) {
                    return Err(SignInError::Listed(kept.n));
                }
                (Proof::Passkey(passkey), None)
            }
        };
        let own = Pass::draw().map_err(DoorError::undrawn)?;
        let code = EntryCode::draw().map_err(DoorError::undrawn)?;

        let earlier = pass.map(Pass::digest);
        let before = state
            .joining
            .extract_if(.., |joining| {
                joining.typed.is_none() && Some(&joining.pass) == earlier.as_ref()
            })
            .next();
        let mut proofs = before.map(|joining| joining.proofs).unwrap_or_default();
        proofs.retain(|(proof, _)| proof.kind() != new.0.kind());
        proofs.push(new);
        let until = now + JOINING;
        let joined = Joined {
            code: code.clone(),
            brought: proofs.iter().map(Brought::from).collect(),
            until: until.into(),
            pass: own,
        };
        let elsewhere = |joining: &Joining| joining.knock.device != knock.device;
        state
            .joining
            .retain(|joining| now < joining.until && elsewhere(joining));
        let over = (state.joining.len() + 1).saturating_sub(WAITING);
        state.joining.drain(..over);
        state.joining.push(Joining {
            pass: joined.pass.digest(),
            code,
            knock,
            proofs,
            since: now,
            until,
            typed: None,
        });
        Ok(joined)
    }

    /// Puts the proofs behind `code` on the list: the owner typed it into the conversation of the manager `asking` after
    /// the browser showed it. The page for new proofs is closed with that.
    pub fn enroll(&self, asking: &Asking, code: &EntryCode) -> Result<Enrolled, SignInError> {
        asking.manages(&*self.company.staff)?;
        let now = self.company.clock.now();
        let shows = |joining: &Joining| joining.typed.is_none() && joining.code == *code && now < joining.until;
        let missing = || DoorError::NoCode(code.clone());
        let since = {
            let state = self.state()?;
            let joining = state.joining.iter().find(|joining| shows(joining));
            joining.map(|joining| joining.since).ok_or_else(missing)?
        };
        let prompt = self.company.chats.types(asking, code, since)?;

        let mut state = self.state()?;
        let at = state.joining.iter().position(shows).ok_or_else(missing)?;
        let mut file = state.file.clone();
        let mut numbers = BTreeSet::new();
        let mut added = Vec::new();
        for (proof, called) in &state.joining[at].proofs {
            if let Some(kept) = file.proofs.iter().find(|kept| kept.proof == *proof) {
                numbers.insert(kept.n);
                continue;
            }
            let kept = Kept {
                n: file.next,
                proof: proof.clone(),
                since: now.into(),
                prompt: prompt.clone(),
            };
            file.next += 1;
            numbers.insert(kept.n);
            added.push((Listed::from(&kept), called.clone()));
            file.proofs.push(kept);
        }
        self.keep(&mut state, file)?;
        let mut joining = state.joining.swap_remove(at);
        joining.typed = Some(numbers);
        joining.until = now + JOINING;
        let knock = joining.knock.clone();
        state.joining = vec![joining];
        state.joins_until = None;
        Ok(Enrolled { added, knock })
    }

    /// Where the browser stands that brought new proofs and holds `pass`. Once its code was typed it is signed in, by the
    /// first ask alone; one that lost the answer signs in with what it brought.
    pub fn joins(&self, pass: &Pass) -> Result<Joins, SignInError> {
        let now = self.company.clock.now();
        let mine = pass.digest();
        let mut state = self.state()?;
        let is = |joining: &Joining| joining.pass == mine && now < joining.until;
        let Some(at) = state.joining.iter().position(is) else {
            return Ok(Joins::Gone);
        };
        let Some(showed) = state.joining[at].typed.clone() else {
            let until = state.joining[at].until.into();
            return Ok(Joins::Waits { until });
        };
        let Joining { knock, .. } = state.joining.swap_remove(at);
        let file = state.file.clone();
        let passes = self.admit(&mut state, file, knock, showed)?;
        Ok(Joins::In { passes })
    }

    /// Signs the browser of `knock` in, once it showed proofs of as many kinds as the settings ask for. A proof that is
    /// on no list leaves no trace.
    pub fn sign_in(&self, knock: Knock, holds: &Holds, shown: Proven) -> Result<Stood, SignInError> {
        let now = self.company.clock.now();
        let mut state = self.state()?;
        let shows = |kept: &&Kept| match (&kept.proof, &shown) {
            (Proof::Account(own), Proven::Account(account)) => own == account,
            (Proof::Passkey(own), Proven::Passkey(signed)) => own.number == signed.number,
            _ => false,
        };
        let kept = state.file.proofs.iter().find(shows).ok_or(SignInError::Unlisted)?;
        if let (Proof::Passkey(own), Proven::Passkey(signed)) = (&kept.proof, &shown) {
            self.passkeys.show(signed, own, &Purpose::SignIn)?;
        }
        let mut showed = BTreeSet::from([kept.n]);

        let earlier = holds.halfway.as_ref().map(Pass::digest);
        state.halfway.retain(|halfway| now < halfway.until);
        let halfway = state
            .halfway
            .extract_if(.., |halfway| Some(&halfway.pass) == earlier.as_ref())
            .next();
        showed.extend(halfway.into_iter().flat_map(|halfway| halfway.showed));

        let known = holds.known.as_ref().map(Pass::digest);
        let is_known = |browser: &Known| Some(&browser.known) == known.as_ref() && browser.is_known(now);
        let at = state.file.browsers.iter().position(is_known);
        let asked = if at.is_some() { self.asks.known } else { self.asks.new };
        let shown = state.file.kinds(&showed);
        if shown.len() < asked {
            let halfway = Pass::draw().map_err(DoorError::undrawn)?;
            let until = now + HALFWAY;
            let over = (state.halfway.len() + 1).saturating_sub(WAITING);
            state.halfway.drain(..over);
            state.halfway.push(Halfway {
                pass: halfway.digest(),
                showed,
                until,
            });
            let until = until.into();
            return Ok(Stood::OneMore { halfway, shown, until });
        }
        let mut file = state.file.clone();
        if let Some(at) = at {
            file.browsers.swap_remove(at);
        }
        let passes = self.admit(&mut state, file, knock, showed)?;
        Ok(Stood::In { passes, shown })
    }

    /// Lets the browser of `knock` in, beside those of `file` that are still known.
    fn admit(
        &self,
        state: &mut State,
        mut file: File,
        knock: Knock,
        showed: BTreeSet<u32>,
    ) -> Result<Let, SignInError> {
        let now = self.company.clock.now();
        let draw = || Pass::draw().map_err(DoorError::undrawn);
        let passes = Let {
            look: draw()?,
            press: draw()?,
            known: draw()?,
        };
        file.browsers.retain(|browser| browser.is_known(now));
        file.browsers.push(Known {
            browser: Browser {
                name: knock.browser.clone(),
                since: now.into(),
            },
            knock,
            look: passes.look.digest(),
            press: passes.press.digest(),
            known: passes.known.digest(),
            showed,
            used: now.into(),
        });
        self.keep(state, file)?;
        Ok(passes)
    }

    /// The browser that looks with `pass`; none for a pass no browser holds. `uses`: the owner does something, as loading
    /// the page; a page that stands open and asks by itself keeps no browser signed in.
    pub fn look(&self, pass: &Pass, uses: bool) -> Result<Option<Browser>, SignInError> {
        let mine = pass.digest();
        self.found(uses, |browser| browser.look == mine)
    }

    /// The browser that presses with `pass`; none for a pass no browser holds. A press is a use.
    pub fn press(&self, pass: &Pass) -> Result<Option<Browser>, SignInError> {
        let mine = pass.digest();
        self.found(true, |browser| browser.press == mine)
    }

    fn found(&self, uses: bool, is: impl Fn(&Known) -> bool) -> Result<Option<Browser>, SignInError> {
        let now = self.company.clock.now();
        let mut state = self.state()?;
        let found = state.file.browsers.iter().position(is);
        let Some(at) = found.filter(|at| state.file.browsers[*at].is_in(now)) else {
            return Ok(None);
        };
        let browser = state.file.browsers[at].browser.clone();
        if uses && now.duration_since(state.file.browsers[at].used.into()) >= USED_EVERY {
            let mut file = state.file.clone();
            file.browsers[at].used = now.into();
            self.keep(&mut state, file)?;
        }
        Ok(Some(browser))
    }

    /// Whether `browser` is still signed in.
    pub fn holds(&self, browser: &Browser) -> Result<bool, SignInError> {
        let now = self.company.clock.now();
        let state = self.state()?;
        let mut all = state.file.browsers.iter();
        Ok(all.any(|known| known.browser == *browser && known.is_in(now)))
    }

    /// Ends the sign-in of `browser`, which is no known one from then on either.
    pub fn end(&self, browser: &Browser) -> Result<(), SignInError> {
        let mut state = self.state()?;
        let mut file = state.file.clone();
        file.browsers.retain(|known| known.browser != *browser);
        state.halfway.clear();
        self.keep(&mut state, file)
    }

    /// Ends every sign-in.
    pub fn end_all(&self) -> Result<(), SignInError> {
        let mut state = self.state()?;
        let mut file = state.file.clone();
        file.browsers.clear();
        state.lets_nobody_in();
        self.keep(&mut state, file)
    }

    /// Ends every sign-in, and nothing answers the internet until the owner opens the page again. That holds over a
    /// restart.
    pub fn close(&self) -> Result<Closed, SignInError> {
        let code = EntryCode::draw().map_err(DoorError::undrawn)?;
        let mut state = self.state()?;
        let mut file = state.file.clone();
        file.browsers.clear();
        let since = self.company.clock.now().into();
        let closed = file.closed.get_or_insert(Closed { since, code }).clone();
        state.lets_nobody_in();
        self.keep(&mut state, file)?;
        Ok(closed)
    }

    /// How the page is closed to the internet; none while it is not.
    pub fn closed(&self) -> Result<Option<Closed>, SignInError> {
        Ok(self.state()?.file.closed.clone())
    }

    /// Opens the page to the internet again: the owner typed the code of the closing to the manager `asking` since then.
    pub fn reopen(&self, asking: &Asking) -> Result<(), SignInError> {
        asking.manages(&*self.company.staff)?;
        let Closed { since, code } = self.closed()?.ok_or(SignInError::NotClosed)?;
        self.company.chats.types(asking, &code, since.into())?;
        let mut state = self.state()?;
        let mut file = state.file.clone();
        file.closed = None;
        self.keep(&mut state, file)
    }

    /// Takes the proof `n` off the list, for a manager, and ends every browser that showed it.
    pub fn take_off(&self, asking: &Asking, n: u32) -> Result<Listed, SignInError> {
        asking.manages(&*self.company.staff)?;
        let mut state = self.state()?;
        let mut file = state.file.clone();
        let at = file.proofs.iter().position(|kept| kept.n == n);
        let gone = file.proofs.remove(at.ok_or(SignInError::NoProof(n))?);
        file.browsers.retain(|browser| !browser.showed.contains(&n));
        let showed = |joining: &Joining| joining.typed.as_ref().is_some_and(|typed| typed.contains(&n));
        state.joining.retain(|joining| !showed(joining));
        self.keep(&mut state, file)?;
        Ok(Listed::from(&gone))
    }

    /// The list and the browsers, for a manager.
    pub fn list(&self, asking: &Asking) -> Result<SignedIn, SignInError> {
        asking.manages(&*self.company.staff)?;
        let now = self.company.clock.now();
        let State { file, .. } = &*self.state()?;
        let browsers = file.browsers.iter().filter(|known| known.is_known(now));
        Ok(SignedIn {
            proofs: file.proofs.iter().map(Listed::from).collect(),
            browsers: browsers
                .map(|known| BrowserHere {
                    browser: known.browser.clone(),
                    knock: known.knock.clone(),
                    showed: file.kinds(&known.showed),
                    used: known.used,
                    is_in: known.is_in(now),
                })
                .collect(),
            closed: file.closed.clone(),
        })
    }
}

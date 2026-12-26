//! Who is signed in at the owner's page: the owner's list of proofs, and the browsers that showed enough of them.
//!
//! A proof is an account at a provider, or a passkey. It joins the list on a code that the owner types to a manager, and
//! no other way. A browser signs in by showing proofs of the list, of as many kinds as the settings ask for.

use std::{
    collections::BTreeSet,
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
};

use co_core::{
    At,
    Clock,
    EachWay,
    IfThere as _,
    MANAGER,
    ProviderId,
    Refusal,
    Replace as _,
    Way,
    Whole as _,
};
use co_shown::{
    Identity,
    Line,
    SignIn,
};
use co_store::called::called;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    answer::Asking,
    button::Mark,
    door::{
        Browser,
        Chats,
        DoorError,
        Encoded,
        EntryCode,
        Knock,
        Made,
        Pass,
        PassDigest,
        Passkey,
        PasskeyError,
        Passkeys,
        Purpose,
        Signed,
        Vouched,
    },
    members::Staff,
};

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
            ProofKind::Account(provider) => {
                write!(f, "the account at {}", provider.as_str())
            }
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewProof {
    /// An account, as its provider vouched for it to this program.
    Account(Vouched),
    /// A passkey the browser has just made.
    Passkey(Made),
}

/// A proof that a browser shows to sign in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proven {
    /// An account, as its provider vouched for it to this program.
    Account(Vouched),
    /// What a passkey signed; it is checked against the list.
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

/// What a browser is given as it signs in. Each sign-in draws them anew. One with proofs of the list also ends what the
/// browser held as a known one; one that brought new proofs leaves that standing until it runs out.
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

/// What ended at the page. It holds at once, whether or not the file took it.
#[derive(Debug)]
#[must_use]
pub struct Ended<T> {
    /// What it was.
    pub what: T,
    /// Whether the file holds it, so that a restart keeps it.
    pub kept: Result<(), SignInError>,
}

/// A browser that signed in before, as a manager reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserHere {
    /// It, by its name and since when.
    pub browser: Browser,
    /// What it said of itself: a claim, which nobody checked.
    pub knock: Knock,
    /// The way it comes in by.
    pub way: Way,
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
            other => {
                if let SignInError::Passkey(error) = &other {
                    tracing::info!(%error, "co_messages::door: a passkey was not accepted");
                }
                Refusal::of(other)
            }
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
    #[error("your passkey wasn't accepted. Try again")]
    Passkey(#[from] PasskeyError),
    /// The proof is not the owner's.
    #[error("that is on no list here")]
    Unlisted,
    /// The list has a passkey of the same number, which its browser chose.
    #[error("the passkey {0} on the list has the same number: take that one off first")]
    Listed(u32),
    /// Nobody opened the page for new proofs, or the browser came over the internet.
    #[error(
        "to add a way to sign in, ask the {} first. It then works for ten minutes, and not over the internet",
        called(MANAGER)
    )]
    NotJoining,
    /// Nothing answers the internet: the owner or a manager closed the page to it, or the settings open none.
    #[error("the page is closed to the internet")]
    Closed,
    /// The page is not closed.
    #[error("the page is not closed to the internet")]
    NotClosed,
    /// The page was closed once more since the code was drawn that the owner typed.
    #[error("the page was closed again: it opens on the code of the last closing")]
    ClosedAgain,
    /// What ended holds, and the file does not have it.
    #[error(
        "it holds now, but a restart of the daemon undoes it until its file can be written: {0}"
    )]
    NotKept(#[source] DoorError),
    /// The list has no such number.
    #[error("no proof has the number {0}")]
    NoProof(u32),
    /// What is pressed has no mark.
    #[error("what is pressed does not write: {0}")]
    Unwritten(#[from] serde_json::Error),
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
    /// The way it came in by. Its passes are worth nothing at the other door.
    #[serde(default, deserialize_with = "Way::known")]
    way: Way,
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
        now.duration_since(self.used.into()) < UNUSED
            && now.duration_since(self.browser.since.into()) < LONGEST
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

/// The browsers that wait for one more step, the oldest first.
trait Waiting<T> {
    /// Lets `browser` wait too, and the oldest go where [`WAITING`] wait already.
    fn wait(&mut self, browser: T);
}

impl<T> Waiting<T> for Vec<T> {
    fn wait(&mut self, browser: T) {
        let over = (self.len() + 1).saturating_sub(WAITING);
        self.drain(..over);
        self.push(browser);
    }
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
    way: Way,
    showed: BTreeSet<u32>,
    until: Timestamp,
}

/// All that is known of the browsers.
struct State {
    file: File,
    /// Whether the file on the disk lacks something of `file`.
    unwritten: bool,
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
    /// Those of each door's address: what one signs for the one counts at no other.
    passkeys: EachWay<Passkeys>,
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
        let unread = |why: &dyn fmt::Display| format!("{}: {why}", path.display());
        let Some(bytes) = fs::read(path).if_there().map_err(|e| unread(&e))? else {
            return Ok(File {
                v: VERSION,
                next: 1,
                proofs: Vec::new(),
                browsers: Vec::new(),
                closed: None,
            });
        };
        let file: File = serde_json::from_slice(&bytes).map_err(|e| unread(&e))?;
        match file.v {
            VERSION => Ok(file),
            other => Err(unread(&format!(
                "version {other}, and this co reads {VERSION}"
            ))),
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
    pub fn open(
        path: PathBuf,
        asks: SignIn,
        passkeys: EachWay<Passkeys>,
        company: Company,
    ) -> SignIns {
        let state = File::read(&path).map(|file| {
            Mutex::new(State {
                file,
                unwritten: false,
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
            Ok(state) => Ok(state.lock().whole()),
            Err(why) => Err(DoorError::Unread(why.clone()).into()),
        }
    }

    /// Writes once more what the file lacks.
    pub fn tend(&self) {
        let Ok(mut state) = self.state() else { return };
        if state.unwritten {
            state.unwritten = self.write(&state.file).is_err();
        }
    }

    /// The state for what came by `way`. Over the internet there is none while the page is closed.
    fn at(&self, way: Way) -> Result<MutexGuard<'_, State>, SignInError> {
        let state = self.state()?;
        let shut = way == Way::Internet
            && (state.file.closed.is_some() || self.passkeys.internet.is_none());
        match shut {
            true => Err(SignInError::Closed),
            false => Ok(state),
        }
    }

    /// The state for what new proofs need, which come from the owner's own network alone.
    fn joins_at(&self, way: Way) -> Result<MutexGuard<'_, State>, SignInError> {
        match way {
            Way::Inside => self.state(),
            Way::Internet => Err(SignInError::NotJoining),
        }
    }

    fn passkeys(&self, way: Way) -> Result<&Passkeys, SignInError> {
        self.passkeys.at(way).ok_or(SignInError::Closed)
    }

    /// Refuses what came by `way` while nothing answers there.
    pub fn answers(&self, way: Way) -> Result<(), SignInError> {
        self.at(way).map(drop)
    }

    fn write(&self, file: &File) -> Result<(), DoorError> {
        let written = serde_json::to_vec(file).map_err(io::Error::from);
        let written = written.and_then(|bytes| self.path.replace_with(&bytes));
        written.map_err(|source| DoorError::Io {
            place: self.path.clone(),
            source,
        })
    }

    /// Writes `file`, then puts it in `state`: a change that is not written changes nothing.
    fn keep(&self, state: &mut State, file: File) -> Result<(), SignInError> {
        self.write(&file)?;
        state.file = file;
        state.unwritten = false;
        Ok(())
    }

    /// Puts `file` in `state`, then writes it: what ends does so on a disk that takes no write too. What is not
    /// written [`SignIns::tend`] tries again.
    fn end_with(&self, state: &mut State, file: File) -> Result<(), SignInError> {
        state.file = file;
        let written = self.write(&state.file);
        state.unwritten = written.is_err();
        written.map_err(SignInError::NotKept)
    }

    /// Whether new proofs are taken now from a browser that came by `way`.
    pub fn takes_new(&self, way: Way) -> Result<(), SignInError> {
        self.joins_at(way)?.takes_new(self.company.clock.now())
    }

    /// What a passkey signs for `purpose` in a browser that came by `way`; none for a new one while new proofs are not
    /// taken.
    pub fn challenge(&self, way: Way, purpose: &Purpose) -> Result<Encoded, SignInError> {
        if *purpose == Purpose::Join {
            self.takes_new(way)?;
        }
        Ok(self
            .passkeys(way)?
            .challenge(purpose)
            .map_err(DoorError::undrawn)?)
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
    pub fn join(
        &self,
        way: Way,
        knock: Knock,
        pass: Option<&Pass>,
        new: NewProof,
    ) -> Result<Joined, SignInError> {
        let now = self.company.clock.now();
        let mut state = self.joins_at(way)?;
        state.takes_new(now)?;
        let new = match new {
            NewProof::Account(vouched) => (
                Proof::Account(vouched.account().clone()),
                vouched.called().cloned(),
            ),
            NewProof::Passkey(made) => {
                let passkey = self.passkeys(way)?.join(made)?;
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
        state.joining.wait(Joining {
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
    pub fn enroll(
        &self,
        asking: &Asking,
        code: &EntryCode,
    ) -> Result<Enrolled, SignInError> {
        asking.manages(&*self.company.staff)?;
        let now = self.company.clock.now();
        let shows = |joining: &Joining| {
            joining.typed.is_none() && joining.code == *code && now < joining.until
        };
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
    pub fn joins(&self, way: Way, pass: &Pass) -> Result<Joins, SignInError> {
        let now = self.company.clock.now();
        let mine = pass.digest();
        let mut state = self.joins_at(way)?;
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
        let passes = self.admit(&mut state, file, (way, knock), showed)?;
        Ok(Joins::In { passes })
    }

    /// Refuses `signed` of a browser that came by `way`, unless a passkey of the owner's list signed it for what has the mark
    /// `mark`.
    pub fn signs(
        &self,
        way: Way,
        signed: &Signed,
        mark: Mark,
    ) -> Result<(), SignInError> {
        let state = self.at(way)?;
        self.signed(way, &state.file, signed, &Purpose::Act { mark })
            .map(drop)
    }

    /// The proof in `file` whose passkey made `signed` for `purpose`, by a browser that came by `way`.
    fn signed<'f>(
        &self,
        way: Way,
        file: &'f File,
        signed: &Signed,
        purpose: &Purpose,
    ) -> Result<&'f Kept, SignInError> {
        let listed = file.proofs.iter().find_map(|kept| match &kept.proof {
            Proof::Passkey(own) if own.number == signed.number => Some((kept, own)),
            Proof::Passkey(_) | Proof::Account(_) => None,
        });
        let (kept, own) = listed.ok_or(SignInError::Unlisted)?;
        self.passkeys(way)?.show(signed, own, purpose)?;
        Ok(kept)
    }

    /// The proof in `file` that a browser, which came by `way`, showed with `shown`.
    fn proven<'f>(
        &self,
        way: Way,
        file: &'f File,
        shown: &Proven,
    ) -> Result<&'f Kept, SignInError> {
        match shown {
            Proven::Account(vouched) => {
                let is = |kept: &&Kept| matches!(&kept.proof, Proof::Account(own) if own == vouched.account());
                file.proofs.iter().find(is).ok_or(SignInError::Unlisted)
            }
            Proven::Passkey(signed) => self.signed(way, file, signed, &Purpose::SignIn),
        }
    }

    /// Signs the browser of `knock` in, which came by `way`, once it showed proofs of as many kinds as the settings ask
    /// for. A proof that is on no list leaves no trace. What it holds from earlier counts at the door that gave it out.
    pub fn sign_in(
        &self,
        way: Way,
        knock: Knock,
        holds: &Holds,
        shown: Proven,
    ) -> Result<Stood, SignInError> {
        let now = self.company.clock.now();
        let mut state = self.at(way)?;
        let mut showed = BTreeSet::from([self.proven(way, &state.file, &shown)?.n]);

        let earlier = holds.halfway.as_ref().map(Pass::digest);
        state.halfway.retain(|halfway| now < halfway.until);
        let halfway = state
            .halfway
            .extract_if(.., |halfway| {
                halfway.way == way && Some(&halfway.pass) == earlier.as_ref()
            })
            .next();
        showed.extend(halfway.into_iter().flat_map(|halfway| halfway.showed));

        let known = holds.known.as_ref().map(Pass::digest);
        let is_known = |browser: &Known| {
            browser.way == way
                && Some(&browser.known) == known.as_ref()
                && browser.is_known(now)
        };
        let at = state.file.browsers.iter().position(is_known);
        let asked = if at.is_some() {
            self.asks.known
        } else {
            self.asks.new
        };
        let shown = state.file.kinds(&showed);
        if shown.len() < asked {
            let halfway = Pass::draw().map_err(DoorError::undrawn)?;
            let until = now + HALFWAY;
            state.halfway.wait(Halfway {
                pass: halfway.digest(),
                way,
                showed,
                until,
            });
            let until = until.into();
            return Ok(Stood::OneMore {
                halfway,
                shown,
                until,
            });
        }
        let mut file = state.file.clone();
        if let Some(at) = at {
            // A sign-in keeps its earlier proofs.
            showed.extend(file.browsers.swap_remove(at).showed);
        }
        let passes = self.admit(&mut state, file, (way, knock), showed)?;
        Ok(Stood::In { passes, shown })
    }

    /// Lets the browser of `knock` in, which came by `way`, beside those of `file` that are still known.
    fn admit(
        &self,
        state: &mut State,
        mut file: File,
        (way, knock): (Way, Knock),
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
            way,
            look: passes.look.digest(),
            press: passes.press.digest(),
            known: passes.known.digest(),
            showed,
            used: now.into(),
        });
        self.keep(state, file)?;
        Ok(passes)
    }

    /// The browser that came by `way` and looks with `pass`; none for a pass that no browser got there. `uses`: the owner does something, as loading
    /// the page; a page that stands open and asks by itself keeps no browser signed in.
    pub fn look(
        &self,
        way: Way,
        pass: &Pass,
        uses: bool,
    ) -> Result<Option<Browser>, SignInError> {
        let mine = pass.digest();
        self.found(way, uses, |browser| browser.look == mine)
    }

    /// The browser that came by `way` and presses with `pass`; none for a pass that no browser got there. A press is a
    /// use.
    pub fn press(&self, way: Way, pass: &Pass) -> Result<Option<Browser>, SignInError> {
        let mine = pass.digest();
        self.found(way, true, |browser| browser.press == mine)
    }

    fn found(
        &self,
        way: Way,
        uses: bool,
        is: impl Fn(&Known) -> bool,
    ) -> Result<Option<Browser>, SignInError> {
        let now = self.company.clock.now();
        let mut state = self.at(way)?;
        let found = state
            .file
            .browsers
            .iter()
            .position(|known| known.way == way && is(known));
        let Some(at) = found.filter(|at| state.file.browsers[*at].is_in(now)) else {
            return Ok(None);
        };
        let browser = state.file.browsers[at].browser.clone();
        if uses && now.duration_since(state.file.browsers[at].used.into()) >= USED_EVERY {
            let mut file = state.file.clone();
            file.browsers[at].used = now.into();
            if let Err(error) = self.end_with(&mut state, file) {
                tracing::error!(%error, "co daemon: the last use of a browser at the owner's page is not written");
            }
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
    pub fn end(&self, browser: &Browser) -> Result<Ended<()>, SignInError> {
        let mut state = self.state()?;
        let mut file = state.file.clone();
        file.browsers.retain(|known| known.browser != *browser);
        state.halfway.clear();
        let kept = self.end_with(&mut state, file);
        Ok(Ended { what: (), kept })
    }

    /// Ends every sign-in.
    pub fn end_all(&self) -> Result<Ended<()>, SignInError> {
        let mut state = self.state()?;
        let mut file = state.file.clone();
        file.browsers.clear();
        state.lets_nobody_in();
        let kept = self.end_with(&mut state, file);
        Ok(Ended { what: (), kept })
    }

    /// Ends every sign-in, and nothing answers the internet until the owner opens the page again. That holds over a
    /// restart. A page that is closed already gets a new code, and the earlier one opens it no more.
    pub fn close(&self) -> Result<Ended<Closed>, SignInError> {
        let code = EntryCode::draw().map_err(DoorError::undrawn)?;
        let mut state = self.state()?;
        let mut file = state.file.clone();
        file.browsers.clear();
        let since = self.company.clock.now().into();
        let what = Closed { since, code };
        file.closed = Some(what.clone());
        state.lets_nobody_in();
        let kept = self.end_with(&mut state, file);
        Ok(Ended { what, kept })
    }

    /// How the page is closed to the internet; none while it is not.
    pub fn closed(&self) -> Result<Option<Closed>, SignInError> {
        Ok(self.state()?.file.closed.clone())
    }

    /// Opens the page to the internet again: the owner typed the code of the closing to the manager `asking` since then.
    pub fn reopen(&self, asking: &Asking) -> Result<(), SignInError> {
        asking.manages(&*self.company.staff)?;
        let closed = self.closed()?.ok_or(SignInError::NotClosed)?;
        self.company
            .chats
            .types(asking, &closed.code, closed.since.into())?;
        let mut state = self.state()?;
        let mut file = state.file.clone();
        let last = file.closed.take().ok_or(SignInError::NotClosed)?;
        if last != closed {
            return Err(SignInError::ClosedAgain);
        }
        self.keep(&mut state, file)
    }

    /// Takes the proof `n` off the list, for a manager, and ends every browser that showed it.
    pub fn take_off(
        &self,
        asking: &Asking,
        n: u32,
    ) -> Result<Ended<Listed>, SignInError> {
        asking.manages(&*self.company.staff)?;
        let mut state = self.state()?;
        let mut file = state.file.clone();
        let at = file.proofs.iter().position(|kept| kept.n == n);
        let gone = file.proofs.remove(at.ok_or(SignInError::NoProof(n))?);
        file.browsers.retain(|browser| !browser.showed.contains(&n));
        let showed = |joining: &Joining| {
            joining
                .typed
                .as_ref()
                .is_some_and(|typed| typed.contains(&n))
        };
        state.joining.retain(|joining| !showed(joining));
        let kept = self.end_with(&mut state, file);
        let what = Listed::from(&gone);
        Ok(Ended { what, kept })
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
                    way: known.way,
                    showed: file.kinds(&known.showed),
                    used: known.used,
                    is_in: known.is_in(now),
                })
                .collect(),
            closed: file.closed.clone(),
        })
    }
}

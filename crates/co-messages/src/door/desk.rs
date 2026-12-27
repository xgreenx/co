//! The sign-in at the owner's page as the daemon serves it: each step of a browser, each act of a manager on the owner's
//! list, and what the managers hear of both.

use std::{
    collections::BTreeSet,
    fmt,
    marker::PhantomData,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Clock,
    ProviderId,
    Refusal,
    Way,
    Whole as _,
    company::OWNER,
    daemon::{
        Handler,
        Route,
        Serves,
    },
};
use co_shown::Line;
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
    answer::{
        Answer,
        Asking,
        Identify,
        Served,
    },
    door::{
        AnswersRoute,
        BrowserLabel,
        Closed,
        Encoded,
        Ended,
        Enrolled,
        EntryCode,
        Errand,
        Holds,
        Joined,
        Joins,
        Knock,
        Leaves,
        Listed,
        Look,
        LookRoute,
        Made,
        NewProof,
        Pass,
        ProofKind,
        Proven,
        ProviderError,
        Providers,
        Purpose,
        Returns,
        SignInError,
        SignIns,
        Signed,
        SignedIn,
        Stood,
        Through,
    },
    members::Staff,
    messages::{
        WatcherNotice,
        record::Wake,
        room::Room,
    },
};

/// How many browsers that stopped after too few proofs the managers hear of in [`TOLD_WITHIN`]. Whoever has one of the
/// owner's accounts can come as often as they like.
const TOLD: usize = 5;
/// How long each of them counts.
const TOLD_WITHIN: SignedDuration = SignedDuration::from_mins(10);

/// What a page needs to ask for proofs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignInStart {
    /// What a passkey signs.
    pub challenge: Encoded,
    /// Who else vouches for the owner.
    pub providers: Vec<ProviderButton>,
}

/// The button of a provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderButton {
    /// The provider.
    pub provider: ProviderId,
    /// What the button says.
    pub name: Line,
}

/// A browser that is to leave for a provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leaving {
    /// The provider.
    pub provider: ProviderId,
    /// What for.
    pub errand: Errand,
}

/// A browser that shows a proof of the owner's list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proves {
    /// What it says of itself.
    pub knock: Knock,
    /// What it holds from earlier.
    pub holds: Holds,
    /// The proof.
    pub with: ProvenWith,
}

/// How a browser shows a proof of the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProvenWith {
    /// It comes back from the account's provider.
    Account(Returns),
    /// A passkey signed.
    Passkey(Signed),
}

/// A browser that brings a new proof.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brings {
    /// What it says of itself.
    pub knock: Knock,
    /// The pass it got with the proof before; none with its first.
    pub pass: Option<Pass>,
    /// The proof.
    pub with: BroughtBy,
}

/// How a browser brings a new proof.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BroughtBy {
    /// It comes back from the account's provider.
    Account(Returns),
    /// It just made a passkey.
    Passkey(Made),
}

/// A browser that is signed in and ends that.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignOut {
    /// The pass it looks with.
    pub pass: Pass,
    /// What ends.
    pub ends: SignsOut,
}

/// What ends with a sign-out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignsOut {
    /// The sign-in of the browser that asks.
    Here,
    /// Every sign-in.
    All,
    /// Every sign-in, and the page answers nobody on the internet.
    Page,
}

/// What a sign-out did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignedOut {
    /// Nothing: the browser is not signed in.
    Nothing,
    /// It ended what was asked, and a restart keeps it so.
    Written,
    /// It ended what was asked, which a restart undoes until the daemon can write its file.
    Unwritten,
}

impl<T> From<&Ended<T>> for SignedOut {
    fn from(ended: &Ended<T>) -> SignedOut {
        match ended.kept {
            Ok(()) => SignedOut::Written,
            Err(_) => SignedOut::Unwritten,
        }
    }
}

/// A browser is about to show a proof or to bring a new one.
pub struct StartRoute;

impl Route for StartRoute {
    const NAME: &'static str = "sign_in.start";
    type Ask = Through<Errand>;
    type Answer = SignInStart;
    const WRITES: bool = false;
}

/// A browser leaves for a provider.
pub struct LeaveRoute;

impl Route for LeaveRoute {
    const NAME: &'static str = "sign_in.leave";
    type Ask = Through<Leaving>;
    type Answer = Leaves;
    const WRITES: bool = false;
}

/// A browser shows a proof of the list.
pub struct ProveRoute;

impl Route for ProveRoute {
    const NAME: &'static str = "sign_in.prove";
    type Ask = Through<Proves>;
    type Answer = Stood;
}

/// A browser brings a new proof.
pub struct BringRoute;

impl Route for BringRoute {
    const NAME: &'static str = "sign_in.bring";
    type Ask = Through<Brings>;
    type Answer = Joined;
}

/// A browser that brought new proofs asks, with its pass, whether their code was typed.
pub struct JoinsRoute;

impl Route for JoinsRoute {
    const NAME: &'static str = "sign_in.joins";
    type Ask = Through<Pass>;
    type Answer = Joins;
}

/// A browser ends sign-ins.
pub struct SignOutRoute;

impl Route for SignOutRoute {
    const NAME: &'static str = "sign_in.sign_out";
    type Ask = Through<SignOut>;
    type Answer = SignedOut;
}

/// A manager opens the page for new proofs, until the time in the answer.
pub struct TakeNewRoute;

impl Route for TakeNewRoute {
    const NAME: &'static str = "sign_in.take_new";
    type Ask = ();
    type Answer = At;
}

/// A manager puts new proofs on the list, on the code that the owner typed.
pub struct EnrollRoute;

impl Route for EnrollRoute {
    const NAME: &'static str = "sign_in.enroll";
    type Ask = EntryCode;
    type Answer = Enrolled;
}

/// A manager takes a proof off the list, by its number.
pub struct TakeOffRoute;

impl Route for TakeOffRoute {
    const NAME: &'static str = "sign_in.take_off";
    type Ask = u32;
    type Answer = Listed;
}

/// A manager closes the page to the internet and ends every sign-in.
pub struct CloseRoute;

impl Route for CloseRoute {
    const NAME: &'static str = "sign_in.close";
    type Ask = ();
    type Answer = Closed;
}

/// A manager opens the page again, on the code that the owner typed.
pub struct ReopenRoute;

impl Route for ReopenRoute {
    const NAME: &'static str = "sign_in.reopen";
    type Ask = ();
    type Answer = ();
}

/// A manager reads the list and the browsers.
pub struct SignedInRoute;

impl Route for SignedInRoute {
    const NAME: &'static str = "sign_in.list";
    type Ask = ();
    type Answer = SignedIn;
    const WRITES: bool = false;
}

/// Why a browser gets no further.
#[derive(Debug, Error)]
pub enum NoSignIn {
    /// The proof, or what the owner typed, does not do.
    #[error(transparent)]
    SignIn(#[from] SignInError),
    /// The account's provider does not vouch for it.
    #[error(transparent)]
    Provider(#[from] ProviderError),
}

/// Tells the managers what happens at the page's door.
pub struct DoorNews {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who manages.
    pub staff: Arc<dyn Staff>,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl DoorNews {
    /// Logs `text` for the managers. It happened already, so a text that is not logged stands in the daemon's own log.
    fn tell(&self, text: String, wake: Wake) {
        let sent = self.staff.reach().and_then(|reach| {
            let at = self.clock.now().into();
            let notice =
                WatcherNotice::to_managers(&reach.directory, text.clone(), at, wake)?;
            let sent = notice.post(&self.room, &reach.directory);
            sent.map_err(Refusal::from)
        });
        if let Err(error) = sent {
            tracing::error!(%error, %text, "co daemon: the managers were not told");
        }
    }
}

/// The sign-ins, whom they ask, and who hears of them.
pub struct SignInDesk {
    page: Arc<SignIns>,
    providers: Providers,
    news: DoorNews,
    /// When the managers last heard of a browser that stopped after too few proofs.
    told: Mutex<Vec<Timestamp>>,
}

impl SignInDesk {
    /// The desk over `page`.
    pub fn of(page: Arc<SignIns>, providers: Providers, news: DoorNews) -> SignInDesk {
        SignInDesk {
            page,
            providers,
            news,
            told: Mutex::default(),
        }
    }

    /// Who is signed in.
    pub fn page(&self) -> &Arc<SignIns> {
        &self.page
    }

    /// Everything it answers; `identify` names the member behind an act on the list.
    pub fn handlers(self, identify: &Arc<dyn Identify>) -> Vec<Arc<dyn Handler>> {
        let desk = Arc::new(self);
        vec![
            Arc::new(ForBrowsers::<AnswersRoute>::of(&desk)),
            Arc::new(ForBrowsers::<LookRoute>::of(&desk)),
            Arc::new(ForBrowsers::<StartRoute>::of(&desk)),
            Arc::new(ForBrowsers::<LeaveRoute>::of(&desk)),
            Arc::new(ForBrowsers::<ProveRoute>::of(&desk)),
            Arc::new(ForBrowsers::<BringRoute>::of(&desk)),
            Arc::new(ForBrowsers::<JoinsRoute>::of(&desk)),
            Arc::new(ForBrowsers::<SignOutRoute>::of(&desk)),
            Arc::new(Served::<TakeNewRoute, _>::of(
                Arc::clone(&desk),
                Arc::clone(identify),
            )),
            Arc::new(Served::<EnrollRoute, _>::of(
                Arc::clone(&desk),
                Arc::clone(identify),
            )),
            Arc::new(Served::<TakeOffRoute, _>::of(
                Arc::clone(&desk),
                Arc::clone(identify),
            )),
            Arc::new(Served::<CloseRoute, _>::of(
                Arc::clone(&desk),
                Arc::clone(identify),
            )),
            Arc::new(Served::<ReopenRoute, _>::of(
                Arc::clone(&desk),
                Arc::clone(identify),
            )),
            Arc::new(Served::<SignedInRoute, _>::of(desk, Arc::clone(identify))),
        ]
    }

    /// Tells the managers of a browser that came by `way` and showed `shown` alone, unless they heard of enough of them
    /// lately.
    fn stopped(&self, way: Way, knock: &Knock, shown: &BTreeSet<ProofKind>, until: At) {
        let now = self.news.clock.now();
        let mut told = self.told.lock().whole();
        told.retain(|at| now.duration_since(*at) < TOLD_WITHIN);
        if told.len() >= TOLD {
            return tracing::warn!(
                "co daemon: one more browser showed too few proofs; the managers heard of enough"
            );
        }
        told.push(now);
        drop(told);
        let text = format!(
            "The owner's page: {knock} showed {} and no second proof yet. If no word of its sign-in follows by {until}, \
             tell {OWNER}: somebody else may have that account.",
            Kinds(shown)
        );
        self.news.tell(way.tell(&text), Wake::Now);
    }

    /// Tells the managers that `who` closed the page.
    fn closed(&self, who: &dyn fmt::Display, closed: &Closed) {
        let text = format!(
            "The owner's page: {who} closed it to the internet, and every sign-in ended. Tell {OWNER}: it opens again once \
             they type {} to you and you run co page reopen.",
            closed.code
        );
        self.news.tell(text, Wake::Now);
    }

    /// Tells the managers of what ended and is not in the file.
    fn unkept(&self, kept: &Result<(), SignInError>) {
        if let Err(why) = kept {
            let text = format!(
                "The owner's page: what ended just now is not written. {why}. Tell {OWNER}."
            );
            self.news.tell(text, Wake::Now);
        }
    }

    /// Tells the managers what `asking`, one of them, did.
    fn did(&self, asking: &Asking, what: &dyn fmt::Display) {
        let text = format!("The owner's page: {} {what}.", asking.name);
        self.news.tell(text, Wake::Ride);
    }
}

impl fmt::Display for Knock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a browser that says it is {} at {}",
            self.browser, self.device
        )
    }
}

/// Kinds of proofs, in words.
struct Kinds<'a>(&'a BTreeSet<ProofKind>);

impl fmt::Display for Kinds<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, kind) in self.0.iter().enumerate() {
            let between = if i == 0 { "" } else { " and " };
            write!(f, "{between}{kind}")?;
        }
        Ok(())
    }
}

/// What the desk does for a browser: what it holds says whose it is, so any peer of the socket may ask.
trait Step: Route<Ask = Through<<Self as Step>::Does>> {
    /// What the browser asks.
    type Does;

    /// The answer to a browser that came by `way`, where the page answers.
    fn step(
        desk: &SignInDesk,
        way: Way,
        does: Self::Does,
    ) -> Result<Self::Answer, NoSignIn>;
}

/// The desk as it answers `R` for a browser.
struct ForBrowsers<R> {
    desk: Arc<SignInDesk>,
    route: PhantomData<fn() -> R>,
}

impl<R> ForBrowsers<R> {
    fn of(desk: &Arc<SignInDesk>) -> ForBrowsers<R> {
        ForBrowsers {
            desk: Arc::clone(desk),
            route: PhantomData,
        }
    }
}

impl<R: Step> Serves for ForBrowsers<R> {
    type Route = R;
    type Error = NoSignIn;

    /// Before each step it looks whether the page answers there at all.
    fn serve(
        &self,
        Through { way, ask }: Through<R::Does>,
    ) -> Result<R::Answer, NoSignIn> {
        self.desk.page.answers(way)?;
        R::step(&self.desk, way, ask)
    }
}

impl Step for AnswersRoute {
    type Does = ();

    fn step(_: &SignInDesk, _: Way, (): ()) -> Result<(), NoSignIn> {
        Ok(())
    }
}

impl Step for LookRoute {
    type Does = Look;

    fn step(
        desk: &SignInDesk,
        way: Way,
        Look { pass, uses }: Look,
    ) -> Result<Option<BrowserLabel>, NoSignIn> {
        Ok(desk
            .page
            .look(way, &pass, uses)?
            .map(|browser| browser.name))
    }
}

impl Step for StartRoute {
    type Does = Errand;

    fn step(
        desk: &SignInDesk,
        way: Way,
        errand: Errand,
    ) -> Result<SignInStart, NoSignIn> {
        let purpose = match errand {
            Errand::SignIn => Purpose::SignIn,
            Errand::Join => Purpose::Join,
        };
        let providers = desk.providers.all.iter();
        Ok(SignInStart {
            challenge: desk.page.challenge(way, &purpose)?,
            providers: providers
                .map(|(id, provider)| ProviderButton {
                    provider: id.clone(),
                    name: provider.name.clone(),
                })
                .collect(),
        })
    }
}

impl Step for LeaveRoute {
    type Does = Leaving;

    fn step(
        desk: &SignInDesk,
        way: Way,
        Leaving { provider, errand }: Leaving,
    ) -> Result<Leaves, NoSignIn> {
        if errand == Errand::Join {
            desk.page.takes_new(way)?;
        }
        Ok(desk.providers.leave(way, &provider, errand)?)
    }
}

impl Step for ProveRoute {
    type Does = Proves;

    /// Asks the account's provider before anything is locked: it may take seconds.
    fn step(
        desk: &SignInDesk,
        way: Way,
        Proves { knock, holds, with }: Proves,
    ) -> Result<Stood, NoSignIn> {
        let proven = match with {
            ProvenWith::Account(back) => {
                Proven::Account(desk.providers.account(way, knock.device, &back)?)
            }
            ProvenWith::Passkey(signed) => Proven::Passkey(signed),
        };
        let stood = desk.page.sign_in(way, knock.clone(), &holds, proven)?;
        match &stood {
            Stood::OneMore { shown, until, .. } => {
                desk.stopped(way, &knock, shown, *until)
            }
            Stood::In { shown, .. } => {
                let text = format!(
                    "The owner's page: {knock} signed in with {}. Tell {OWNER}, with the time of this message.",
                    Kinds(shown)
                );
                desk.news.tell(way.tell(&text), Wake::Now);
            }
        }
        Ok(stood)
    }
}

impl Step for BringRoute {
    type Does = Brings;

    fn step(
        desk: &SignInDesk,
        way: Way,
        Brings { knock, pass, with }: Brings,
    ) -> Result<Joined, NoSignIn> {
        desk.page.takes_new(way)?;
        let new = match with {
            BroughtBy::Account(back) => {
                NewProof::Account(desk.providers.account(way, knock.device, &back)?)
            }
            BroughtBy::Passkey(made) => NewProof::Passkey(made),
        };
        Ok(desk.page.join(way, knock, pass.as_ref(), new)?)
    }
}

impl Step for JoinsRoute {
    type Does = Pass;

    fn step(desk: &SignInDesk, way: Way, pass: Pass) -> Result<Joins, NoSignIn> {
        Ok(desk.page.joins(way, &pass)?)
    }
}

impl Step for SignOutRoute {
    type Does = SignOut;

    fn step(
        desk: &SignInDesk,
        way: Way,
        SignOut { pass, ends }: SignOut,
    ) -> Result<SignedOut, NoSignIn> {
        let SignInDesk { page, news, .. } = desk;
        let Some(browser) = page.look(way, &pass, false)? else {
            return Ok(SignedOut::Nothing);
        };
        Ok(match ends {
            SignsOut::Here => {
                let ended = page.end(&browser)?;
                desk.unkept(&ended.kept);
                SignedOut::from(&ended)
            }
            SignsOut::All => {
                let ended = page.end_all()?;
                let text = format!(
                    "The owner's page: {}, signed in there, ended every sign-in.",
                    browser.name
                );
                news.tell(way.tell(&text), Wake::Now);
                desk.unkept(&ended.kept);
                SignedOut::from(&ended)
            }
            SignsOut::Page => {
                let ended = page.close()?;
                desk.closed(
                    &format_args!("{}, signed in there,", browser.name),
                    &ended.what,
                );
                desk.unkept(&ended.kept);
                SignedOut::from(&ended)
            }
        })
    }
}

impl Answer<TakeNewRoute> for Arc<SignInDesk> {
    fn answer(&self, asking: &Asking, (): ()) -> Result<At, Refusal> {
        let until = self.page.take_new(asking)?;
        self.did(
            asking,
            &format_args!("opened the page for new proofs until {until}"),
        );
        Ok(until)
    }
}

impl Answer<EnrollRoute> for Arc<SignInDesk> {
    /// The log keeps the numbers and the kinds; what an account is called stands in the answer alone.
    fn answer(&self, asking: &Asking, code: EntryCode) -> Result<Enrolled, Refusal> {
        let enrolled = self.page.enroll(asking, &code)?;
        let added: Vec<String> = enrolled
            .added
            .iter()
            .map(|(listed, _)| listed.to_string())
            .collect();
        let added = if added.is_empty() {
            "nothing new".to_owned()
        } else {
            added.join(", ")
        };
        self.did(
            asking,
            &format_args!(
                "put {added} on the owner's list, on the code they typed, for {}",
                enrolled.knock
            ),
        );
        Ok(enrolled)
    }
}

impl Answer<TakeOffRoute> for Arc<SignInDesk> {
    fn answer(&self, asking: &Asking, n: u32) -> Result<Listed, Refusal> {
        let Ended { what: off, kept } = self.page.take_off(asking, n)?;
        self.did(
            asking,
            &format_args!("took {off} off the owner's list, and every browser that showed it is signed out"),
        );
        self.unkept(&kept);
        kept?;
        Ok(off)
    }
}

impl Answer<CloseRoute> for Arc<SignInDesk> {
    fn answer(&self, asking: &Asking, (): ()) -> Result<Closed, Refusal> {
        asking.manages(&*self.news.staff)?;
        let Ended { what: closed, kept } = self.page.close()?;
        SignInDesk::closed(self, &asking.name, &closed);
        self.unkept(&kept);
        kept?;
        Ok(closed)
    }
}

impl Answer<ReopenRoute> for Arc<SignInDesk> {
    fn answer(&self, asking: &Asking, (): ()) -> Result<(), Refusal> {
        self.page.reopen(asking)?;
        self.did(
            asking,
            &"opened it to the internet again, on the code the owner typed",
        );
        Ok(())
    }
}

impl Answer<SignedInRoute> for Arc<SignInDesk> {
    fn answer(&self, asking: &Asking, (): ()) -> Result<SignedIn, Refusal> {
        Ok(self.page.list(asking)?)
    }
}

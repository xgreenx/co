//! The door as a browser meets it: it shows proofs of the owner's list, or brings new ones, and then looks with one pass
//! and presses with another.

use std::{
    collections::BTreeSet,
    net::IpAddr,
    time::Duration,
};

use base64::{
    Engine as _,
    engine::general_purpose::URL_SAFE_NO_PAD,
};
use co_core::{
    At,
    Way,
    daemon::{
        self,
        Daemon,
        Route,
    },
};
use co_messages::{
    door::{
        AnswersRoute,
        BringRoute,
        Brings,
        Brought,
        BroughtBy,
        BrowserLabel,
        Code,
        EntryCode,
        Errand,
        Holds,
        Joins,
        JoinsRoute,
        Knock,
        LeaveRoute,
        Let,
        Look,
        LookRoute,
        Pass,
        ProofKind,
        ProveRoute,
        ProvenWith,
        Proves,
        Returns,
        SignOut,
        SignOutRoute,
        SignedOut,
        SignsOut,
        StartRoute,
        Stood,
        Through,
        Trip,
    },
    msg::press::routes::{
        ChallengeRoute,
        FromBrowser,
        PressRoute,
    },
    word::{
        FileRoom,
        FileRoomRoute,
        SpeakerRoute,
    },
};
use co_watch::request::{
    RequestError,
    RequestHead,
};
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};

use crate::{
    answer::Answer,
    question::{
        DEADLINE,
        GITHUB_DEADLINE,
        NoAnswer,
    },
};

/// The addresses that show every browser the page of one that is not signed in: the one for new proofs, and those a
/// browser comes back to from a provider. The code that a provider gives stands in such an address. This server reads
/// none of it: the page sends it on.
pub(crate) const STEPS: &str = "/door/";

/// The header that carries the pass of a press. A browser adds it to no request by itself, and lets no other site's page
/// send it here.
const PRESS_PASS: &str = "press-pass";
/// The header that carries what the owner's passkey signed for the press: JSON, in base64 for addresses.
const PRESS_SIGNED: &str = "press-signed";

/// How long a browser keeps the cookies of a sign-in: the longest that browsers allow. The daemon says how long they
/// count.
const SIGNED_IN_S: u32 = 400 * 24 * 60 * 60;
/// How long it keeps those of one on its way in.
const ON_ITS_WAY_S: u32 = 10 * 60;

/// How a browser names itself in `Sec-CH-UA`, by a brand of its own. It counts before the `User-Agent`: Brave sends
/// Chrome's there, and Chrome sends any other that a tool sets.
const BRANDS: [(&str, &str); 2] =
    [("\"Brave\"", "Brave"), ("\"Google Chrome\"", "Chrome")];

/// What a browser calls itself, by a word of its `User-Agent`. The first that stands in it counts, since most name others
/// too.
const NAMES: [(&str, &str); 7] = [
    ("Edg", "Edge"),
    ("OPR/", "Opera"),
    ("FxiOS/", "Firefox"),
    ("Firefox/", "Firefox"),
    ("CriOS/", "Chrome"),
    ("Chrome/", "Chrome"),
    ("Safari/", "Safari"),
];

/// What a browser runs on, by a word of its `User-Agent`.
const SYSTEMS: [(&str, &str); 6] = [
    ("iPhone", "iPhone"),
    ("iPad", "iPad"),
    ("Android", "Android"),
    ("Macintosh", "Mac"),
    ("Windows", "Windows"),
    ("Linux", "Linux"),
];

/// Where a browser at the door stands, as its page reads it. Its passes but the one for presses are cookies, which no
/// script reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum AtDoor {
    /// It goes to a provider.
    Leaves {
        /// The address there.
        to: String,
    },
    /// It has to show another kind of proof.
    OneMore {
        /// The kinds it showed.
        shown: BTreeSet<ProofKind>,
        /// Until when another counts beside them.
        until: At,
    },
    /// It brought new proofs, and waits until their code is typed.
    Code {
        /// The code for exactly the proofs in `brought`.
        code: EntryCode,
        /// The proofs.
        brought: Vec<Brought>,
        /// Until when the code can be typed.
        until: At,
    },
    /// Nobody typed its code yet.
    Waits {
        /// Until when it can be typed.
        until: At,
    },
    /// It is signed in.
    In {
        /// What it presses with.
        press: Pass,
    },
    /// Its code has run out, it brought nothing, or it is signed in no more and ended nothing.
    Gone,
    /// It is signed in no more.
    Out {
        /// Whether a restart keeps what it ended.
        written: bool,
    },
}

/// How a browser comes back from a provider.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Back {
    state: Pass,
    code: Code,
}

/// What a browser holds out of reach of every script.
#[derive(Clone, Copy)]
enum Cookie {
    /// The pass it looks with.
    Look,
    /// The pass that tells a browser which signed in before.
    Known,
    /// The pass of a sign-in that lacks a proof.
    Halfway,
    /// The pass of the new proofs it brought.
    Joining,
    /// Its trip to a provider.
    Trip,
}

impl Cookie {
    /// Its name at the door of `way`: a browser sends a host's cookies to each of its ports, and both doors have one host.
    /// The prefix keeps every other host from setting it.
    const fn name(self, way: Way) -> &'static str {
        match (way, self) {
            (Way::Inside, Cookie::Look) => "__Host-look",
            (Way::Inside, Cookie::Known) => "__Host-known",
            (Way::Inside, Cookie::Halfway) => "__Host-halfway",
            (Way::Inside, Cookie::Joining) => "__Host-joining",
            (Way::Inside, Cookie::Trip) => "__Host-trip",
            (Way::Internet, Cookie::Look) => "__Host-away-look",
            (Way::Internet, Cookie::Known) => "__Host-away-known",
            (Way::Internet, Cookie::Halfway) => "__Host-away-halfway",
            (Way::Internet, Cookie::Joining) => "__Host-away-joining",
            (Way::Internet, Cookie::Trip) => "__Host-away-trip",
        }
    }

    /// What sets it to `value` at the door of `way`.
    fn set(self, way: Way, value: &str) -> String {
        let lasts = match self {
            Cookie::Look | Cookie::Known => SIGNED_IN_S,
            Cookie::Halfway | Cookie::Joining | Cookie::Trip => ON_ITS_WAY_S,
        };
        self.lasts(way, value, lasts)
    }

    /// What takes it away there.
    fn unset(self, way: Way) -> String {
        self.lasts(way, "", 0)
    }

    /// Lax, for a link to the page from elsewhere: a strict cookie stays away on that first load.
    fn lasts(self, way: Way, value: &str, seconds: u32) -> String {
        let name = self.name(way);
        format!(
            "{name}={value}; Path=/; Max-Age={seconds}; Secure; HttpOnly; SameSite=Lax"
        )
    }
}

/// What a request says of the browser that sent it.
trait Browser {
    /// What the browser calls itself.
    fn browser(&self) -> Result<Option<BrowserLabel>, RequestError>;
    /// The address of its device, as the proxy writes it.
    fn device(&self) -> Result<Option<IpAddr>, RequestError>;

    /// Both; none without an address or a name.
    fn knock(&self) -> Result<Option<Knock>, RequestError> {
        let both = self.browser()?.zip(self.device()?);
        Ok(both.map(|(browser, device)| Knock { device, browser }))
    }
}

impl Browser for RequestHead {
    fn browser(&self) -> Result<Option<BrowserLabel>, RequestError> {
        let agent = self.one("user-agent")?.unwrap_or_default();
        let brands = self.one("sec-ch-ua")?.unwrap_or_default();
        let of = |text: &str, words: &[(&str, &'static str)]| {
            words
                .iter()
                .find(|(word, _)| text.contains(word))
                .map(|(_, is)| *is)
        };
        let name = of(brands, &BRANDS)
            .or_else(|| of(agent, &NAMES))
            .unwrap_or("A browser");
        let label = format!(
            "{name}, {}",
            of(agent, &SYSTEMS).unwrap_or("unknown system")
        );
        Ok(label.parse().ok())
    }

    fn device(&self) -> Result<Option<IpAddr>, RequestError> {
        Ok(self
            .one("x-forwarded-for")?
            .and_then(|text| text.parse().ok()))
    }
}

/// Why a step at the door has no answer.
enum Stopped {
    Request(RequestError),
    Without(NoAnswer),
}

impl From<RequestError> for Stopped {
    fn from(error: RequestError) -> Stopped {
        Stopped::Request(error)
    }
}

impl From<NoAnswer> for Stopped {
    fn from(reason: NoAnswer) -> Stopped {
        Stopped::Without(reason)
    }
}

/// The daemon's door, for the browser of one request.
pub(crate) struct Door<'r> {
    pub(crate) head: &'r RequestHead,
    /// The way the request came by.
    pub(crate) way: Way,
    pub(crate) daemon: &'r dyn Daemon,
}

impl Door<'_> {
    /// What the browser holds as `cookie`.
    fn held(&self, cookie: Cookie) -> Result<Option<&str>, RequestError> {
        let mut cookies = self.head.one("cookie")?.unwrap_or_default().split("; ");
        Ok(cookies
            .find_map(|held| held.strip_prefix(cookie.name(self.way))?.strip_prefix('=')))
    }

    /// The pass it holds as `cookie`; none for a text that is no pass.
    fn pass(&self, cookie: Cookie) -> Result<Option<Pass>, RequestError> {
        let held = self.held(cookie)?;
        Ok(held.and_then(|pass| Pass::try_from(pass.to_owned()).ok()))
    }

    /// The pass it presses with; what it gets without one, or for a text that is no pass.
    fn press_pass(&self) -> Result<Result<Pass, Answer>, RequestError> {
        let sent = self.head.one(PRESS_PASS)?;
        let pass = sent.and_then(|pass| Pass::try_from(pass.to_owned()).ok());
        Ok(pass.ok_or(Answer::Forbidden))
    }

    /// Whether the browser is signed in. `uses`: the owner loads the page, which keeps its browser signed in.
    pub(crate) fn lets(
        &self,
        uses: bool,
    ) -> Result<Result<bool, NoAnswer>, RequestError> {
        let Some(pass) = self.pass(Cookie::Look)? else {
            return Ok(Ok(false));
        };
        let named = self.ask::<LookRoute, _>(Look { pass, uses });
        Ok(named.map(|name| name.is_some()))
    }

    /// Whether the page answers this way at all.
    pub(crate) fn answers(&self) -> bool {
        self.ask::<AnswersRoute, _>(()).is_ok()
    }

    fn ask<R: Route<Ask = Through<A>>, A>(&self, ask: A) -> Result<R::Answer, NoAnswer> {
        self.ask_within::<R, A>(ask, DEADLINE)
    }

    fn ask_within<R: Route<Ask = Through<A>>, A>(
        &self,
        ask: A,
        deadline: Duration,
    ) -> Result<R::Answer, NoAnswer> {
        let ask = Through { way: self.way, ask };
        daemon::ask::<R>(self.daemon, &ask, deadline).map_err(|unanswered| {
            tracing::debug!(%unanswered, route = R::NAME, "co web: a step at the door has no answer");
            NoAnswer::from(&unanswered)
        })
    }

    /// What a question of the browser gets in place of its answer; none for one that is signed in.
    pub(crate) fn shut(&self) -> Result<Option<Answer>, RequestError> {
        Ok(match self.lets(false)? {
            Ok(true) => None,
            Ok(false) => Some(Answer::Forbidden),
            Err(reason) => Some(Answer::Without(reason)),
        })
    }

    /// The answer to the step `name` of a browser that is on its way in, with what it sent.
    pub(crate) fn step(&self, name: &str, body: &[u8]) -> Result<Answer, RequestError> {
        let answer = match name {
            "start" => self.start(body),
            "leave" => self.leave(body),
            "back" => self.back(body),
            "passkey" => {
                sent(body).and_then(|signed| self.prove(ProvenWith::Passkey(signed)))
            }
            "new-passkey" => {
                sent(body).and_then(|made| self.bring(BroughtBy::Passkey(made)))
            }
            "joins" => self.joins(),
            "out" => self.out(body),
            _ => return Ok(Answer::NotFound),
        };
        match answer {
            Ok(answer) => Ok(answer),
            Err(Stopped::Without(reason)) => Ok(Answer::Without(reason)),
            Err(Stopped::Request(error)) => Err(error),
        }
    }

    /// What its page needs to ask for proofs.
    fn start(&self, body: &[u8]) -> Result<Answer, Stopped> {
        Ok(Answer::at_door(
            &self.ask::<StartRoute, _>(sent(body)?)?,
            Vec::new(),
        ))
    }

    /// Sends it to a provider. What it needs on its way back is a cookie, so the server keeps nothing for a stranger.
    fn leave(&self, body: &[u8]) -> Result<Answer, Stopped> {
        let leaves = self.ask::<LeaveRoute, _>(sent(body)?)?;
        let trip = serde_json::to_vec(&leaves.trip).map_err(|_| NoAnswer::Silent)?;
        let at = AtDoor::Leaves { to: leaves.address };
        Ok(Answer::at_door(
            &at,
            vec![Cookie::Trip.set(self.way, &URL_SAFE_NO_PAD.encode(trip))],
        ))
    }

    /// Takes the account that it showed at the provider it left for.
    fn back(&self, body: &[u8]) -> Result<Answer, Stopped> {
        let Back { state, code } = sent(body)?;
        let trip = self.held(Cookie::Trip)?;
        let trip = trip.and_then(|trip| URL_SAFE_NO_PAD.decode(trip).ok());
        let trip: Trip = trip
            .and_then(|trip| serde_json::from_slice(&trip).ok())
            .ok_or(NoAnswer::Unfit)?;
        let errand = trip.errand;
        let back = Returns { trip, state, code };
        match errand {
            Errand::SignIn => self.prove(ProvenWith::Account(back)),
            Errand::Join => self.bring(BroughtBy::Account(back)),
        }
    }

    /// What a browser gets that may not send a file now; none for one that may.
    pub(crate) fn sends(&self) -> Result<Option<Answer>, RequestError> {
        let pass = match self.press_pass()? {
            Ok(pass) => pass,
            Err(answer) => return Ok(Some(answer)),
        };
        Ok(match self.ask::<FileRoomRoute, _>(pass) {
            Ok(FileRoom::Free) => None,
            Ok(FileRoom::Full) => Some(Answer::Without(NoAnswer::NoRoom)),
            Ok(FileRoom::Stranger) => Some(Answer::Forbidden),
            Err(reason) => Some(Answer::Without(reason)),
        })
    }

    /// What a browser that speaks into the microphone gets in place of being heard; none for the one that holds a pass.
    pub(crate) fn speaks(&self) -> Result<Option<Answer>, RequestError> {
        let pass = match self.press_pass()? {
            Ok(pass) => pass,
            Err(answer) => return Ok(Some(answer)),
        };
        Ok(match self.ask::<SpeakerRoute, _>(pass) {
            Ok(true) => None,
            Ok(false) => Some(Answer::Forbidden),
            Err(reason) => Some(Answer::Without(reason)),
        })
    }

    fn prove(&self, with: ProvenWith) -> Result<Answer, Stopped> {
        let holds = Holds {
            halfway: self.pass(Cookie::Halfway)?,
            known: self.pass(Cookie::Known)?,
        };
        let knock = self.head.knock()?.ok_or(NoAnswer::Unfit)?;
        Ok(
            match self.ask::<ProveRoute, _>(Proves { knock, holds, with })? {
                Stood::In { passes, .. } => self.signed_in(passes),
                Stood::OneMore {
                    halfway,
                    shown,
                    until,
                } => {
                    let cookies = vec![
                        Cookie::Halfway.set(self.way, &String::from(halfway)),
                        Cookie::Trip.unset(self.way),
                    ];
                    Answer::at_door(&AtDoor::OneMore { shown, until }, cookies)
                }
            },
        )
    }

    fn bring(&self, with: BroughtBy) -> Result<Answer, Stopped> {
        let pass = self.pass(Cookie::Joining)?;
        let knock = self.head.knock()?.ok_or(NoAnswer::Unfit)?;
        let joined = self.ask::<BringRoute, _>(Brings { knock, pass, with })?;
        let at = AtDoor::Code {
            code: joined.code,
            brought: joined.brought,
            until: joined.until,
        };
        let cookies = vec![
            Cookie::Joining.set(self.way, &String::from(joined.pass)),
            Cookie::Trip.unset(self.way),
        ];
        Ok(Answer::at_door(&at, cookies))
    }

    /// Whether the code of its new proofs was typed.
    fn joins(&self) -> Result<Answer, Stopped> {
        let Some(pass) = self.pass(Cookie::Joining)? else {
            return Ok(Answer::at_door(&AtDoor::Gone, Vec::new()));
        };
        Ok(match self.ask::<JoinsRoute, _>(pass)? {
            Joins::Waits { until } => {
                Answer::at_door(&AtDoor::Waits { until }, Vec::new())
            }
            Joins::In { passes } => self.signed_in(passes),
            Joins::Gone => {
                Answer::at_door(&AtDoor::Gone, vec![Cookie::Joining.unset(self.way)])
            }
        })
    }

    /// Ends what the owner chose. A browser that is signed in no more is out by itself, and ends nothing beyond that.
    fn out(&self, body: &[u8]) -> Result<Answer, Stopped> {
        let ends = sent(body)?;
        let did = match self.pass(Cookie::Look)? {
            Some(pass) => self.ask::<SignOutRoute, _>(SignOut { pass, ends })?,
            None => SignedOut::Nothing,
        };
        if did == SignedOut::Nothing && ends != SignsOut::Here {
            return Ok(Answer::at_door(&AtDoor::Gone, Vec::new()));
        }
        let cookies = [Cookie::Look, Cookie::Known].map(|cookie| cookie.unset(self.way));
        let written = did != SignedOut::Unwritten;
        Ok(Answer::at_door(&AtDoor::Out { written }, cookies.into()))
    }

    /// The answer to a browser that is signed in: the page gets the pass for presses, and every other stays out of its
    /// reach.
    fn signed_in(&self, Let { look, press, known }: Let) -> Answer {
        let cookies = vec![
            Cookie::Look.set(self.way, &String::from(look)),
            Cookie::Known.set(self.way, &String::from(known)),
            Cookie::Halfway.unset(self.way),
            Cookie::Joining.unset(self.way),
            Cookie::Trip.unset(self.way),
        ];
        Answer::at_door(&AtDoor::In { press }, cookies)
    }

    /// What the browser presses with and what it sends; else what it gets instead.
    fn pressed(&self, body: &[u8]) -> Result<Result<FromBrowser, Answer>, RequestError> {
        let pass = match self.press_pass()? {
            Ok(pass) => pass,
            Err(answer) => return Ok(Err(answer)),
        };
        let read =
            |text: &str| serde_json::from_slice(&URL_SAFE_NO_PAD.decode(text).ok()?).ok();
        let signed = match self.head.one(PRESS_SIGNED)?.map(read) {
            Some(None) => return Ok(Err(Answer::Without(NoAnswer::Unfit))),
            signed => signed.flatten(),
        };
        let Ok(sent) = serde_json::from_slice(body) else {
            return Ok(Err(Answer::Without(NoAnswer::Unfit)));
        };
        Ok(Ok(FromBrowser { pass, sent, signed }))
    }

    /// What the owner's passkey signs for the press that `body` holds, or that a click is enough.
    pub(crate) fn challenge(&self, body: &[u8]) -> Result<Answer, RequestError> {
        let ask = match self.pressed(body)? {
            Ok(ask) => ask,
            Err(answer) => return Ok(answer),
        };
        Ok(self
            .ask::<ChallengeRoute, _>(ask)
            .map_or_else(Answer::Without, |challenge| Answer::json(&challenge)))
    }

    /// Hands on what the owner pressed, and answers where that stands then. The daemon says whether the pass is good.
    pub(crate) fn press(&self, body: &[u8]) -> Result<Answer, RequestError> {
        let ask = match self.pressed(body)? {
            Ok(ask) => ask,
            Err(answer) => return Ok(answer),
        };
        Ok(
            match self.ask_within::<PressRoute, _>(ask, GITHUB_DEADLINE) {
                Ok(Some(became)) => Answer::json(&became),
                Ok(None) => Answer::Forbidden,
                Err(reason) => Answer::Without(reason),
            },
        )
    }
}

/// What a step at the door brought.
fn sent<T: DeserializeOwned>(body: &[u8]) -> Result<T, Stopped> {
    serde_json::from_slice(body).map_err(|_| Stopped::Without(NoAnswer::Unfit))
}

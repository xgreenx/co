//! The door as a browser meets it: it asks for a code, waits until it is let in, and then looks with one pass and presses
//! with another.

use std::net::IpAddr;

use co_core::At;
use co_core::daemon::{self, Daemon};
use co_messages::door::{BrowserLabel, EnterRoute, Entered, Knock, KnockRoute, Knocked, Look, LookRoute, Pass};
use co_messages::msg::press::routes::{FromBrowser, PressRoute};
use co_messages::word::{FileRoom, FileRoomRoute};
use co_watch::request::{RequestError, RequestHead};
use serde::{Deserialize, Serialize};

use crate::answer::Answer;
use crate::question::{DEADLINE, GITHUB_DEADLINE, NoAnswer};

/// The page of a browser that is not let in.
pub(crate) const PAGE: &str = "/door.html";

/// The cookie a browser looks with. Its prefix keeps every other host from setting it.
const COOKIE: &str = "__Host-look";

/// The header that carries the pass of a press. A browser adds it to no request by itself, and lets no other site's page
/// send it here.
const PRESS_PASS: &str = "press-pass";

/// How long a browser keeps the cookie: the longest that browsers allow. The daemon says how long it counts.
const COOKIE_LASTS_S: u32 = 400 * 24 * 60 * 60;

/// How a browser names itself in `Sec-CH-UA`, by a brand of its own. It counts before the `User-Agent`: Brave sends
/// Chrome's there, and Chrome sends any other that a tool sets.
const BRANDS: [(&str, &str); 2] = [("\"Brave\"", "Brave"), ("\"Google Chrome\"", "Chrome")];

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

/// Where a browser at the door stands, as its page reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum AtDoor {
    /// It shows a code, and waits.
    Code(Knocked),
    /// Nobody let it in yet.
    Waits {
        /// Until when its code can be typed.
        until: At,
    },
    /// It is let in, and looks with a cookie that no script reads.
    In {
        /// The name it was given.
        name: BrowserLabel,
        /// What it presses with.
        press: Pass,
    },
    /// Its code has run out.
    Gone,
}

/// What a request says of the browser that sent it.
trait Browser {
    /// What the browser calls itself.
    fn browser(&self) -> Result<Option<BrowserLabel>, RequestError>;
    /// The address of its device in the owner's network, as the proxy writes it.
    fn device(&self) -> Result<Option<BrowserLabel>, RequestError>;
}

impl Browser for RequestHead {
    fn browser(&self) -> Result<Option<BrowserLabel>, RequestError> {
        let agent = self.one("user-agent")?.unwrap_or_default();
        let brands = self.one("sec-ch-ua")?.unwrap_or_default();
        let of = |text: &str, words: &[(&str, &'static str)]| {
            words.iter().find(|(word, _)| text.contains(word)).map(|(_, is)| *is)
        };
        let name = of(brands, &BRANDS).or_else(|| of(agent, &NAMES)).unwrap_or("A browser");
        let label = format!("{name}, {}", of(agent, &SYSTEMS).unwrap_or("unknown system"));
        Ok(label.parse().ok())
    }

    fn device(&self) -> Result<Option<BrowserLabel>, RequestError> {
        let address = self
            .one("x-forwarded-for")?
            .and_then(|text| text.parse::<IpAddr>().ok());
        Ok(address.and_then(|address| address.to_string().parse().ok()))
    }
}

/// The daemon's door, for the browser of one request.
pub(crate) struct Door<'r> {
    pub(crate) head: &'r RequestHead,
    pub(crate) daemon: &'r dyn Daemon,
}

impl Door<'_> {
    /// Whether the browser is let in. `uses`: the owner loads the page, which keeps its browser let in.
    pub(crate) fn lets(&self, uses: bool) -> Result<Result<bool, NoAnswer>, RequestError> {
        let mut cookies = self.head.one("cookie")?.unwrap_or_default().split("; ");
        let pass = cookies.find_map(|cookie| cookie.strip_prefix(COOKIE)?.strip_prefix('='));
        let Some(pass) = pass.and_then(|pass| Pass::try_from(pass.to_owned()).ok()) else {
            return Ok(Ok(false));
        };
        let named = daemon::ask::<LookRoute>(self.daemon, &Look { pass, uses }, DEADLINE);
        Ok(named
            .map(|name| name.is_some())
            .map_err(|unanswered| NoAnswer::from(&unanswered)))
    }

    /// What a question of the browser gets in place of its answer; none for one that is let in.
    pub(crate) fn shut(&self) -> Result<Option<Answer>, RequestError> {
        Ok(match self.lets(false)? {
            Ok(true) => None,
            Ok(false) => Some(Answer::Forbidden),
            Err(reason) => Some(Answer::Without(reason)),
        })
    }

    /// Gives the browser a code to show.
    pub(crate) fn knock(&self) -> Result<Answer, RequestError> {
        let (Some(browser), Some(device)) = (self.head.browser()?, self.head.device()?) else {
            return Ok(Answer::Forbidden);
        };
        let knocked = daemon::ask::<KnockRoute>(self.daemon, &Knock { device, browser }, DEADLINE);
        Ok(knocked.map_or_else(
            |unanswered| Answer::Without(NoAnswer::from(&unanswered)),
            |knocked| Answer::at_door(&AtDoor::Code(knocked), None),
        ))
    }

    /// Where the browser stands that holds the pass in `body`; once it is let in, its answer sets the cookie.
    pub(crate) fn enter(&self, body: &[u8]) -> Answer {
        let Ok(pass) = serde_json::from_slice(body) else {
            return Answer::Without(NoAnswer::Unfit);
        };
        match daemon::ask::<EnterRoute>(self.daemon, &pass, DEADLINE) {
            Err(unanswered) => Answer::Without(NoAnswer::from(&unanswered)),
            Ok(Entered::Waits { until }) => Answer::at_door(&AtDoor::Waits { until }, None),
            Ok(Entered::Gone) => Answer::at_door(&AtDoor::Gone, None),
            Ok(Entered::In { name, look, press }) => {
                // Lax, for a link to the page from elsewhere: a strict cookie stays away on that first load.
                let cookie = format!(
                    "{COOKIE}={}; Path=/; Max-Age={COOKIE_LASTS_S}; Secure; HttpOnly; SameSite=Lax",
                    String::from(look)
                );
                Answer::at_door(&AtDoor::In { name, press }, Some(cookie))
            }
        }
    }

    /// What a browser gets that may not send a file now; none for one that may.
    pub(crate) fn sends(&self) -> Result<Option<Answer>, RequestError> {
        let pass = self.head.one(PRESS_PASS)?.unwrap_or_default();
        let Ok(pass) = Pass::try_from(pass.to_owned()) else {
            return Ok(Some(Answer::Forbidden));
        };
        Ok(match daemon::ask::<FileRoomRoute>(self.daemon, &pass, DEADLINE) {
            Ok(FileRoom::Free) => None,
            Ok(FileRoom::Full) => Some(Answer::Without(NoAnswer::NoRoom)),
            Ok(FileRoom::Stranger) => Some(Answer::Forbidden),
            Err(unanswered) => Some(Answer::Without(NoAnswer::from(&unanswered))),
        })
    }

    /// Hands on what the owner pressed, and answers where that stands then. The daemon says whether the pass is good.
    pub(crate) fn press(&self, body: &[u8]) -> Result<Answer, RequestError> {
        let pass = self.head.one(PRESS_PASS)?.unwrap_or_default();
        let Ok(pass) = Pass::try_from(pass.to_owned()) else {
            return Ok(Answer::Forbidden);
        };
        let Ok(sent) = serde_json::from_slice(body) else {
            return Ok(Answer::Without(NoAnswer::Unfit));
        };
        let became = daemon::ask::<PressRoute>(self.daemon, &FromBrowser { pass, sent }, GITHUB_DEADLINE);
        Ok(match became {
            Ok(Some(became)) => Answer::became(&became),
            Ok(None) => Answer::Forbidden,
            Err(unanswered) => {
                tracing::debug!(%unanswered, "co web: a press has no answer");
                Answer::Without(NoAnswer::from(&unanswered))
            }
        })
    }
}

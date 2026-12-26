//! Who vouches for the owner's accounts: where a browser goes to show one, and what the provider says when it is back.

use std::{
    collections::BTreeMap,
    fmt,
    fs::File,
    io::{
        self,
        Read as _,
    },
    net::IpAddr,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use base64::{
    Engine as _,
    engine::general_purpose::{
        STANDARD,
        URL_SAFE_NO_PAD,
    },
};
use co_core::{
    AccountNumber,
    Clock,
    Command,
    CommandRunner,
    EachWay,
    Env,
    Lenient,
    ProviderId,
    Replace as _,
    RunError,
    UrlWord,
    Way,
};
use co_shown::{
    Identity,
    Line,
    Provider,
    SiteName,
};
use co_sys::OwnFolder as _;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

use crate::door::{
    pass::Pass,
    turns::Turns,
};

/// Where the page takes a browser back that comes from a provider, whose name follows. Nothing else stands below it, so
/// no provider's name takes another address of the page.
pub const BACK: &str = "/door/back/";

/// How long a provider has for its answer.
const DEADLINE: Duration = Duration::from_secs(5);

/// How long `curl` has to end beyond that by itself.
const SLACK: Duration = Duration::from_secs(1);

/// The most bytes read of an answer.
const LONGEST: u64 = 64 * 1024;

/// The most bytes of a provider's secret, and of the reason it gives for a refusal.
const LONGEST_SECRET: usize = 1024;
const LONGEST_REASON: usize = 100;

/// Who may read or write a file beside its account.
const OTHERS: u32 = 0o077;

/// What the owner goes to a provider for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Errand {
    /// To sign in.
    SignIn,
    /// To put the account on the list, which shows the owner what the account is called.
    Join,
}

/// What a browser keeps, out of reach of any script, while it is at a provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trip {
    /// The provider.
    pub provider: ProviderId,
    /// What for.
    pub errand: Errand,
    /// What the address it comes back to repeats: another page can send no browser there.
    pub state: Pass,
    /// What the provider's answer repeats.
    pub nonce: Pass,
    /// What the code is worth nothing without.
    pub verifier: Pass,
}

/// A browser that goes to a provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leaves {
    /// Where it goes.
    pub address: String,
    /// What it keeps meanwhile.
    pub trip: Trip,
}

/// A browser that comes back from a provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Returns {
    /// What it kept.
    pub trip: Trip,
    /// The `state` of the address it came to.
    pub state: Pass,
    /// The `code` there.
    pub code: Code,
}

/// What a provider gives a browser for the page to change into the account's number. It prints as no more than its kind.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Code(String);

/// A text that is no code; it does not repeat the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error(
    "not a provider's code: 1 to {} visible ASCII characters",
    Code::LONGEST
)]
pub struct NotACode;

/// An account that its provider vouches for. [`Providers::account`] alone makes one.
///
/// ```compile_fail,E0451
/// let vouched = co_messages::door::Vouched {
///     account: serde_json::from_str("{}").expect("an account"),
///     called: None,
/// };
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vouched {
    account: Identity,
    called: Option<Line>,
}

impl Vouched {
    /// The account.
    pub fn account(&self) -> &Identity {
        &self.account
    }

    /// What the provider calls it, for the owner to know it by; none at a sign-in. It is kept nowhere.
    pub fn called(&self) -> Option<&Line> {
        self.called.as_ref()
    }
}

/// Why an account is not vouched for.
#[derive(Debug, Error)]
pub enum ProviderError {
    /// The settings name no such provider.
    #[error("the page's settings name no provider {0}")]
    Unknown(ProviderId),
    /// The browser left for another trip than the one it came back from.
    #[error("the browser came back from another sign-in than the one it left for")]
    State,
    /// The page has no address for whoever comes this way.
    #[error("the page has no address there")]
    Nowhere,
    /// The browser waits already, or too many others do.
    #[error(
        "too many sign-ins wait for an answer of their provider: try again in some seconds"
    )]
    Busy,
    /// The system gave no random bytes.
    #[error("no random bytes: {0}")]
    Undrawn(#[source] io::Error),
    /// The page's own secret at the provider is missing or no secret.
    #[error("the page's secret at {provider}: {source}")]
    Secret {
        /// The provider.
        provider: ProviderId,
        /// Why.
        source: io::Error,
    },
    /// The provider was not reached, or took too long.
    #[error("{provider} gave no answer: {source}")]
    Unreached {
        /// The provider.
        provider: ProviderId,
        /// Why.
        source: RunError,
    },
    /// The provider takes the code for no good one, or the page for none it knows.
    #[error("{provider} refused: {why:?}")]
    Refused {
        /// The provider.
        provider: ProviderId,
        /// The reason it gives.
        why: String,
    },
    /// The provider's answer has another shape.
    #[error("the answer of {0} does not read")]
    Unread(ProviderId),
    /// The provider's answer is about something else.
    #[error("the answer of {provider} has another {claim}")]
    Claim {
        /// The provider.
        provider: ProviderId,
        /// What is wrong in it.
        claim: Claim,
    },
}

/// What a provider's answer has to say beside the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// Who sends it.
    Issuer,
    /// Whom it is for.
    Audience,
    /// Until when it holds.
    Expiry,
    /// Which sign-in it is for.
    Nonce,
}

/// The providers of the settings, and how the daemon asks them.
pub struct Providers {
    /// Who they are.
    pub all: BTreeMap<ProviderId, Provider>,
    /// The page's host at each way in.
    pub hosts: EachWay<SiteName>,
    /// The folder with the page's secret at each provider, in a file of the provider's name that no other account reads.
    pub secrets: PathBuf,
    /// What runs `curl`.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// Who waits for its answer.
    pub turns: Turns,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

/// The page's secret at a provider. Nothing prints it.
pub struct PageSecret(String);

/// A text that is no provider's secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("no secret: it is one word of 1 to {LONGEST_SECRET} letters, digits and marks")]
pub struct NotASecret;

/// The answer to a code, a credential in it that nothing here prints.
#[derive(Deserialize)]
struct Token {
    id_token: Option<String>,
    error: Option<String>,
}

/// What an `id_token` says.
#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: Audience,
    exp: i64,
    nonce: Option<String>,
    sub: AccountNumber,
    #[serde(default)]
    email: Lenient<Line>,
    #[serde(default)]
    preferred_username: Lenient<Line>,
    #[serde(default)]
    name: Lenient<Line>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Code {
    const LONGEST: usize = 2048;
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(..)")
    }
}

impl FromStr for PageSecret {
    type Err = NotASecret;

    /// Without the space around it, which a copy often brings.
    fn from_str(text: &str) -> Result<PageSecret, NotASecret> {
        let text = text.trim();
        match (1..=LONGEST_SECRET).contains(&text.len())
            && text.bytes().all(|byte| byte.is_ascii_graphic())
        {
            true => Ok(PageSecret(text.to_owned())),
            false => Err(NotASecret),
        }
    }
}

impl PageSecret {
    /// Keeps it in `folder` as the page's secret at `provider`, where this account alone reads it.
    pub fn keep(&self, folder: &Path, provider: &ProviderId) -> io::Result<()> {
        folder.make_own()?;
        folder
            .join(provider.as_str())
            .replace_with(self.0.as_bytes())
    }

    /// The one that [`PageSecret::keep`] left in `folder`.
    fn kept(folder: &Path, provider: &ProviderId) -> io::Result<PageSecret> {
        let refused = |why: String| io::Error::new(io::ErrorKind::InvalidData, why);
        let file = File::open(folder.join(provider.as_str()))?;
        let found = file.metadata()?;
        if !found.is_file() || found.permissions().mode() & OTHERS != 0 {
            return Err(refused(
                "its file is not one that this account alone can read".to_owned(),
            ));
        }
        let mut text = String::new();
        // One byte more, so that a longer text is refused and not cut.
        file.take(LONGEST_SECRET as u64 + 1)
            .read_to_string(&mut text)?;
        text.parse()
            .map_err(|error: NotASecret| refused(error.to_string()))
    }
}

impl TryFrom<String> for Code {
    type Error = NotACode;

    fn try_from(text: String) -> Result<Code, NotACode> {
        match (1..=Code::LONGEST).contains(&text.len())
            && text.bytes().all(|byte| byte.is_ascii_graphic())
        {
            true => Ok(Code(text)),
            false => Err(NotACode),
        }
    }
}

impl From<Code> for String {
    fn from(code: Code) -> String {
        code.0
    }
}

impl fmt::Display for Claim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Claim::Issuer => "sender",
            Claim::Audience => "receiver",
            Claim::Expiry => "time: it holds no more",
            Claim::Nonce => "sign-in, or names none",
        })
    }
}

/// The fields of an address or a form.
struct Fields<'f>(&'f [(&'f str, &'f str)]);

impl fmt::Display for Fields<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, (name, value)) in self.0.iter().enumerate() {
            let and = if n == 0 { "" } else { "&" };
            write!(f, "{and}{name}={}", UrlWord(value))?;
        }
        Ok(())
    }
}

impl Providers {
    fn provider(&self, id: &ProviderId) -> Result<&Provider, ProviderError> {
        self.all
            .get(id)
            .ok_or_else(|| ProviderError::Unknown(id.clone()))
    }

    /// Where `provider` sends a browser back to that came by `way`, as it is written down there.
    pub fn back(&self, way: Way, provider: &ProviderId) -> Result<String, ProviderError> {
        let host = self.hosts.at(way).ok_or(ProviderError::Nowhere)?;
        Ok(format!("{}{BACK}{}", host.origin(), provider.as_str()))
    }

    /// Sends a browser that came by `way` to `provider`. Nothing is kept here of a browser that leaves.
    pub fn leave(
        &self,
        way: Way,
        id: &ProviderId,
        errand: Errand,
    ) -> Result<Leaves, ProviderError> {
        let provider = self.provider(id)?;
        let draw = || Pass::draw().map_err(ProviderError::Undrawn);
        let trip = Trip {
            provider: id.clone(),
            errand,
            state: draw()?,
            nonce: draw()?,
            verifier: draw()?,
        };
        let scope = match (errand, provider.shows) {
            (Errand::Join, Some(shows)) => format!("openid {}", shows.scope()),
            (Errand::Join, None) | (Errand::SignIn, _) => "openid".to_owned(),
        };
        let challenge =
            URL_SAFE_NO_PAD.encode(Sha256::digest(String::from(trip.verifier.clone())));
        let query = Fields(&[
            ("response_type", "code"),
            ("client_id", &provider.client),
            ("redirect_uri", &self.back(way, id)?),
            ("scope", &scope),
            ("state", &String::from(trip.state.clone())),
            ("nonce", &String::from(trip.nonce.clone())),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ])
        .to_string();
        Ok(Leaves {
            address: format!("{}?{query}", &*provider.authorize),
            trip,
        })
    }

    /// The account that the browser at `address`, which came by `way`, showed at its provider. The answer comes from the
    /// provider's own address over TLS, which vouches for it as its signature would.
    pub fn account(
        &self,
        way: Way,
        address: IpAddr,
        back: &Returns,
    ) -> Result<Vouched, ProviderError> {
        let Returns { trip, state, code } = back;
        let id = &trip.provider;
        let provider = self.provider(id)?;
        if trip.state != *state {
            return Err(ProviderError::State);
        }
        let secret = PageSecret::kept(&self.secrets, id).map_err(|source| {
            ProviderError::Secret {
                provider: id.clone(),
                source,
            }
        })?;
        let form = Fields(&[
            ("grant_type", "authorization_code"),
            ("code", &code.0),
            ("redirect_uri", &self.back(way, id)?),
            ("client_id", &provider.client),
            ("code_verifier", &String::from(trip.verifier.clone())),
        ])
        .to_string();
        let turn = self.turns.take(way, address).ok_or(ProviderError::Busy)?;
        let answer = self.asks(provider, &secret, &form).map_err(|source| {
            ProviderError::Unreached {
                provider: id.clone(),
                source,
            }
        })?;
        drop(turn);

        let unread = || ProviderError::Unread(id.clone());
        let token: Token = serde_json::from_slice(&answer).map_err(|_| unread())?;
        if let Some(why) = token.error {
            return Err(ProviderError::Refused {
                provider: id.clone(),
                why: why.chars().take(LONGEST_REASON).collect(),
            });
        }
        let claims =
            Claims::of(&token.id_token.ok_or_else(unread)?).ok_or_else(unread)?;
        if let Some(claim) = claims.wrong(provider, &trip.nonce, self.clock.now()) {
            return Err(ProviderError::Claim {
                provider: id.clone(),
                claim,
            });
        }
        let Claims {
            sub: number,
            email,
            preferred_username,
            name,
            ..
        } = claims;
        let called = [email, preferred_username, name]
            .into_iter()
            .find_map(Lenient::into_option);
        Ok(Vouched {
            account: Identity {
                provider: id.clone(),
                number,
            },
            called: called.filter(|_| trip.errand == Errand::Join),
        })
    }

    /// What `provider` answers to `form`. All of it but fixed words goes over standard input: every account of the
    /// machine reads a program's arguments. Each text in there is of letters, digits and marks that `curl` reads as they
    /// stand.
    fn asks(
        &self,
        provider: &Provider,
        PageSecret(secret): &PageSecret,
        form: &str,
    ) -> Result<Vec<u8>, RunError> {
        let client = UrlWord(&provider.client);
        let login = STANDARD.encode(format!("{client}:{}", UrlWord(secret)));
        let input = format!(
            "url = \"{}\"\nheader = \"Authorization: Basic {login}\"\ndata = \"{form}\"\n",
            &*provider.token
        );
        let seconds = DEADLINE.as_secs().to_string();
        // `-q` first, or curl reads the account's own settings.
        let curl = [
            "/usr/bin/curl",
            "-q",
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--noproxy",
            "*",
        ];
        let bounds = ["--max-time", &seconds, "--config", "-"];
        let command = Command::new(
            curl.into_iter().chain(bounds).map(str::to_owned),
            DEADLINE + SLACK,
        )
        .env(Env::default())
        .input(input)
        .guest(LONGEST);
        Ok(self.runner.run(&command)?.checked()?.stdout)
    }
}

impl Claims {
    /// What `token` says; none for a text of another shape.
    fn of(token: &str) -> Option<Claims> {
        let mut parts = token.split('.');
        let (Some(_), Some(claims), Some(_), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).ok()?).ok()
    }

    /// What in it is not of `provider`, this page, this sign-in and `now`.
    fn wrong(&self, provider: &Provider, nonce: &Pass, now: Timestamp) -> Option<Claim> {
        let ours = match &self.aud {
            Audience::One(client) => **client == *provider.client,
            Audience::Many(clients) => {
                matches!(clients.as_slice(), [client] if **client == *provider.client)
            }
        };
        let same = match &self.nonce {
            Some(sent) => *sent == String::from(nonce.clone()),
            None => !provider.nonce,
        };
        match () {
            () if *self.iss != *provider.issuer => Some(Claim::Issuer),
            () if !ours => Some(Claim::Audience),
            () if self.exp <= now.as_second() => Some(Claim::Expiry),
            () if !same => Some(Claim::Nonce),
            () => None,
        }
    }
}

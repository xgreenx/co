//! `[site.sign_in]` of `page.toml`: how many proofs the owner shows at the page's door, and who can vouch for them.

use std::collections::BTreeMap;
use std::ops::Deref;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::config::{SiteError, SiteName};
use crate::ids::{AccountNumber, ProviderId};
use crate::line::Line;

/// How the owner signs in at the page.
///
/// A proof is an account at one of the providers, or a passkey. Two proofs count as two only when they are of different
/// kinds: each provider is one kind, and passkeys are one more.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct SignIn {
    /// How many proofs a browser shows that never signed in before.
    pub new: usize,
    /// How many a browser shows that did.
    pub known: usize,
    /// Who vouches for an account, by the name that the page's addresses and the list of proofs use.
    pub providers: BTreeMap<ProviderId, Provider>,
    /// The page's host for whoever comes over the internet, with its port; without one, nobody comes in that way.
    pub internet: Option<SiteName>,
}

/// `[site.sign_in]` as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    new: usize,
    known: usize,
    #[serde(default)]
    providers: BTreeMap<ProviderId, Provider>,
    internet: Option<SiteName>,
}

/// Who vouches for an account, over OpenID Connect.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    /// What its button says.
    pub name: Line,
    /// Whom its answers name as their sender.
    pub issuer: HttpsAddress,
    /// Where the browser goes to sign in.
    pub authorize: HttpsAddress,
    /// Where the code that the browser brings back is changed for the account.
    pub token: HttpsAddress,
    /// The number the page's application has there. It is public.
    pub client: SiteName,
    /// What the owner sees of a new account before it joins the list; its number alone without.
    pub shows: Option<Shows>,
    /// Whether its answer repeats the page's own number for this one sign-in. A missing one is refused, unless this says
    /// that the provider sends none.
    #[serde(default = "sent")]
    pub nonce: bool,
}

/// What a provider tells of an account beside its number, once the page asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shows {
    /// Its address.
    Email,
    /// Its handle or its name.
    Profile,
}

impl Shows {
    /// The scope that asks for it.
    pub fn scope(self) -> &'static str {
        match self {
            Shows::Email => "email",
            Shows::Profile => "profile",
        }
    }
}

const fn sent() -> bool {
    true
}

/// Somebody's account at a provider.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    /// Who vouches for it.
    pub provider: ProviderId,
    /// Its number there, which stays the same when its address or its handle changes.
    pub number: AccountNumber,
}

/// An address at a provider: `https://`, a host and a path, with no login, query or fragment in it, and nothing that a
/// quoted text or a header would read otherwise.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct HttpsAddress(String);

impl TryFrom<Written> for SignIn {
    type Error = SiteError;

    /// Without a proof each browser would come in, and with more than there are kinds none would.
    fn try_from(written: Written) -> Result<SignIn, SiteError> {
        let Written {
            new,
            known,
            providers,
            internet,
        } = written;
        let kinds = providers.len() + 1;
        match 1 <= known && known <= new && new <= kinds {
            true => Ok(SignIn {
                new,
                known,
                providers,
                internet,
            }),
            false => Err(SiteError::Proofs { new, known, kinds }),
        }
    }
}

impl FromStr for HttpsAddress {
    type Err = SiteError;

    fn from_str(text: &str) -> Result<HttpsAddress, SiteError> {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~/:%".contains(&byte);
        let rest = text.strip_prefix("https://");
        match rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphanumeric()) && rest.bytes().all(plain))
        {
            true => Ok(HttpsAddress(text.to_owned())),
            false => Err(SiteError::Address(text.to_owned())),
        }
    }
}

impl TryFrom<String> for HttpsAddress {
    type Error = SiteError;

    fn try_from(text: String) -> Result<HttpsAddress, SiteError> {
        text.parse()
    }
}

impl Deref for HttpsAddress {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

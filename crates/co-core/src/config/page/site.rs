//! `[site]` of `page.toml`: the address of the owner's page, its owner, and how the proxy before it names both.

use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

use serde::Deserialize;

use crate::EachWay;
use crate::config::SignIn;

/// Where the owner's page stands, and the headers by which its proxy says who asks for what address.
///
/// The proxy writes each of these headers itself, whatever the sender put there.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    /// The page's host in the owner's own network, as a browser sends it, with its port where the address has one.
    pub host: SiteName,
    /// The owner's login, as the proxy writes it.
    pub owner: SiteName,
    /// The header with the host the browser asked for: `Host`, or another where the proxy writes its own name there.
    pub asked: HeaderName,
    /// The header with the sender's login.
    pub login: HeaderName,
    /// The header that only a request from the open internet carries.
    pub outside: HeaderName,
    /// How the owner signs in; none for a page that nobody opens.
    pub sign_in: Option<SignIn>,
}

impl Site {
    /// The page's host at each way in.
    pub fn hosts(&self) -> EachWay<SiteName> {
        EachWay {
            inside: self.host.clone(),
            internet: self.sign_in.as_ref().and_then(|sign_in| sign_in.internet.clone()),
        }
    }
}

/// A host or a login: visible ASCII with no `/`, never empty.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct SiteName(String);

/// A header's name as HTTP allows it, never empty. A name that no header can have would never be found, and what it
/// guards against would pass.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct HeaderName(String);

/// Why a text of `[site]` is refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SiteError {
    /// It is no host and no login.
    #[error("{0:?} is no host or login: write it without spaces and without https://")]
    Name(String),
    /// It is no header's name.
    #[error("{0:?} is no header's name")]
    Header(String),
    /// It is no address of a provider.
    #[error("{0:?} is no address: write https://, the host and the path, without a login, a query or a fragment")]
    Address(String),
    /// The numbers of proofs let everybody in, or nobody.
    #[error(
        "a new browser shows {new} proofs and a known one {known}: a known one shows at least 1, a new one at least as \
         many, and there are {kinds} kinds, passkeys and each provider"
    )]
    Proofs {
        /// How many a new browser shows.
        new: usize,
        /// How many a known one shows.
        known: usize,
        /// How many kinds there are.
        kinds: usize,
    },
}

impl FromStr for SiteName {
    type Err = SiteError;

    fn from_str(text: &str) -> Result<SiteName, SiteError> {
        let fits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'/');
        match fits {
            true => Ok(SiteName(text.to_owned())),
            false => Err(SiteError::Name(text.to_owned())),
        }
    }
}

impl FromStr for HeaderName {
    type Err = SiteError;

    fn from_str(text: &str) -> Result<HeaderName, SiteError> {
        let token = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
        match !text.is_empty() && text.bytes().all(token) {
            true => Ok(HeaderName(text.to_owned())),
            false => Err(SiteError::Header(text.to_owned())),
        }
    }
}

impl TryFrom<String> for SiteName {
    type Error = SiteError;

    fn try_from(text: String) -> Result<SiteName, SiteError> {
        text.parse()
    }
}

impl TryFrom<String> for HeaderName {
    type Error = SiteError;

    fn try_from(text: String) -> Result<HeaderName, SiteError> {
        text.parse()
    }
}

impl Deref for SiteName {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl Deref for HeaderName {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SiteName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

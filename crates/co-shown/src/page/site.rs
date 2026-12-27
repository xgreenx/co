//! `[site]` of `page.toml`: the address of the owner's page, its owner, and how the proxy before it names both.

use std::ops::Deref;

use co_core::{
    Build,
    CommandRunner,
    ConfigError,
    EachWay,
    Refusal,
    checked_text,
};
use serde::Deserialize;

use crate::page::{
    FILE,
    PageFile,
    SignIn,
};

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
    /// The site as `page.toml` says; none where it says nothing of it.
    pub fn of(build: &Build) -> Result<Option<Site>, ConfigError> {
        Ok(PageFile::of(build)?.site)
    }

    /// [`Site::of`] as origin's main last held `page.toml`: a line of the working tree alone names nobody who vouches
    /// for the owner.
    pub fn on_main(
        build: &Build,
        runner: &dyn CommandRunner,
    ) -> Result<Option<Site>, Refusal> {
        Ok(build.read_on_main::<PageFile>(FILE, runner)?.site)
    }

    /// The page's host at each way in.
    pub fn hosts(&self) -> EachWay<SiteName> {
        EachWay {
            inside: self.host.clone(),
            internet: self
                .sign_in
                .as_ref()
                .and_then(|sign_in| sign_in.internet.clone()),
        }
    }
}

/// The headers that the proxy before the page writes, by the proxy's own documents. They stand apart from [`Site`], which
/// says what the page reads: a name spelt wrongly there shows once the page is asked with these.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProxyHeaders {
    /// The one with the host the browser asked for.
    pub asked: HeaderName,
    /// The one with the sender's login.
    pub login: HeaderName,
    /// The one that only a request from the open internet carries.
    pub outside: HeaderName,
}

impl ProxyHeaders {
    /// Those `page.toml` names; none where it names none.
    pub fn of(build: &Build) -> Result<Option<ProxyHeaders>, ConfigError> {
        Ok(PageFile::of(build)?.proxy)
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
    #[error(
        "{0:?} is no address: write https://, the host and the path, without a login, a query or a fragment"
    )]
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

checked_text!(
    SiteName,
    |text| !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'/'),
    SiteError,
    SiteError::Name
);

checked_text!(
    HeaderName,
    |text| {
        let token =
            |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
        !text.is_empty() && text.bytes().all(token)
    },
    SiteError,
    SiteError::Header
);

impl SiteName {
    /// The name without its port.
    pub fn name(&self) -> &str {
        self.0.split_once(':').map_or(&self.0, |(name, _)| name)
    }

    /// The origin of a page at this host, as a browser names it. Browsers hold plain `http` to a `localhost` name as safe
    /// as `https` elsewhere, since such a request never leaves the machine.
    pub fn origin(&self) -> String {
        let name = self.name().to_ascii_lowercase();
        let here = name == "localhost" || name.ends_with(".localhost");
        format!("{}://{}", if here { "http" } else { "https" }, self.0)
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

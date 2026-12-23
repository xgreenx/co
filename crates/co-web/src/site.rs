//! Where the page stands, and which requests are the owner's.

use co_watch::request::{RequestError, RequestHead};

/// The page's address, its owner, and the proxy that brings the requests.
#[derive(Clone, Debug)]
pub struct Site {
    /// The page's host as a browser sends it, with its port where the address has one.
    pub host: String,
    /// The owner's login, as the proxy writes it.
    pub owner: String,
    /// The proxy.
    pub proxy: Proxy,
}

/// The headers by which a proxy says who sends a request. It writes them itself, whatever the sender put there.
#[derive(Clone, Debug)]
pub struct Proxy {
    /// The header with the sender's login.
    pub login: String,
    /// The header that only a request from the open internet carries.
    pub outside: String,
}

impl Site {
    /// Whether the request is for this page and the proxy names its owner, inside the owner's own network.
    ///
    /// A name of a stranger's that leads here would make the stranger's page one of this origin, so another `Host` is
    /// not admitted.
    pub(crate) fn admits(&self, head: &RequestHead) -> Result<bool, RequestError> {
        let is = |given: Option<&str>, own: &str| given.is_some_and(|given| given.eq_ignore_ascii_case(own));
        Ok(is(head.one("host")?, &self.host)
            && is(head.one(&self.proxy.login)?, &self.owner)
            && head.one(&self.proxy.outside)?.is_none())
    }

    /// Whether a page of this site sent the request. A browser says both on a `POST`, so one without either is not.
    pub(crate) fn sent(&self, head: &RequestHead) -> Result<bool, RequestError> {
        let from = head.one("origin")?.and_then(|origin| origin.strip_prefix("https://"));
        Ok(from.is_some_and(|host| host.eq_ignore_ascii_case(&self.host))
            && head.one("sec-fetch-site")? == Some("same-origin"))
    }
}

//! Which requests are the owner's.

use co_core::Site;
use co_watch::request::{RequestError, RequestHead};

/// What the page's site takes.
pub(crate) trait Admits {
    /// Whether the request is for this page and the proxy names its owner, inside the owner's own network.
    ///
    /// A name of a stranger's that leads here would make the stranger's page one of this origin, so a request for
    /// another host is not admitted.
    fn admits(&self, head: &RequestHead) -> Result<bool, RequestError>;

    /// Whether a page of this site sent the request. A browser says both on a `POST`, so one without either is not.
    fn sent(&self, head: &RequestHead) -> Result<bool, RequestError>;
}

impl Admits for Site {
    fn admits(&self, head: &RequestHead) -> Result<bool, RequestError> {
        let is = |given: Option<&str>, own: &str| given.is_some_and(|given| given.eq_ignore_ascii_case(own));
        Ok(is(head.one(&self.asked)?, &self.host)
            && is(head.one(&self.login)?, &self.owner)
            && head.one(&self.outside)?.is_none())
    }

    fn sent(&self, head: &RequestHead) -> Result<bool, RequestError> {
        let from = head.one("origin")?.and_then(|origin| origin.strip_prefix("https://"));
        Ok(from.is_some_and(|host| host.eq_ignore_ascii_case(&self.host))
            && head.one("sec-fetch-site")? == Some("same-origin"))
    }
}

//! Which requests are the owner's.

use co_core::Way;
use co_shown::Site;
use co_watch::request::{
    RequestError,
    RequestHead,
};

/// What the page's site takes.
pub(crate) trait Admits {
    /// Whether a request that came by `way` is for this page. In the owner's own network the proxy has to name its owner;
    /// whoever comes over the internet is a stranger until signed in, whatever the request says.
    ///
    /// A name of a stranger's that leads here would make the stranger's page one of this origin, so a request for
    /// another host is not admitted.
    fn admits(&self, way: Way, head: &RequestHead) -> Result<bool, RequestError>;

    /// Whether a page of this site sent the request that came by `way`. A browser says both on a `POST`, so one without either is not.
    fn sent(&self, way: Way, head: &RequestHead) -> Result<bool, RequestError>;
}

impl Admits for Site {
    fn admits(&self, way: Way, head: &RequestHead) -> Result<bool, RequestError> {
        let is = |given: Option<&str>, own: &str| {
            given.is_some_and(|given| given.eq_ignore_ascii_case(own))
        };
        let hosts = self.hosts();
        let asked = head.one(&self.asked)?;
        Ok(hosts.at(way).is_some_and(|host| is(asked, host))
            && match way {
                Way::Inside => {
                    is(head.one(&self.login)?, &self.owner)
                        && head.one(&self.outside)?.is_none()
                }
                Way::Internet => true,
            })
    }

    fn sent(&self, way: Way, head: &RequestHead) -> Result<bool, RequestError> {
        let from = head.one("origin")?;
        let hosts = self.hosts();
        Ok(from
            .zip(hosts.at(way))
            .is_some_and(|(from, host)| from.eq_ignore_ascii_case(&host.origin()))
            && head.one("sec-fetch-site")? == Some("same-origin"))
    }
}

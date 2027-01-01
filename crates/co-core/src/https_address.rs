//! An address that is read over https.

use std::ops::Deref;

use serde::Deserialize;

use crate::checked_text;

/// `https://`, a host and a path, with no login, query or fragment in it, and nothing that a quoted text or a header
/// would read otherwise.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct HttpsAddress(String);

/// The text is no such address.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{0:?} is no address: write https://, the host and the path, without a login, a query or a fragment"
)]
pub struct NoHttpsAddress(String);

checked_text!(
    HttpsAddress,
    |text| {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~/:%".contains(&byte);
        let rest = text.strip_prefix("https://");
        rest.is_some_and(|rest| {
            rest.starts_with(|c: char| c.is_ascii_alphanumeric())
                && rest.bytes().all(plain)
        })
    },
    NoHttpsAddress,
    NoHttpsAddress
);

impl Deref for HttpsAddress {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl HttpsAddress {
    /// The address that a page here means by `named`; none where it is on another host or no such address.
    pub fn beside(&self, named: &str) -> Option<HttpsAddress> {
        const SCHEME: &str = "https://";
        let rest = self.strip_prefix(SCHEME)?;
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = format!("{SCHEME}{host}/");
        let address = if named.starts_with(&host) {
            named.to_owned()
        } else if named.contains("//") {
            return None;
        } else if let Some(top) = named.strip_prefix('/') {
            format!("{host}{top}")
        } else {
            let folder = path.rfind('/').map_or("", |end| &path[..=end]);
            format!("{host}{folder}{named}")
        };
        address.parse().ok()
    }
}

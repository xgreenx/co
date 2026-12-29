//! The commit that a site was built from, as its own scripts name it.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        LazyLock,
    },
    time::Duration,
};

use co_command::curl::CurlCall;
use co_core::{
    CommandRunner,
    Env,
    HttpsAddress,
    RunError,
    Sha,
    pattern,
};
use regex::Regex;

/// How long one file of a site may take.
const FILE: Duration = Duration::from_secs(10);
/// How long all of a site's scripts may take past [`FILE`].
const REST: Duration = Duration::from_secs(20);
/// The most bytes of one file.
const LARGEST: u64 = 10_000_000;

/// A script that a page names, by the attribute of a tag.
static SCRIPT: LazyLock<Regex> =
    pattern!(r#"\b(?:src|href)\s*=\s*["']?([^"'\s>]+\.m?js)(?:["'\s>]|$)"#);
/// A whole commit id. A longer number, such as an account's `0x` address, holds none.
static COMMIT: LazyLock<Regex> = pattern!(r"\b[0-9a-f]{40}\b");

/// Why a site does not tell what it was built from.
#[derive(Debug, thiserror::Error)]
pub enum SiteUnread {
    /// curl did not run to its end.
    #[error("{site}: {source}")]
    Curl {
        /// The site's page.
        site: HttpsAddress,
        /// Why.
        source: RunError,
    },
    /// The page or one of its scripts did not come.
    #[error("{site} does not read: {said}")]
    Refused {
        /// The site's page.
        site: HttpsAddress,
        /// What curl said.
        said: String,
    },
}

/// Reads sites as any visitor does, without a sign-in.
#[derive(Clone)]
pub struct Sites {
    /// What curl runs with.
    pub env: Env,
    /// What runs it.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
}

impl Sites {
    /// Each whole commit id that the page `site` holds, or a script of the same host that it names.
    pub fn commits(&self, site: &HttpsAddress) -> Result<BTreeSet<Sha>, SiteUnread> {
        let page = self.read(site, &BTreeSet::from([site.clone()]))?;
        let scripts: BTreeSet<HttpsAddress> = SCRIPT
            .captures_iter(&page)
            .filter_map(|named| beside(site, &named[1]))
            .collect();
        let scripts = match scripts.is_empty() {
            true => String::new(),
            false => self.read(site, &scripts)?,
        };
        let ids = COMMIT.find_iter(&page).chain(COMMIT.find_iter(&scripts));
        Ok(ids.filter_map(|id| id.as_str().parse().ok()).collect())
    }

    /// The texts at `files`, which are of `site`, one after another over one connection; refused where one is missing.
    fn read(
        &self,
        site: &HttpsAddress,
        files: &BTreeSet<HttpsAddress>,
    ) -> Result<String, SiteUnread> {
        let mut files = files.iter();
        let first = files.next().unwrap_or(site);
        let call = CurlCall::to(first, FILE)
            .flag("fail")
            .flag("fail-early")
            .text("proto", "=https")
            .number("max-filesize", LARGEST)
            .text("write-out", "\\n");
        let call = files.fold(call, |call, file| call.text("url", file));
        let command = call.command(REST).env(self.env.clone());
        let done = self
            .runner
            .run(&command)
            .map_err(|source| SiteUnread::Curl {
                site: site.clone(),
                source,
            })?;
        match done.succeeded() {
            true => Ok(String::from_utf8_lossy(&done.stdout).into_owned()),
            false => Err(SiteUnread::Refused {
                site: site.clone(),
                said: done.said(),
            }),
        }
    }
}

/// The address of `named`, as the page `site` names it; none where it is on another host.
fn beside(site: &HttpsAddress, named: &str) -> Option<HttpsAddress> {
    const SCHEME: &str = "https://";
    let rest = site.strip_prefix(SCHEME)?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = format!("{SCHEME}{host}/");
    let address = if named.starts_with(&host) {
        named.to_owned()
    } else if named.contains("//") {
        return None;
    } else if let Some(top) = named.strip_prefix('/') {
        format!("{host}{top}")
    } else {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let slash = if folder.is_empty() { "" } else { "/" };
        format!("{host}{folder}{slash}{named}")
    };
    address.parse().ok()
}

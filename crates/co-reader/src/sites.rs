//! The addresses of our own sites, which an answer may name.

use std::{
    collections::BTreeSet,
    sync::LazyLock,
};

use co_core::pattern;
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

/// What an address begins with.
const HTTPS: &str = "https://";
/// The marks of a sentence that may stand behind an address, those of Chinese and Japanese too.
const MARKS: [char; 15] = [
    '.', ',', ';', ':', '!', '?', ')', '。', '，', '、', '；', '：', '！', '？', '）',
];
/// The word that stands for a site in what is still to be judged.
const PLAIN: &str = "site";
/// The address of a site itself. The last part of its host begins with a letter, which no machine's number does.
static SITE: LazyLock<Regex> = pattern!(
    r"^https://(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z](?:[a-z0-9-]*[a-z0-9])?$"
);

/// What stands behind a host where a page, a query or a port is named, after the full stop that may end a host and the marks
/// of Markdown. White space before it hides nothing: a program may join the two. A `?` with no letter or digit after it ends
/// a sentence, a `/` between spaces parts two words, and a `#` with no letter behind a space counts something.
static PAGE: LazyLock<Regex> = pattern!(
    r"^[.*_~]*(?::\d|[/\\\x{2044}\x{2215}\x{29F8}]|[?#]\S*[\p{L}\p{N}]|\s+(?:[/\\\x{2044}\x{2215}\x{29F8}?]\S*[\p{L}\p{N}]|#\S*\p{L}))"
);

/// The addresses of our own sites that a text may name. The listed addresses leave, no page of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "BTreeSet<String>", into = "BTreeSet<String>")]
pub struct OwnSites {
    listed: BTreeSet<String>,
    /// The repositories, `owner/name` in small letters, that may be named as one of them is.
    repositories: BTreeSet<String>,
}

/// An address in the list of our sites that is more or less than a site's.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{0:?} is no address of a site: write https:// and its host in small letters, with nothing behind it"
)]
pub struct NoSite(String);

impl TryFrom<BTreeSet<String>> for OwnSites {
    type Error = NoSite;

    fn try_from(sites: BTreeSet<String>) -> Result<OwnSites, NoSite> {
        match sites.iter().find(|site| !SITE.is_match(site)) {
            Some(site) => Err(NoSite(site.clone())),
            None => Ok(OwnSites {
                listed: sites,
                repositories: BTreeSet::new(),
            }),
        }
    }
}

impl From<OwnSites> for BTreeSet<String> {
    fn from(sites: OwnSites) -> BTreeSet<String> {
        sites.listed
    }
}

impl OwnSites {
    /// The same beside `repositories`, a path in one of which is no page of a site.
    #[must_use]
    pub fn beside<'r>(
        &self,
        repositories: impl IntoIterator<Item = &'r str>,
    ) -> OwnSites {
        let repositories = repositories.into_iter().map(str::to_lowercase);
        OwnSites {
            listed: self.listed.clone(),
            repositories: repositories.collect(),
        }
    }

    /// `text` with a plain word in the place of each of them, written whole or as its host alone, so that an `@` before one
    /// still has a name behind it. One counts as a word of its own, in brackets or before the marks that end a sentence:
    /// with anything else around it, a reader or their program may take it for another address.
    pub(crate) fn taken_out(&self, text: &str) -> String {
        text.split_inclusive(|c: char| c.is_ascii_whitespace())
            .map(|word| {
                let opened = word.trim_start_matches('(');
                let site = opened
                    .trim_end_matches(|c: char| c.is_ascii_whitespace())
                    .trim_end_matches(MARKS);
                match self.names(site) {
                    true => {
                        let ahead = &word[..word.len() - opened.len()];
                        format!("{ahead}{PLAIN}{}", &opened[site.len()..])
                    }
                    false => word.to_owned(),
                }
            })
            .collect()
    }

    /// Whether `text`, a folded one, names a page of one of them, with `https://` or without. The end of another host, such
    /// as `beta.` before one, makes it that host's page, and the owner and a `/` before one the repository of that name.
    pub(crate) fn have_a_page_in(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        self.listed
            .iter()
            .filter_map(|site| site.strip_prefix(HTTPS))
            .any(|host| {
                text.match_indices(host).any(|(start, _)| {
                    let ahead = &text[..start];
                    let marks = ['.', '-', '_'];
                    let another = ahead
                        .trim_end_matches(marks)
                        .ends_with(char::is_alphanumeric);
                    let is_repository = ahead.strip_suffix('/').is_some_and(|ahead| {
                        let owned = |c: char| c.is_alphanumeric() || marks.contains(&c);
                        let owner = &ahead[ahead.trim_end_matches(owned).len()..];
                        let owner = owner.trim_start_matches(marks);
                        self.repositories.contains(&format!("{owner}/{host}"))
                    });
                    !another
                        && !is_repository
                        && PAGE.is_match(&text[start + host.len()..])
                })
            })
    }

    /// Whether `word` is one of them, or the host of one, of which something may be said to be its own.
    fn names(&self, word: &str) -> bool {
        let host = word.strip_suffix("'s").or(word.strip_suffix("\u{2019}s"));
        let host = host.unwrap_or(word);
        self.listed.contains(word) || self.listed.contains(&format!("{HTTPS}{host}"))
    }
}

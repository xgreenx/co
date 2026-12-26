//! A pull request or an issue that a reply names by its number alone.

use std::sync::LazyLock;

use co_core::pattern;
use regex::Regex;

/// Code in a reply: a fenced block or a span.
static CODE: LazyLock<Regex> = pattern!(r"(?s)```.*?```|`[^`\n]*`");
/// A pull request's or issue's number in a link.
static LINKED: LazyLock<Regex> = pattern!(r"/(?:pull|issues)/(\d+)");
/// A link, with its text when it is Markdown's.
static LINK: LazyLock<Regex> = pattern!(r"\[[^\]]*\]\([^)]*\)|https?://\S+");
/// A pull request or issue named by its number alone: `#123`, or `PR 45`.
static NUMBER: LazyLock<Regex> = pattern!(
    r"(?:^|[^\w/&\[#-])(#(\d{3,5}))\b|\b((?:PRs?|[Pp]ull requests?|[Ii]ssues?) #?(\d{2,5}))\b"
);

/// The first pull request or issue a reply names by its number alone, as the reply writes it. A number the reply links
/// somewhere, and one in code, is not bare.
pub(crate) struct BareNumber(pub(crate) String);

impl BareNumber {
    /// The one in `reply`; none when every number has its link.
    pub(crate) fn of(reply: &str) -> Option<BareNumber> {
        let words = CODE.replace_all(reply, " ");
        let linked: Vec<&str> = LINKED
            .captures_iter(&words)
            .filter_map(|found| found.get(1))
            .map(|number| number.as_str())
            .collect();
        let plain = LINK.replace_all(&words, " ");
        NUMBER.captures_iter(&plain).find_map(|found| {
            let (named, number) = found
                .get(1)
                .zip(found.get(2))
                .or(found.get(3).zip(found.get(4)))?;
            (!linked.contains(&number.as_str()))
                .then(|| BareNumber(named.as_str().to_owned()))
        })
    }
}

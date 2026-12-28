//! Which gh calls approve a pull request, and which one.

use std::{
    fs::File,
    io::Read,
    sync::LazyLock,
};

use co_core::{
    PullRequestRef,
    pattern,
};
use percent_encoding::percent_decode_str;
use regex::Regex;

use super::{
    Expanded,
    GhCall,
    Shim,
    ShimEnv,
    ShimError,
    flags::Flags,
};
use crate::args::GhArgs;

/// What GraphQL calls a review that may approve, given at once or once it is written.
const REVIEWS: [&str; 2] = ["addPullRequestReview", "submitPullRequestReview"];

/// GitHub's word for an approval, as a word of its own.
static APPROVE: LazyLock<Regex> = pattern!(r"\bAPPROVE\b");

/// The routes that give a review of a pull request, at once or once it is written, whatever names the repository.
static REVIEW_ROUTE: LazyLock<Regex> = pattern!(
    r"(?i)^(?:repos/([^/]+/[^/]+)|repositories/[^/]+)/pulls/([^/]+)/reviews(?:/[^/]+/events)?$"
);

/// The flags of `gh pr review` that take a value, and their short forms.
const VALUED: [&str; 3] = ["--body", "--body-file", "--repo"];
const VALUED_SHORT: &str = "bFR";

/// A gh call that approves a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Approving {
    /// The one that the call names by its link, or by its number and repository.
    Of(PullRequestRef),
    /// One that the call does not tell: that of a branch or of the folder, or one that GraphQL names by an id.
    Untold,
}

impl Approving {
    /// The one `number` of `repo`.
    fn numbered(repo: &str, number: &str) -> Approving {
        let number = number.strip_prefix('#').unwrap_or(number);
        let told = GhCall::named(repo).zip(number.parse().ok());
        told.map_or(Approving::Untold, |(repo, number)| {
            Approving::Of(PullRequestRef { repo, number })
        })
    }
}

impl Shim<'_> {
    /// What `args` approve, an alias read as what it runs; none for every other call. Beside it stands the standard
    /// input for gh, which a `gh api` call is read from unless `input` holds it.
    pub fn approving(
        &self,
        args: &[String],
        input: Option<File>,
        stdin: &mut impl Read,
    ) -> Result<(Option<Approving>, Option<File>), ShimError> {
        let Expanded::Args(args) = self.expand_gh(args)? else {
            return Ok((None, input));
        };
        let call = GhCall::of(&args)?;
        if call.command() == Some("pr") && call.verb() == Some("review") {
            return Ok((self.approves_by_review(call)?, input));
        }
        let route = call.write_route();
        let reviewed = route.as_deref().and_then(|at| REVIEW_ROUTE.captures(at));
        if reviewed.is_none() && !call.graphql() {
            return Ok((None, input));
        }
        let (sent, input) = self.sent(call, input, stdin)?;
        let sent = String::from_utf8_lossy(&sent);
        let approving = match reviewed {
            Some(route) => {
                // A field, a text of a JSON body, or a part of a query or a form.
                let sent = percent_decode_str(&sent).decode_utf8_lossy();
                let approves = sent.split(['\n', '?', '&']).any(|said| {
                    let value = said.rsplit_once('=').map_or(said, |(_, value)| value);
                    value.trim().eq_ignore_ascii_case("APPROVE")
                });
                approves.then(|| match route.get(1) {
                    Some(repo) => Approving::numbered(repo.as_str(), &route[2]),
                    None => Approving::Untold,
                })
            }
            None => {
                let reviews = REVIEWS.iter().any(|name| sent.contains(name));
                (reviews && APPROVE.is_match(&sent)).then_some(Approving::Untold)
            }
        };
        Ok((approving, input))
    }

    /// What `call`, a `gh pr review`, approves.
    fn approves_by_review(
        &self,
        call: GhCall<'_>,
    ) -> Result<Option<Approving>, ShimError> {
        let (before, words) = call.around_verb();
        let flags = Flags {
            words,
            valued: &VALUED,
            valued_short: VALUED_SHORT,
        };
        if flags.has("--help", Some('h')) || !flags.has("--approve", Some('a')) {
            return Ok(None);
        }
        let Some(named) = flags.first_word() else {
            return Ok(Some(Approving::Untold));
        };
        // gh takes a link's repository whatever `-R` says.
        if named.contains("://") {
            // gh reads the link that the word begins with.
            let linked = PullRequestRef::linked(named).next().filter(|pr| {
                let link = pr.to_string();
                let begins = named.get(..link.len());
                begins.is_some_and(|begins| begins.eq_ignore_ascii_case(&link))
            });
            return Ok(Some(linked.map_or(Approving::Untold, Approving::Of)));
        }
        let repo = flags
            .value("--repo", 'R')
            .map(str::to_owned)
            .or_else(|| GhArgs::of(before).repo)
            .or_else(|| self.env.set("GH_REPO"));
        let repo = match repo {
            Some(repo) => repo,
            None => self.folder_repo()?,
        };
        Ok(Some(Approving::numbered(&repo, named)))
    }
}

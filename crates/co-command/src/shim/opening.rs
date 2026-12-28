//! Which gh calls open a pull request, or put one before its reviewers.

use std::{
    fs::File,
    io::Read,
};

use super::{
    Expanded,
    GhCall,
    Shim,
    ShimError,
};
use crate::args::GhArgs;

/// What GraphQL calls opening a pull request, ending its draft and opening it again.
const OPENINGS: [&str; 3] = [
    "createPullRequest",
    "markPullRequestReadyForReview",
    "reopenPullRequest",
];

/// The flags of `gh pr create` that take a value, and their short forms.
const VALUED: [&str; 12] = [
    "--assignee",
    "--base",
    "--body",
    "--body-file",
    "--head",
    "--label",
    "--milestone",
    "--project",
    "--recover",
    "--reviewer",
    "--template",
    "--title",
];
const VALUED_SHORT: &str = "aBbFHlmprtT";

/// A gh call that opens a pull request or puts one before its reviewers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    /// The repository, `owner/name` in lower case; none for a GraphQL call, which names none.
    pub repo: Option<String>,
    /// What the call does.
    pub kind: OpeningKind,
}

/// How a call opens a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpeningKind {
    /// `gh pr create` without `--draft`.
    Created,
    /// `gh pr create --draft`.
    Drafted,
    /// `gh pr ready` of the pull request that a link, a number or a branch names; none for that of the folder's branch.
    Ready(Option<String>),
    /// `gh pr reopen` of the pull request that a link, a number or a branch names.
    Reopened(String),
    /// A `gh api` call that does any of these.
    Api,
}

impl GhCall<'_> {
    /// How the call opens a pull request; none for any other and for one that prints alone.
    fn opens(self) -> Option<OpeningKind> {
        let args = GhArgs::of(self.args()).rest;
        let words = args.get(2..).unwrap_or_default();
        let has =
            |flags: &[&str]| words.iter().any(|word| flags.contains(&word.as_str()));
        if has(&["--help"]) {
            return None;
        }
        if self.posts_pull() {
            return Some(OpeningKind::Api);
        }
        if self.command() != Some("pr") {
            return None;
        }
        match self.verb()? {
            "create" | "new" => {
                let flags = Flags(words);
                let prints =
                    flags.has("--dry-run", None) || flags.has("--web", Some('w'));
                let kind = match flags.has("--draft", Some('d')) {
                    true => OpeningKind::Drafted,
                    false => OpeningKind::Created,
                };
                (!prints).then_some(kind)
            }
            "ready" if !has(&["--undo", "--undo=true"]) => {
                let named = words.iter().find(|word| !word.starts_with('-'));
                Some(OpeningKind::Ready(named.cloned()))
            }
            "reopen" => {
                // A comment's text is no name of one.
                let mut words = words.iter();
                while let Some(word) = words.next() {
                    match word.as_str() {
                        "--comment" | "-c" => drop(words.next()),
                        word if word.starts_with('-') => {}
                        named => return Some(OpeningKind::Reopened(named.to_owned())),
                    }
                }
                None
            }
            _ => None,
        }
    }
}

/// The arguments of `gh pr create` after the verb.
struct Flags<'a>(&'a [String]);

impl Flags<'_> {
    /// Whether the flag without a value `long`, or `short` alone or in a run such as `-df`, is on.
    fn has(&self, long: &str, short: Option<char>) -> bool {
        let mut words = self.0.iter();
        while let Some(word) = words.next() {
            if word == "--" {
                return false;
            }
            if word.starts_with("--") {
                if VALUED.contains(&word.as_str()) {
                    words.next();
                }
                let on = word
                    .strip_prefix(long)
                    .map(|rest| rest.is_empty() || rest == "=true");
                if on == Some(true) {
                    return true;
                }
            } else if let Some(run) = word.strip_prefix('-') {
                let valued = run.find(|flag| VALUED_SHORT.contains(flag));
                let bare = &run[..valued.unwrap_or(run.len())];
                if short.is_some_and(|short| bare.contains(short)) {
                    return true;
                }
                // A run that ends with the flag takes its value from the next word.
                if valued.is_some_and(|at| at + 1 == run.len()) {
                    words.next();
                }
            }
        }
        false
    }
}

impl Shim<'_> {
    /// What `args` open, an alias read as what it runs; none for every other call. Beside it stands the
    /// standard input for gh, which a GraphQL call and an edit of a pull request are read from unless `input` holds it.
    pub fn opening(
        &self,
        args: &[String],
        input: Option<File>,
        stdin: &mut impl Read,
    ) -> Result<(Option<Opening>, Option<File>), ShimError> {
        let Expanded::Args(args) = self.expand_gh(args)? else {
            return Ok((None, input));
        };
        let call = GhCall::of(&args)?;
        if call.graphql() {
            let (sent, input) = self.sent(call, input, stdin)?;
            let sent = String::from_utf8_lossy(&sent);
            let opens = OPENINGS.iter().any(|name| sent.contains(name));
            let kind = OpeningKind::Api;
            return Ok((opens.then_some(Opening { repo: None, kind }), input));
        }
        let (kind, input) = match call.edits_pull() {
            true => {
                let (opens, input) = self.opens_again(call, input, stdin)?;
                (opens.then_some(OpeningKind::Api), input)
            }
            false => (call.opens(), input),
        };
        let Some(kind) = kind else {
            return Ok((None, input));
        };
        let repo = match call.repo(self.env) {
            Some(repo) => repo,
            None => self.folder_repo()?,
        };
        let repo = GhCall::named(&repo)
            .map_or(repo, String::from)
            .to_lowercase();
        let repo = Some(repo);
        Ok((Some(Opening { repo, kind }), input))
    }
}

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
    flags::Flags,
};
use crate::args::GhArgs;

/// What GraphQL calls opening a pull request, ending its draft, making it one, opening it again and opening one that takes
/// its changes back.
const OPENINGS: [&str; 5] = [
    "createPullRequest",
    "markPullRequestReadyForReview",
    "convertPullRequestToDraft",
    "reopenPullRequest",
    "revertPullRequest",
];

/// The flags of `gh pr create` that take a value, and their short forms; those of `gh pr revert` are among them.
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

/// The flag of `gh pr reopen` that takes a value, and its short form.
const REOPEN_VALUED: [&str; 1] = ["--comment"];
const REOPEN_VALUED_SHORT: &str = "c";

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
    /// `gh pr ready --undo` of such a one, which makes it a draft: one more is open then.
    BackToDraft(Option<String>),
    /// `gh pr reopen` of the pull request that a link, a number or a branch names.
    Reopened(String),
    /// `gh pr revert`, which opens one that takes the changes of another back.
    Reverted {
        /// Whether it is opened as a draft.
        draft: bool,
    },
    /// A `gh api` call that does any of these.
    Api,
}

impl OpeningKind {
    /// Whether one more draft may be open after the call: one that is opened again may have been closed as a draft.
    pub fn may_draft(&self) -> bool {
        match self {
            OpeningKind::Drafted
            | OpeningKind::BackToDraft(_)
            | OpeningKind::Reopened(_) => true,
            OpeningKind::Reverted { draft } => *draft,
            OpeningKind::Created | OpeningKind::Ready(_) | OpeningKind::Api => false,
        }
    }
}

impl GhCall<'_> {
    /// How the call opens a pull request; none for any other and for one that prints alone.
    fn opens(self) -> Option<OpeningKind> {
        if self.posts_pull() {
            return Some(OpeningKind::Api);
        }
        if self.command() != Some("pr") {
            return None;
        }
        let verb = self.verb()?;
        let args = GhArgs::of(self.args()).rest;
        let (valued, valued_short) = match verb {
            "reopen" => (&REOPEN_VALUED[..], REOPEN_VALUED_SHORT),
            _ => (&VALUED[..], VALUED_SHORT),
        };
        let flags = Flags {
            words: args.get(2..).unwrap_or_default(),
            valued,
            valued_short,
        };
        if flags.has("--help", None) {
            return None;
        }
        let named = || flags.first_word().map(str::to_owned);
        let draft = || flags.has("--draft", Some('d'));
        match verb {
            "create" | "new" => {
                let prints =
                    flags.has("--dry-run", None) || flags.has("--web", Some('w'));
                let kind = match draft() {
                    true => OpeningKind::Drafted,
                    false => OpeningKind::Created,
                };
                (!prints).then_some(kind)
            }
            "ready" => Some(match flags.has("--undo", None) {
                true => OpeningKind::BackToDraft(named()),
                false => OpeningKind::Ready(named()),
            }),
            "reopen" => named().map(OpeningKind::Reopened),
            "revert" => Some(OpeningKind::Reverted { draft: draft() }),
            _ => None,
        }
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

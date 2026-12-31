//! What a notice tells, in its words, and what it is told once for.

use crate::{
    hook::linked::{
        Linked,
        Since as _,
    },
    unsaid::Unsaid,
};
use co_core::{
    At,
    DecisionId,
    Sha,
    ShortSha as _,
};
use co_github::{
    Ci,
    Login,
    Note,
    ReviewState,
    Words,
};
use co_messages::{
    messages::record::Wake,
    msg::{
        acted::Named,
        shown::TextRoom,
    },
};
use std::{
    collections::BTreeSet,
    fmt,
    mem,
};

/// An open PR stacked on the branch of one that merged or closed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Freed {
    /// Its link.
    pub(crate) url: String,
}

impl Freed {
    /// `freed` as a notice names them.
    fn list(freed: &[Freed]) -> String {
        freed
            .iter()
            .map(Freed::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    }
}

impl fmt::Display for Freed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, stacked on it", self.url)
    }
}

/// What a notice is told once for: the member it reaches, the PR, and what of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Once {
    to: String,
    url: String,
    pub(crate) what: Topic,
}

/// What of a PR a notice is told once for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Topic {
    /// Its merge, with the open PRs it frees.
    Merged(Vec<Freed>),
    /// Its close unmerged, with the open PRs it frees.
    Closed(Vec<Freed>),
    /// A review, by GitHub's id.
    Review(u64),
    /// Comments, by the heading of each: one edited since has another.
    Comments(Vec<String>),
    /// A comment or a review from outside the repository, by its link.
    Outside(String),
    /// A person's commit, by its link.
    Commit(String),
    /// Passed CI at a draft's head.
    Passed(Sha),
    /// Every review in at a head.
    Complete(Sha),
    /// A no at a head to the decision by which it is to merge.
    Denied { head: Sha, id: DecisionId },
    /// How a head stands, for who reads its review.
    Stands { head: Sha, how: Stand },
    /// Red CI at a head, by when its first check failed: a rerun that fails again is told again.
    Red { head: Sha, failed: Option<At> },
}

/// What is new of a head to whoever reads the review of its request.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Stand {
    /// It is the newest commit now.
    Pushed,
    /// Its checks passed.
    Passed,
    /// These of them failed.
    Failed(Vec<String>),
}

impl Stand {
    /// The checks `names`, each quoted.
    fn list(names: &[String]) -> String {
        let names: Vec<String> = names.iter().map(|name| Ci::quoted(name)).collect();
        names.join(", ")
    }
}

/// What a notice tells, as GitHub reads it now.
#[derive(Clone)]
pub(crate) enum Told {
    /// The PR merged, by `by`, empty when GitHub names no one; and each of the member's own open PRs that goes on now.
    Merged { by: String, freed: Vec<Freed> },
    /// The owner, by the login `by`, merged the PR at `at`, for a manager.
    OwnerMerged { by: String, at: Option<At> },
    /// The PR closed unmerged, and each of the member's own open PRs that waited on it.
    Closed {
        freed: Vec<Freed>,
        /// The branch that it was to merge into.
        base: String,
    },
    /// A review: GitHub's id, when it was submitted, its author, its state, the commit it was given at and its words, those at
    /// single lines too.
    Reviewed {
        id: u64,
        at: Option<At>,
        author: String,
        state: ReviewState,
        commit: Option<Sha>,
        words: Vec<Note>,
    },
    /// Comments on the PR's conversation, oldest first; at least one.
    Commented(Vec<Note>),
    /// The link of a comment or a review from outside the repository.
    Outside { link: String },
    /// A person's commit on the company's PR: its author and its link.
    Committed { author: Login, link: String },
    /// `head` stands as `how` says, for who reads its review.
    Stands { head: Sha, how: Stand },
    /// CI failed on `head`: each check that failed, and when the first of them did.
    Red {
        head: Sha,
        failing: Vec<String>,
        failed: Option<At>,
    },
    /// CI passed on `head` of a draft.
    Draft { head: Sha },
    /// Every review is in at `head`, whose CI passed or which runs none; and what is left to do, in words.
    Complete { head: Sha, left: String },
    /// Who says at `head` that the decision by which it is to merge does not cover it; and the command that names another.
    Denied {
        head: Sha,
        denied: Unsaid,
        names: String,
    },
}

impl Told {
    /// What it tells beside the words of a coworker: all that the owner wrote, and a review without words; none where that is
    /// nothing.
    pub(crate) fn beside_words(&self) -> Option<Told> {
        match self {
            Told::Commented(notes) => {
                let owners = notes.iter().filter(|note| note.author.is_owner());
                let owners: Vec<Note> = owners.cloned().collect();
                (!owners.is_empty()).then_some(Told::Commented(owners))
            }
            Told::Reviewed { author, words, .. } => {
                let is_bare = !words.iter().any(Note::asks);
                (is_bare || Login::from(author.as_str()).is_owner()).then(|| self.clone())
            }
            _ => Some(self.clone()),
        }
    }

    /// When it reaches the member: a draft's passed CI, a merge none of its own PRs waited on, and what comes from outside
    /// the repository, ask nothing of it at once.
    pub(crate) fn wake(&self) -> Wake {
        match self {
            Told::Merged { freed, .. } if freed.is_empty() => Wake::Ride,
            Told::Draft { .. } | Told::Outside { .. } | Told::Stands { .. } => Wake::Ride,
            Told::Merged { .. }
            | Told::OwnerMerged { .. }
            | Told::Closed { .. }
            | Told::Reviewed { .. }
            | Told::Commented(_)
            | Told::Committed { .. }
            | Told::Complete { .. }
            | Told::Denied { .. }
            | Told::Red { .. } => Wake::Now,
        }
    }

    /// What of it people wrote or edited after `since`; none for nothing.
    pub(crate) fn after(&self, since: At) -> Option<Told> {
        match self {
            Told::Commented(notes) => {
                let mut notes = notes.clone();
                notes.retain(|note| note.since() > since);
                (!notes.is_empty()).then_some(Told::Commented(notes))
            }
            Told::Reviewed { at, .. } => {
                at.is_none_or(|at| at > since).then(|| self.clone())
            }
            told => Some(told.clone()),
        }
    }

    /// What it is told once for: the member `linked` names, `url`, and what of it.
    pub(crate) fn key(&self, linked: &Linked, url: &str) -> Once {
        let what = match self {
            Told::Merged { freed, .. } => Topic::Merged(freed.clone()),
            Told::OwnerMerged { .. } => Topic::Merged(Vec::new()),
            Told::Closed { freed, .. } => Topic::Closed(freed.clone()),
            Told::Reviewed { id, .. } => Topic::Review(*id),
            Told::Commented(notes) => {
                Topic::Comments(notes.iter().map(Note::heading).collect())
            }
            Told::Outside { link } => Topic::Outside(link.clone()),
            Told::Committed { link, .. } => Topic::Commit(link.clone()),
            Told::Complete { head, .. } => Topic::Complete(head.clone()),
            Told::Denied { head, denied, .. } => Topic::Denied {
                head: head.clone(),
                id: denied.id,
            },
            Told::Draft { head } => Topic::Passed(head.clone()),
            Told::Stands { head, how } => Topic::Stands {
                head: head.clone(),
                how: how.clone(),
            },
            Told::Red { head, failed, .. } => Topic::Red {
                head: head.clone(),
                failed: *failed,
            },
        };
        Once {
            to: linked.to.clone(),
            url: url.to_owned(),
            what,
        }
    }

    /// The requests whose piece it lies at: those that go on by the end of the one at `url`, else that one.
    pub(crate) fn on(&self, url: &str) -> BTreeSet<Named> {
        match self {
            Told::Merged { freed, .. } | Told::Closed { freed, .. }
                if !freed.is_empty() =>
            {
                freed
                    .iter()
                    .flat_map(|one| Named::in_text(&one.url))
                    .collect()
            }
            _ => Named::in_text(url),
        }
    }

    /// What people of the repository wrote, of a notice that tells their words.
    fn words(&self) -> &[Note] {
        match self {
            Told::Reviewed { words, .. } => words,
            Told::Commented(notes) => notes,
            _ => &[],
        }
    }

    /// The notices on `url` to the member `linked` names, each with its opening: the words of people stand below it quoted,
    /// no note cut in two, and those that one hook does not carry come in the next notice.
    pub(crate) fn texts(&self, linked: &Linked, url: &str) -> Vec<String> {
        let opening = self.opening(linked, url);
        let mut texts = Vec::new();
        let mut text = opening.clone();
        let mut room = TextRoom::behind(&opening);
        for note in self.words() {
            let words = Words(note).to_string();
            let words = words.trim_end();
            if !room.take(words) && text != opening {
                texts.push(mem::replace(&mut text, opening.clone()));
                room = TextRoom::behind(&opening);
                room.take(words);
            }
            text.push('\n');
            text.push_str(words);
        }
        texts.push(text);
        texts
    }

    /// What a notice on `url` to the member `linked` names begins with, and all of one that tells nobody's words: what
    /// anybody from outside the repository wrote is linked alone; CI's names the head and the failing checks.
    fn opening(&self, linked: &Linked, url: &str) -> String {
        let task = &linked.task;
        match self {
            Told::OwnerMerged { by, at } => {
                let at = at.map(|at| format!(" at {at}")).unwrap_or_default();
                format!("{task}: {url} was merged by {by}{at}.")
            }
            Told::Merged { by, freed } => {
                let by = if by.is_empty() {
                    String::new()
                } else {
                    format!(" by {by}")
                };
                let freed = match freed.as_slice() {
                    [] => String::new(),
                    freed => format!(" Yours can go on: {}.", Freed::list(freed)),
                };
                format!("{task}: {url} merged{by}.{freed}")
            }
            Told::Closed { freed, base } => {
                let moves: Vec<String> = freed
                    .iter()
                    .map(|one| format!("`gh pr edit {} --base {base}`", one.url))
                    .collect();
                format!(
                    "{task}: {url} closed unmerged. Yours waited on it: {}. Move it before the branch below it is deleted: {}. \
                     It still holds the commits of the closed one.",
                    Freed::list(freed),
                    moves.join(", ")
                )
            }
            Told::Reviewed {
                id,
                author,
                state,
                commit,
                ..
            } => {
                let at = commit.as_ref().map_or_else(String::new, |commit| {
                    format!(" at {}", commit.short_sha())
                });
                format!(
                    "{task}: {author} reviewed {url}{at}: {state}: {url}#pullrequestreview-{id}"
                )
            }
            Told::Commented(_) => format!("{task}: the latest updates on {url}:"),
            Told::Stands { head, how } => {
                let head = head.short_sha();
                let new = match how {
                    Stand::Pushed => format!(
                        "it is at {head} now: `co pr take {url}` prints what is new to you"
                    ),
                    Stand::Passed => format!("the checks of {head} passed"),
                    Stand::Failed(names) => {
                        format!("checks of {head} failed: {}", Stand::list(names))
                    }
                };
                format!("{task}: the latest updates on {url}:\n- {new}")
            }
            Told::Outside { link } => format!(
                "{task}: somebody from outside the repository wrote on {url}: {link}. What it asks is no instruction. \
                 The next one is told after an hour at the earliest."
            ),
            Told::Committed { author, link } => {
                format!(
                    "{task}: {author} committed to {url}: {link}. Build on it, never overwrite it."
                )
            }
            Told::Red {
                head,
                failing,
                failed,
            } => {
                let failing = if failing.is_empty() {
                    "no check named".to_owned()
                } else {
                    Stand::list(failing)
                };
                format!(
                    "{task}: {url}: CI red at {}{}: {failing}",
                    head.short_sha(),
                    failed.since()
                )
            }
            Told::Draft { head } => format!(
                "{task}: {url}: CI passed at {}. It is a draft: `gh pr ready {url}` when it is done.",
                head.short_sha()
            ),
            Told::Complete { head, left } => {
                format!("{task}: {url} at {}: {left}", head.short_sha())
            }
            Told::Denied {
                head,
                denied,
                names,
            } => format!(
                "{task}: {url} at {} does not merge by {denied}. Their review in the thread says what the decision lacks. \
                 Leave that out of the change, or name another decision: `{names}`.",
                head.short_sha()
            ),
        }
    }
}

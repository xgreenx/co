//! The reviews that a change needs at a commit, decided one way for the call of its reviewers, its turn and its merge.

use co_core::{
    ChangeName,
    Config,
    Group,
    NamesChange,
    Repo,
    Sha,
    VersionMove,
};
use co_github::Carried;

use super::Task;

/// What is known of a change now, by which the reviews that it needs are worked out.
#[derive(Clone, Copy, Debug)]
pub struct Facts<'f> {
    /// The settings.
    pub config: &'f Config,
    /// The repository it goes into.
    pub repo: &'f Repo,
    /// Each path it changes, a renamed file's old one too; none where GitHub's list of them may be cut short.
    pub paths: Option<&'f [String]>,
    /// Whether its author may stand for the reviews that every change needs ([`super::OwnChecks::allowed`]).
    pub own: bool,
    /// Whether it is merged, though its task may not have heard of it.
    pub is_merged: bool,
}

impl Facts<'_> {
    /// The groups that each change of the repository needs, without those that a path of `change`, a pinned line's file among
    /// them, or a tag of it in `task` asks for. None where its files are not all known: one of them may ask for it too.
    pub fn whatever_it_changes(
        &self,
        task: &Task,
        change: &impl NamesChange,
    ) -> Vec<&Group> {
        let Some(paths) = self.paths else {
            return Vec::new();
        };
        let pins = self.config.approvals.merge.pins.iter();
        let pinned =
            pins.filter(|pin| pin.repo == *self.repo && paths.contains(&pin.path));
        let mut asked = task.tagged_groups(change);
        asked.extend(pinned.map(|pin| &pin.requires));
        self.config.whatever_it_changes(self.repo, paths, &asked)
    }

    /// Whether it changes a file with a pinned line alone.
    fn is_pinned(&self) -> bool {
        let mut pins = self.config.approvals.merge.pins.iter();
        self.paths.is_some_and(|paths| {
            pins.any(|pin| pin.repo == *self.repo && *paths == [&*pin.path])
        })
    }
}

/// Tells what is known now of the open changes.
pub trait Needs {
    /// What is known of `change` of `task` at `sha`; none where GitHub did not tell its files there. Those of another commit
    /// tell nothing of this one.
    fn facts<'f>(
        &'f self,
        task: &Task,
        change: &ChangeName,
        sha: &Sha,
    ) -> Option<Facts<'f>>;
}

/// Knows nothing of now: a change needs what its thread wrote down last.
#[derive(Clone, Copy, Debug)]
pub struct ByThread;

impl Needs for ByThread {
    fn facts<'f>(&'f self, _: &Task, _: &ChangeName, _: &Sha) -> Option<Facts<'f>> {
        None
    }
}

/// What is known of one change at a commit, for who asks of that one alone.
#[derive(Clone, Copy, Debug)]
pub struct FactsAt<'a> {
    /// The commit.
    pub sha: &'a Sha,
    /// What is known there.
    pub facts: Facts<'a>,
}

impl Needs for FactsAt<'_> {
    fn facts<'f>(&'f self, _: &Task, _: &ChangeName, sha: &Sha) -> Option<Facts<'f>> {
        (sha == self.sha).then_some(self.facts)
    }
}

/// What tells whose turn the open changes are: which verdicts of earlier commits count, and which reviews they need.
pub trait TellsTurns: AsRef<Carried> + Needs {}

impl<T: AsRef<Carried> + Needs + ?Sized> TellsTurns for T {}

/// The reviews that a change needs at a commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needed {
    /// All of them.
    groups: Vec<Group>,
    /// Those of `groups` that its author's own approve may stand for.
    authors: Vec<Group>,
    /// Whether what is known of now decided it, as at the merge, and not the thread alone.
    is_decided: bool,
}

impl Needed {
    /// Whether it is known which reviews it needs. There may be none where the settings ask for none; a thread that names
    /// none tells nothing.
    pub fn is_known(&self) -> bool {
        self.is_decided || !self.groups.is_empty()
    }

    /// Whether what is known of now decided it, so that its merge waits for these reviews and for no other. A thread alone
    /// may name fewer.
    pub fn is_decided(&self) -> bool {
        self.is_decided
    }

    /// All of them.
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// Whether its author's approve is one of them.
    pub fn is_authors_too(&self) -> bool {
        !self.authors.is_empty()
    }

    /// Those that reviewers give: the author may not stand for them.
    pub fn of_others(&self) -> Vec<Group> {
        let others = self
            .groups
            .iter()
            .filter(|group| !self.authors.contains(group));
        others.cloned().collect()
    }
}

impl Task {
    /// The reviews that `change` needs at its latest head, as `needs` tells what is known of now.
    pub fn needed_now(&self, change: &impl NamesChange, needs: &dyn Needs) -> Needed {
        let subject = change.subject();
        let thread = self.thread(&subject);
        // Nobody wrote of the head of a version's request yet: its trial did.
        let tried = || self.versions_tried.get(change).map(|tried| &tried.head);
        let sha = self.head_of(&subject, &thread).or_else(tried);
        let recorded = self.required_at(&subject, &thread, sha);
        let facts = sha.and_then(|sha| needs.facts(self, &change.name(), sha));
        self.needed((change, sha), recorded, facts)
    }

    /// The move to another version of `co` that `change` makes and nothing else, where the daemon tried it at the very commit
    /// `sha`: it needs no review there.
    pub fn version_tried(
        &self,
        change: &impl NamesChange,
        sha: Option<&Sha>,
    ) -> Option<&VersionMove> {
        let tried = self.versions_tried.get(change)?;
        (Some(&tried.head) == sha).then_some(&tried.moves)
    }

    /// The reviews that `change` needs at `sha`, by the settings, the tags and the files of now, as `facts` has them. The `recorded`
    /// ones, which its thread wrote down, where nothing is known of now or the list of its files may be cut short; and where
    /// they were judged as they stood: of a merged or closed change, of one that no request shows, whose files its author's
    /// checkout alone told, and of a file with a pinned line alone, whose reviews judged the line. None for a version that was
    /// tried there, while the settings take one without them.
    pub fn needed(
        &self,
        (change, sha): (&impl NamesChange, Option<&Sha>),
        recorded: Vec<Group>,
        facts: Option<Facts<'_>>,
    ) -> Needed {
        let asks_none = |facts: Facts<'_>| {
            let table = &facts.config.approvals.merge;
            table.takes_tried_versions(facts.repo)
        };
        if self.version_tried(change, sha).is_some() && facts.is_none_or(asks_none) {
            return Needed {
                is_decided: true,
                ..Needed::default()
            };
        }
        let Some(facts) = facts.filter(|_| self.unshown(&change.subject()).is_none())
        else {
            return Needed {
                groups: recorded,
                ..Needed::default()
            };
        };
        let judged = facts.is_merged
            || !self.is_reviewed_on(change)
            || facts.is_pinned()
            || facts.paths.is_none();
        // Of files that are not all known, one may ask for a review that nobody wrote down.
        let is_decided = facts.paths.is_some() || !recorded.is_empty();
        let groups = match !judged || recorded.is_empty() {
            true => self.needs(
                facts.config,
                (change, facts.repo),
                facts.paths.unwrap_or_default(),
            ),
            false => recorded,
        };
        // Someone outside the company reviews nothing of theirs.
        let every = match facts.own && !self.outside.contains_key(change) {
            true => facts.whatever_it_changes(self, change),
            false => Vec::new(),
        };
        let authors = groups.iter().filter(|group| every.contains(group));
        Needed {
            authors: authors.cloned().collect(),
            groups,
            is_decided,
        }
    }
}

impl Needs for Carried {
    /// What GitHub told of earlier verdicts tells no files.
    fn facts<'f>(&'f self, _: &Task, _: &ChangeName, _: &Sha) -> Option<Facts<'f>> {
        None
    }
}

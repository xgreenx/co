//! The importances a pull request carries for what its change holds, by the scope rules of `routing.toml`.

use std::iter;

use co_core::{
    InScope,
    PrTagged,
    PullRequestRef,
    ScopeName,
    ScopePlaces,
    ScopeRule,
    Sha,
};
use co_github::GitHub;
use co_store::task::{
    TagNote,
    Task,
    Tasks as _,
};
use indexmap::{
    IndexMap,
    IndexSet,
};

use super::{
    AskedAt,
    HeadTexts,
    ReadFile,
};
use crate::{
    answers::NoCallers,
    company::{
        Company,
        CompanyError,
    },
    outside::ChangedFile,
    scope::{
        Scopes,
        Touched,
    },
};

/// What a look at a pull request's change gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ByContent {
    /// Whether a rule for its repository was there to ask.
    pub asked: bool,
    /// Each importance the look gave it, with the places that call for it.
    pub tagged: IndexMap<String, ScopePlaces>,
    /// Its author, where that is a member.
    pub author: Option<String>,
    /// What of its change nobody could read.
    pub unread: Vec<String>,
    /// Why it got no tag that its change calls for: nobody but its author could give the review.
    pub unmet: Vec<String>,
}

impl Company<'_> {
    /// Gives `pr`, whose head is `head`, each importance that a scope rule names for a scope its change is in. One it
    /// carries stays as it is, and one that somebody took back for a reason comes again only for another place. Where no
    /// rule is left to ask, GitHub is not asked either.
    pub fn tag_by_content(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<ByContent, CompanyError> {
        let repo = pr.repo.to_string();
        let rules = self.config.routing.scopes.iter();
        let rules: Vec<&ScopeRule> = rules.filter(|rule| rule.covers(&repo)).collect();
        let mut found = ByContent {
            asked: !rules.is_empty(),
            ..ByContent::default()
        };
        let listing = self.store.tasks()?;
        let open = |task: &&Task| task.open() && !task.settled.contains_key(pr);
        let Some(task) = listing.task_of(&pr.into()).filter(open) else {
            return Ok(found);
        };
        let left = |task: &Task| -> Vec<&ScopeRule> {
            let tags = task.tags.get(pr).map_or(&[][..], Vec::as_slice);
            let left = rules.iter().filter(|rule| !tags.contains(&rule.importance));
            left.copied().collect()
        };
        let named: Vec<&ScopeName> = left(task).iter().map(|rule| &rule.scope).collect();
        if named.is_empty() {
            return Ok(found);
        }
        let Some(scopes) = Scopes::of(self.build)? else {
            return Ok(found);
        };
        let scopes = scopes.only(&named);
        found.author = task
            .self_reviewer(pr)
            .map(|author| task.member_id(author).to_owned());
        let at = AskedAt {
            task_id: &task.id,
            pr,
            sha: head,
            callers: &NoCallers,
            linted: None,
        };
        let mut texts = HeadTexts::new(github, at);
        let Some(files) = texts.files(|path| scopes.reads(path))? else {
            found
                .unread
                .push("the files past the end of GitHub's list".to_owned());
            return Ok(found);
        };
        let changed = texts.changed(&files, |path| scopes.reads(path), iter::empty())?;
        found.unread = changed.unread;
        let read: Vec<ChangedFile<'_>> =
            changed.read.iter().map(ReadFile::as_changed).collect();
        let held = Touched::places(&scopes.scopes(&read));
        let store = self.store;
        store.write(|write| {
            let task = write.load(&task.id)?;
            let left = left(&task);
            let importances: IndexSet<&String> =
                left.iter().map(|rule| &rule.importance).collect();
            for importance in importances {
                let calls = |one: &&InScope| {
                    let mut rules = left.iter();
                    rules.any(|rule| {
                        rule.importance == *importance && rule.scope == one.scope
                    })
                };
                let places = ScopePlaces(held.iter().filter(calls).cloned().collect());
                let notes = task.tag_notes.get(pr);
                let set_aside = |one: &InScope| match notes?.get(importance)? {
                    TagNote::TakenBack { places, .. } => places.cover(one).then_some(()),
                    TagNote::Holds(_) => None,
                };
                if places.0.iter().all(|one| set_aside(one).is_some()) {
                    continue;
                }
                let groups = self.config.routing.importance.get(importance);
                let groups = groups.cloned().unwrap_or_default();
                if let Some(author) = task.self_reviewer(pr) {
                    match self.only_reviewer(write, pr, &groups, author) {
                        Err(CompanyError::Refused(why)) => {
                            found.unmet.push(why.reason().to_owned());
                            continue;
                        }
                        met => met?,
                    }
                }
                let tag = PrTagged {
                    url: pr.clone(),
                    importance: importance.clone(),
                    groups,
                    holds: places.clone(),
                };
                self.append(write, &task.id, tag.into(), None)?;
                found.tagged.insert(importance.clone(), places);
            }
            Ok::<_, CompanyError>(())
        })?;
        Ok(found)
    }
}

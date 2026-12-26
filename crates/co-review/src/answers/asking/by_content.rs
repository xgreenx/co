//! The importances a pull request carries for what its change holds, by the scope rules of `routing.toml`.

use std::iter;

use co_core::{
    PrTagged,
    PullRequestRef,
    ScopeRule,
    Sha,
};
use co_github::GitHub;
use co_store::task::{
    TagNote,
    Task,
    Tasks as _,
};
use indexmap::IndexMap;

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
        InScope,
        Scopes,
    },
};

/// What a look at a pull request's change gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ByContent {
    /// Each importance the look gave it, with the scopes that call for it.
    pub tagged: IndexMap<String, String>,
    /// Its author, where that is a member.
    pub author: Option<String>,
    /// What of its change nobody could read.
    pub unread: Vec<String>,
}

impl Company<'_> {
    /// Gives `pr`, whose head is `head`, each importance that a scope rule names for a scope its change is in. One it
    /// carries, and one that somebody took back for a reason, stay as they are. Where no rule is left to ask, GitHub is
    /// not asked either.
    pub fn tag_by_content(
        &mut self,
        github: &impl GitHub,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<ByContent, CompanyError> {
        let listing = self.store.tasks()?;
        let open = |task: &&Task| task.open() && !task.settled.contains_key(pr);
        let Some(task) = listing.task_of(&pr.into()).filter(open) else {
            return Ok(ByContent::default());
        };
        if self.asked_of_content(task, pr).next().is_none() {
            return Ok(ByContent::default());
        }
        let Some(scopes) = Scopes::of(self.build)? else {
            return Ok(ByContent::default());
        };
        let at = AskedAt {
            task_id: &task.id,
            pr,
            sha: head,
            callers: &NoCallers,
            linted: None,
        };
        let mut found = ByContent {
            author: task
                .self_reviewer(pr)
                .map(|author| task.member_id(author).to_owned()),
            ..ByContent::default()
        };
        let mut texts = HeadTexts::new(github, at);
        let Some(files) = texts.files(|path| scopes.reads(path))? else {
            found
                .unread
                .push("the files past the end of GitHub's list".to_owned());
            return Ok(found);
        };
        let changed = texts.changed(&files, |path| scopes.reads(path), iter::empty())?;
        // A stranger names the files of its request, and these names stand in messages: a line break in one ends no line.
        let written = |text: &str| text.escape_debug().to_string();
        found.unread = changed.unread.iter().map(|path| written(path)).collect();
        let read: Vec<ChangedFile<'_>> =
            changed.read.iter().map(ReadFile::as_changed).collect();
        let held = InScope::of(&scopes.scopes(&read));
        let store = self.store;
        found.tagged = store.write(|write| {
            let task = write.load(&task.id)?;
            let mut tagged: IndexMap<String, Vec<String>> = IndexMap::new();
            for rule in self.asked_of_content(&task, pr) {
                let called = held
                    .iter()
                    .filter(|one| one.scope.to_string() == rule.scope);
                for one in called {
                    let scopes = tagged.entry(rule.importance.clone()).or_default();
                    let one = written(&one.to_string());
                    if !scopes.contains(&one) {
                        scopes.push(one);
                    }
                }
            }
            let mut given = IndexMap::new();
            for (importance, scopes) in tagged {
                let holds = scopes.join("; ");
                let groups = self.config.routing.importance.get(&importance);
                let tag = PrTagged {
                    url: pr.clone(),
                    importance: importance.clone(),
                    groups: groups.cloned().unwrap_or_default(),
                    holds: Some(holds.clone()),
                };
                self.append(write, &task.id, tag.into(), None)?;
                given.insert(importance, holds);
            }
            Ok::<_, CompanyError>(given)
        })?;
        Ok(found)
    }

    /// The scope rules that may still give `pr` of `task` an importance.
    fn asked_of_content<'r>(
        &'r self,
        task: &Task,
        pr: &PullRequestRef,
    ) -> impl Iterator<Item = &'r ScopeRule> {
        let repo = pr.repo.to_string();
        let mut settled = task.tags.get(pr).cloned().unwrap_or_default();
        let notes = task.tag_notes.get(pr).into_iter().flatten();
        settled.extend(
            notes
                .filter(|(_, note)| matches!(note, TagNote::TakenBack { .. }))
                .map(|(importance, _)| importance.clone()),
        );
        self.config
            .routing
            .scopes
            .iter()
            .filter(move |rule| rule.covers(&repo) && !settled.contains(&rule.importance))
    }
}

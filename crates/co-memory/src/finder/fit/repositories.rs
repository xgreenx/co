//! The repositories that the work is in, by the paths that its steps name: the folder that a conversation stands in is often that of
//! another one. A text that holds for others alone is left out.

use std::{
    collections::BTreeSet,
    mem,
};

use co_core::{
    Globs,
    Repo,
    company::REPOSITORY,
};
use co_session::last::{
    Last,
    LastSteps,
};

use super::{
    Helpers,
    Look,
    Readable,
    situations::CutJson as _,
};
use crate::finder::About;

/// Words that may name files and folders.
trait NamesPaths {
    fn paths(&self) -> impl Iterator<Item = &str>;
}

impl NamesPaths for str {
    /// Its whole paths and those below the home.
    fn paths(&self) -> impl Iterator<Item = &str> {
        let parts = self.split(|sign: char| {
            sign.is_whitespace() || "'\"`=:;,|&<>(){}[]$".contains(sign)
        });
        parts.filter(|part| part.starts_with('/') || part.starts_with("~/"))
    }
}

impl Readable {
    /// Where it holds; none where nobody said it, or where what they said is no glob.
    fn bounds(&self) -> Option<Globs> {
        let named = Some(&self.text.repositories).filter(|named| !named.is_empty());
        named.and_then(|named| Globs::new(named.clone()).ok())
    }
}

impl Look {
    /// The repositories whose files the step and the `last` ones before it name; empty where they name none. Those before a prompt
    /// tell nothing of it, since it often begins other work.
    fn repositories(&self, helpers: &dyn Helpers, last: &LastSteps) -> BTreeSet<Repo> {
        let mut said: Vec<String> = match &self.about {
            About::Call { input, .. } => input.values(),
            About::Prompt(words) | About::Words(words) | About::Review(words) => {
                vec![words.clone()]
            }
        };
        if !matches!(self.about, About::Prompt(_)) {
            let calls = last.steps.iter().filter_map(|step| match step {
                Last::Called { input, .. } => Some(input.values()),
                Last::Told(_) | Last::Said(_) | Last::Got { .. } => None,
            });
            said.extend(calls.flatten());
        }
        let paths: BTreeSet<&str> = said.iter().flat_map(|words| words.paths()).collect();
        let repositories = paths.into_iter();
        repositories
            .filter_map(|path| helpers.repository(path))
            .collect()
    }

    /// Leaves out the texts that hold for repositories that the work is not in, so that they take no place of others; how many.
    pub(crate) fn leaves_elsewhere(
        &mut self,
        helpers: &dyn Helpers,
        last: &LastSteps,
    ) -> usize {
        let mut repositories = self.repositories(helpers, last);
        // One that no text names may be a fork or a copy of one that they do.
        let bounds: Vec<Option<Globs>> =
            self.texts.iter().map(Readable::bounds).collect();
        repositories.retain(|one| {
            let mut bounds = bounds.iter().flatten();
            bounds.any(|bounds| bounds.holds(one.as_str()))
        });
        // The company's own holds the records of all work, whichever repository that is in.
        if repositories.iter().all(|one| one.as_str() == REPOSITORY) {
            return 0;
        }
        let all = self.texts.len();
        let texts = mem::take(&mut self.texts).into_iter().zip(bounds);
        let here = texts.filter(|(_, bounds)| {
            bounds.as_ref().is_none_or(|bounds| {
                repositories.iter().any(|one| bounds.holds(one.as_str()))
            })
        });
        self.texts = here.map(|(text, _)| text).collect();
        all - self.texts.len()
    }
}

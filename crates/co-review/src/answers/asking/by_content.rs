//! The importances a pull request carries for what its change holds, by the scope rules of `routing.toml`.

use co_core::{
    InScope,
    PrTagged,
    PrUntagged,
    PullRequestRef,
    Refusal,
    ScopeName,
    ScopePlaces,
    ScopeRule,
    Sha,
    TaskId,
};
use co_github::GitHub;
use co_store::{
    Plan,
    order::Subtask,
    task::{
        Of,
        TagNote,
        Task,
        Tasks as _,
    },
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
    design::Design,
    outside::ChangedFile,
    scope::{
        Scopes,
        Touched,
    },
};

/// The scope of a file that a row of a design names.
const PLANNED: &str = "planned-file";

/// What a look at a pull request's change gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ByContent {
    /// Whether a rule for its repository was there to ask.
    pub asked: bool,
    /// Each importance that a place new to it calls for, with all places that do.
    pub tagged: IndexMap<String, ScopePlaces>,
    /// Its author, where that is a member.
    pub author: Option<String>,
    /// What of its change nobody could read.
    pub unread: Vec<String>,
    /// Why it got no tag that its change calls for: nobody but its author could give the review.
    pub unmet: Vec<String>,
}

impl Company<'_> {
    /// Gives `pr`, whose head is `head`, each importance that a scope rule names for a scope its change is in, and each that
    /// a path rule names for a file of the rows that a design lists, with the places at that head; one that it had for what the change held goes where none is left. A person's tag stays as it
    /// is, and one that somebody took back for a reason comes again only for another place. Where no rule is left to ask,
    /// GitHub is not asked either.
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
        let open = |task: &&Task| task.open() && task.is_reviewed_on(pr);
        let Some(task) = listing.task_of(&pr.into()).filter(open) else {
            return Ok(found);
        };
        let scope: ScopeName = PLANNED.parse().map_err(Refusal::of)?;
        let planned = self.planned_places(github, task, (pr, head), &scope)?;
        found.asked |= task.is_design(pr);
        let left = |task: &Task| -> Vec<&ScopeRule> {
            let tags = task.tags.get(pr).map_or(&[][..], Vec::as_slice);
            let by_person = |rule: &&&ScopeRule| {
                tags.contains(&rule.importance)
                    && task.called_by_content(pr, &rule.importance).is_none()
            };
            let left = rules.iter().filter(|rule| !by_person(rule));
            left.copied().collect()
        };
        let named: Vec<&ScopeName> = left(task).iter().map(|rule| &rule.scope).collect();
        let scopes = match named.is_empty() {
            true => None,
            false => Scopes::of(self.build)?.map(|scopes| scopes.only(&named)),
        };
        if scopes.is_none() && !task.is_design(pr) {
            return Ok(found);
        }
        found.author = task
            .self_reviewer(pr)
            .map(|author| task.member_id(author).to_owned());
        let at = AskedAt {
            task_id: &task.id,
            pr,
            sha: head,
            callers: &NoCallers,
            linted: None,
            kept: None,
        };
        let mut texts = HeadTexts::new(github, at);
        let mut held = Vec::new();
        if let Some(scopes) = scopes {
            let Some(files) = texts.files(|path| scopes.reads(path))? else {
                found
                    .unread
                    .push("the files past the end of GitHub's list".to_owned());
                return Ok(found);
            };
            let telling = scopes.telling(files.iter().map(|file| file.filename.as_str()));
            let beside = telling.iter().map(String::as_str);
            let changed = texts.changed(&files, |path| scopes.reads(path), beside)?;
            found.unread = changed.unread;
            let read: Vec<ChangedFile<'_>> =
                changed.read.iter().map(ReadFile::as_changed).collect();
            held = Touched::places(&scopes.scopes(&read, &texts.read));
        }
        let store = self.store;
        store.write(|write| {
            let task = write.load(&task.id)?;
            let left = left(&task);
            let notes = task.tag_notes.get(pr);
            let by_person = |importance: &&String| {
                task.tags
                    .get(pr)
                    .is_some_and(|tags| tags.contains(importance))
                    && task.called_by_content(pr, importance).is_none()
            };
            // One that a design's rows called for goes once no row names such a file.
            let named = notes
                .into_iter()
                .flatten()
                .filter_map(|(importance, note)| {
                    let of_rows = |place: &InScope| place.scope == scope;
                    matches!(note, TagNote::Holds(places) if places.0.iter().any(of_rows))
                        .then_some(importance)
                });
            let named = named.chain(planned.keys());
            let importances: IndexSet<&String> = left
                .iter()
                .map(|rule| &rule.importance)
                .chain(named.filter(|one| !by_person(one)))
                .collect();
            for importance in importances {
                let calls = |one: &&InScope| {
                    let mut rules = left.iter();
                    rules.any(|rule| {
                        rule.importance == *importance && rule.scope == one.scope
                    })
                };
                let note = task
                    .tag_notes
                    .get(pr)
                    .and_then(|notes| notes.get(importance));
                let (known, carried) = match note {
                    Some(TagNote::Holds(before)) => (before.clone(), true),
                    Some(TagNote::TakenBack { places, .. }) => (places.clone(), false),
                    None => (ScopePlaces::default(), false),
                };
                // A place in a file that nobody could read may be there still.
                let kept = |one: &&InScope| carried && found.unread.contains(&one.file);
                let here = held.iter().filter(calls);
                let here = here.chain(known.0.iter().filter(kept));
                let here = here.chain(planned.get(importance).into_iter().flatten());
                let places = ScopePlaces(here.cloned().collect());
                if carried && places.is_empty() {
                    let gone = PrUntagged {
                        url: pr.clone().into(),
                        importance: importance.clone(),
                        reason: None,
                    };
                    self.append(write, &task.id, gone.into(), None)?;
                    continue;
                }
                let stands = match carried {
                    true => places.same(&known),
                    false => places.0.iter().all(|one| known.cover(one)),
                };
                if stands {
                    continue;
                }
                let groups = self.config.routing.importance.get(importance);
                let groups = groups.cloned().unwrap_or_default();
                if let Some(author) = task.self_reviewer(pr).filter(|_| !carried) {
                    match self.only_reviewer(write, pr, &groups, author) {
                        Err(CompanyError::Refused(why)) => {
                            found.unmet.push(why.reason().to_owned());
                            continue;
                        }
                        met => met?,
                    }
                }
                let tag = PrTagged {
                    url: pr.clone().into(),
                    importance: importance.clone(),
                    groups,
                    holds: places.clone(),
                    without: Vec::new(),
                };
                self.append(write, &task.id, tag.into(), None)?;
                // Lines that say something else where it knew of some, or fewer, are no news to the author.
                if !carried || places.0.iter().any(|one| !known.reach(one)) {
                    found.tagged.insert(importance.clone(), places);
                }
            }
            Ok::<_, CompanyError>(())
        })?;
        Ok(found)
    }

    /// The files that the rows of the design `pr` of `task` name in its `rows.md` at `head`, by the importance that a path
    /// rule has for them, each in `scope`, as if the design changed them; none of a request that is no design, or that has no such file.
    fn planned_places(
        &self,
        github: &impl GitHub,
        task: &Task,
        (pr, head): (&PullRequestRef, &Sha),
        scope: &ScopeName,
    ) -> Result<IndexMap<String, Vec<InScope>>, CompanyError> {
        let mut places: IndexMap<String, Vec<InScope>> = IndexMap::new();
        let Ok(id) = task.id.parse::<TaskId>() else {
            return Ok(places);
        };
        for row in task.rows_of(pr, Of::Design) {
            let of = Subtask {
                task: id.clone(),
                row: row.clone(),
            };
            let file = Design::rows_of(&of);
            let Some(text) = github.file_text(&pr.repo, &file, head.as_str())? else {
                continue;
            };
            let plan = Plan::from(text.as_str());
            let named = plan
                .every()
                .iter()
                .flat_map(|row| row.paths_in(&task.repos));
            for (importance, file) in named.flat_map(|file| self.ruled(task, file)) {
                let place = InScope {
                    scope: scope.clone(),
                    file,
                    line: None,
                    lines: 1,
                    texts: None,
                };
                let held = places.entry(importance).or_default();
                if !held.contains(&place) {
                    held.push(place);
                }
            }
        }
        Ok(places)
    }

    /// The importance that each path rule has for the file `path` of the repository `named`, with the file as a place
    /// names it. One whose repository is left open may be in each of the repositories of `task`.
    fn ruled(
        &self,
        task: &Task,
        (named, path): (Option<String>, String),
    ) -> Vec<(String, String)> {
        let repos = task.repos.iter().filter(|repo| {
            named
                .as_ref()
                .is_none_or(|named| repo.name().eq_ignore_ascii_case(named))
        });
        let (rules, path) = (&self.config.routing.paths, path.as_str());
        let ruled = repos.flat_map(|repo| {
            let own = rules
                .iter()
                .filter(move |rule| rule.matches(repo.as_str(), path));
            own.map(move |rule| (rule.importance.clone(), format!("{repo}: {path}")))
        });
        ruled.collect()
    }
}

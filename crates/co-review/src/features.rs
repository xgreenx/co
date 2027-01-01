//! A task's features as its rows name them: each name a row gives stands in a `spec.md`, no line goes while an open row
//! names it, and a sentence that asks for something else is on record as said anew.

use std::{
    collections::BTreeSet,
    str::FromStr as _,
};

use co_core::{
    FeatureSaid,
    Refusal,
    TaskId,
};
use co_store::{
    Plan,
    spec::{
        Building,
        SERVES_NONE,
        Spec,
    },
    store::Write,
    task::{
        TaskFile,
        Tasks,
    },
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    plan::{
        HandFile,
        Rewrite,
    },
};

impl Company<'_> {
    /// Why a plan is not written over `held`: an open row it adds or changes names a feature that stands in no `spec.md`,
    /// as `write` holds these.
    pub(crate) fn unknown_features(
        write: &Write<'_>,
        rewrite: &Rewrite<'_>,
        held: &str,
    ) -> Result<Option<Refusal>, CompanyError> {
        if rewrite.file != HandFile::Plan {
            return Ok(None);
        }
        let before: BTreeSet<String> = Plan::from(held)
            .rows()
            .into_iter()
            .map(|row| row.line)
            .collect();
        let mut unknown = Vec::new();
        for row in Plan::from(rewrite.text).open_rows() {
            if before.contains(&row.line) {
                continue;
            }
            for name in &row.features {
                let task = name.task(rewrite.task_id.as_str());
                let spec = Spec::from_str(&write.text(task, TaskFile::Spec)?);
                let spec = spec
                    .map_err(|error| Refusal::new(format!("{task} spec.md: {error}.")))?;
                if spec.feature(&name.name).is_none() {
                    unknown.push(format!("{} names `{name}`", row.id()));
                }
            }
        }
        Ok((!unknown.is_empty()).then(|| {
            Refusal::new(format!(
                "a row serves a feature that no spec.md has: {}. Name one that stands, write a new one first \
                 with `co plan {} spec.md`, or `{SERVES_NONE}` for a row that serves none.",
                unknown.join(", "),
                rewrite.task_id
            ))
        }))
    }

    /// The features of `task_id` in `tasks` that are missing, as another task names them; none where its file cannot be
    /// read.
    pub fn unbuilt(
        tasks: &impl Tasks,
        task_id: &TaskId,
    ) -> Result<Vec<String>, CompanyError> {
        let id = task_id.as_str();
        let spec = Spec::from_str(&tasks.text(id, TaskFile::Spec)?).unwrap_or_else(|error| {
            tracing::warn!(task = id, %error, "co-review: a task's features are not read");
            Spec::default()
        });
        let missing = Building::unbuilt(
            id,
            &spec,
            || Ok(tasks.tasks()?.tasks),
            |id| tasks.plan(id),
        )?;
        Ok(missing
            .into_iter()
            .map(|name| format!("{id}/{name}"))
            .collect())
    }

    /// Checks the features `after` against `before`, texts of the `spec.md` that `write` replaced, and records each
    /// whose sentence asks for something else than before: all that changed but those the rewrite calls the same.
    pub(crate) fn said_anew(
        &mut self,
        write: &mut Write<'_>,
        rewrite: &Rewrite<'_>,
        (before, after): (&str, &str),
    ) -> Result<(), CompanyError> {
        let task_id = rewrite.task_id;
        let after =
            Spec::from_str(after).map_err(|error| Refusal::new(format!("{error}.")))?;
        // A file that could not be read is mended by this write, and tells nothing of what was asked for before.
        let before = Spec::from_str(before).unwrap_or_default();
        let gone: Vec<&str> = before
            .features()
            .iter()
            .map(|feature| feature.name.as_str())
            .filter(|name| after.feature(name).is_none())
            .collect();
        if !gone.is_empty() {
            let tasks = write.tasks()?.tasks;
            let plan = |id: &str| write.plan(id);
            let building =
                Building::of(&BTreeSet::from([task_id.as_str()]), &tasks, plan)?;
            let named: Vec<String> = gone
                .iter()
                .flat_map(|name| {
                    building
                        .open(task_id.as_str(), name)
                        .map(move |row| format!("`{name}` by {row}"))
                })
                .collect();
            if !named.is_empty() {
                return Err(Refusal::new(format!(
                    "a feature goes once no open row names it, and these are named: {}. End those rows, or take the \
                     name out of their cells first.",
                    named.join(", ")
                ))
                .into());
            }
        }
        let changed: BTreeSet<String> = after
            .features()
            .iter()
            .filter(|now| {
                before
                    .feature(&now.name)
                    .is_some_and(|was| was.says != now.says)
            })
            .map(|now| now.name.clone())
            .collect();
        if let Some(name) = rewrite.same.iter().find(|name| !changed.contains(*name)) {
            return Err(Refusal::new(format!(
                "`--same {name}`: this text does not change that feature's sentence."
            ))
            .into());
        }
        let names: BTreeSet<String> = changed
            .into_iter()
            .filter(|name| !rewrite.same.contains(name))
            .collect();
        if !names.is_empty() {
            self.append(write, task_id.as_str(), FeatureSaid { names }.into(), None)?;
        }
        Ok(())
    }
}

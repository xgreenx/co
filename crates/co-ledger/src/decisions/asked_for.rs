//! What became of the features that decisions ask for, by the plans and the `spec.md` of the tasks they belong to.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    str::FromStr as _,
};

use co_store::{
    spec::{
        Building,
        FeatureName,
        FeatureState,
        Spec,
    },
    store::StoreError,
    task::{
        TaskFile,
        Tasks,
    },
};

use super::{
    Decision,
    Wanted,
};

/// A feature that a decision asked for and that nobody is to build any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedFeature {
    /// The task whose feature it is.
    pub task: String,
    /// What its task is able to do with it; none where its line is gone.
    pub says: Option<String>,
    /// Whether it was built, or given up.
    pub built: bool,
}

/// How far the features are that some decisions ask for.
#[derive(Debug, Default)]
pub(crate) struct AskedFor {
    building: Building,
    /// The features of each task that reads.
    specs: BTreeMap<String, Spec>,
    /// The tasks that are closed.
    closed: BTreeSet<String>,
}

impl Decision {
    /// The features it asks for now, each with its task: the decision's own where the name holds none.
    fn features(&self) -> impl Iterator<Item = (&str, &FeatureName)> {
        let features = match &self.wanted {
            Some(Wanted::Features(features)) => features.as_slice(),
            Some(Wanted::Nothing | Wanted::Unsaid) | None => &[],
        };
        let own = self.task.as_deref().unwrap_or_default();
        features
            .iter()
            .map(move |feature| (feature.task(own), feature))
    }
}

impl AskedFor {
    /// That of the features of `decisions`, by one read of `tasks`; none is read where they ask for nothing.
    pub(crate) fn of(
        decisions: &[&Decision],
        tasks: &(impl Tasks + ?Sized),
    ) -> Result<AskedFor, StoreError> {
        let features = decisions.iter().flat_map(|decision| decision.features());
        let of: BTreeSet<&str> = features.map(|(task, _)| task).collect();
        if of.is_empty() {
            return Ok(AskedFor::default());
        }
        let mut specs = BTreeMap::new();
        for task in &of {
            match Spec::from_str(&tasks.text(task, TaskFile::Spec)?) {
                Ok(spec) => {
                    specs.insert((*task).to_owned(), spec);
                }
                Err(error) => {
                    tracing::warn!(task, %error, "the decisions that ask for features of a task wait: its features do not read");
                }
            }
        }
        let every = tasks.tasks()?.tasks;
        let closed = every.iter().filter(|task| !task.open());
        Ok(AskedFor {
            building: Building::of(&of, &every, |id| tasks.plan(id))?,
            specs,
            closed: closed.map(|task| task.id.clone()).collect(),
        })
    }

    /// Each feature that `decision` asks for; none while one of them is still to be built.
    pub(crate) fn ended(&self, decision: &Decision) -> Option<Vec<EndedFeature>> {
        decision
            .features()
            .map(|(task, feature)| self.end(task, &feature.name))
            .collect()
    }

    /// The feature `name` of `task`; none while it is still to be built.
    fn end(&self, task: &str, name: &str) -> Option<EndedFeature> {
        let feature = self.specs.get(task)?.feature(name);
        // No open row names a feature whose line is gone: it was built before, or given up.
        let state = match feature {
            Some(feature) => self.building.state(task, feature),
            None if self.building.done(task, name).is_some() => FeatureState::Done,
            None => FeatureState::Missing,
        };
        let built = match state {
            FeatureState::Done => true,
            FeatureState::Building => return None,
            FeatureState::Missing => {
                let given_up = feature.is_none()
                    || self.closed.contains(task)
                    || self.building.dropped(task, name);
                if !given_up {
                    return None;
                }
                false
            }
        };
        Some(EndedFeature {
            task: task.to_owned(),
            says: feature.map(|feature| feature.says.clone()),
            built,
        })
    }
}

//! The features of a task as the page says them: each with how far it is, and their counts.

use std::{
    collections::BTreeSet,
    str::FromStr as _,
    sync::Arc,
};

use co_core::{
    Repo,
    TaskId,
};
use co_shown::Line;
use co_store::{
    spec::{
        Building,
        Feature,
        FeatureState,
        Spec,
    },
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Task,
        TaskFile,
        Tasks as _,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::reader::Reader;

/// What a task's `spec.md` says, or that it cannot be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Told<T> {
    /// It cannot be read.
    Unread(Unread),
    /// It says this.
    Read(T),
}

/// The word for a file that cannot be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unread {
    /// It.
    Unread,
}

/// How many features of a task are how far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureCounts {
    /// Those as they are to be.
    pub done: usize,
    /// Those an open row builds.
    pub building: usize,
    /// Those nobody builds.
    pub missing: usize,
}

/// A feature of a task. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskFeature {
    /// The heading it stands under.
    pub area: Option<Line>,
    /// Its name, by which rows name it.
    pub name: Option<Line>,
    /// What the task is able to do.
    pub feature: Option<Line>,
    /// How far it is.
    pub state: FeatureState,
}

/// The features of some tasks, each with how far it is.
pub(crate) struct Specs {
    specs: Vec<(String, Told<Spec>)>,
    building: Building,
}

impl Specs {
    /// Those of the tasks `of`, over the plans of `tasks`, all of the store's.
    pub(crate) fn of<'t>(
        store: &ReadStore,
        of: impl Iterator<Item = &'t TaskId>,
        tasks: &[Arc<Task>],
    ) -> Result<Specs, StoreError> {
        let read = |task: &TaskId| {
            let text = store
                .text(task.as_str(), TaskFile::Spec)
                .map_err(|error| error.to_string());
            let spec = text.and_then(|text| {
                Spec::from_str(&text).map_err(|error| error.to_string())
            });
            let told = match spec {
                Ok(spec) if spec.features().is_empty() => return None,
                Ok(spec) => Told::Read(spec),
                Err(error) => {
                    tracing::warn!(%task, %error, "co-page: a task's features are not read");
                    Told::Unread(Unread::Unread)
                }
            };
            Some((task.to_string(), told))
        };
        let specs: Vec<(String, Told<Spec>)> = of.filter_map(read).collect();
        let named: BTreeSet<&str> = specs.iter().map(|(task, _)| task.as_str()).collect();
        let building = Building::of(&named, tasks, |id| store.plan(id))?;
        Ok(Specs { specs, building })
    }

    /// What `told` makes of the features of `task` with how far each is; none for a task without any.
    fn told<T>(
        &self,
        task: &TaskId,
        told: impl FnOnce(&Spec, &dyn Fn(&Feature) -> FeatureState) -> T,
    ) -> Option<Told<T>> {
        let (_, spec) = self.specs.iter().find(|(id, _)| id == task.as_str())?;
        Some(match spec {
            Told::Unread(unread) => Told::Unread(*unread),
            Told::Read(spec) => Told::Read(told(spec, &|feature| {
                self.building.state(task.as_str(), feature)
            })),
        })
    }

    /// How many features of `task` are how far.
    pub(crate) fn counts(&self, task: &TaskId) -> Option<Told<FeatureCounts>> {
        self.told(task, |spec, state| {
            let mut counts = FeatureCounts::default();
            for feature in spec.features() {
                *match state(feature) {
                    FeatureState::Done => &mut counts.done,
                    FeatureState::Building => &mut counts.building,
                    FeatureState::Missing => &mut counts.missing,
                } += 1;
            }
            counts
        })
    }

    /// The features of `task`, whose texts may name `repos`, in the order of its file.
    pub(crate) fn list(
        &self,
        task: &TaskId,
        repos: &[Repo],
        reader: &Reader,
    ) -> Option<Told<Vec<TaskFeature>>> {
        self.told(task, |spec, state| {
            let features = spec.features().iter().map(|feature| TaskFeature {
                area: reader.line(&feature.area, repos),
                name: reader.line(&feature.name, repos),
                feature: reader.line(&feature.says, repos),
                state: state(feature),
            });
            features.collect()
        })
    }
}

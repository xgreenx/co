//! A task's `spec.md`: what the task must be able to do, one line a feature, and how far each feature is.

use std::{
    borrow::Borrow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    str::FromStr,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    TaskId,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    plan::{
        FEATURE,
        Plan,
        RowState,
    },
    store::StoreError,
    task::Task,
};

/// The columns of a table of features.
pub const COLUMNS: [&str; 3] = [NAME, FEATURE, STATE];
const NAME: &str = "name";
const STATE: &str = "state";
/// The state of a feature that stood before any row named it.
const STOOD: &str = "done";
/// The cells of a row's `feature` column that say nothing.
const SILENT: [&str; 4] = ["", "-", "–", "—"];
/// The cell of a row that serves no feature.
pub const SERVES_NONE: &str = "none";

/// A feature a row serves, as its cell names it: `Talk` of its own task, `T-0002/Talk` of another.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct FeatureName {
    /// The other task whose feature it is; none for the row's own.
    pub task: Option<TaskId>,
    /// Its name there.
    pub name: String,
}

impl FeatureName {
    /// Those `cell` lists: `Talk, T-0002/Files`.
    pub fn listed(cell: &str) -> Vec<FeatureName> {
        let cell = cell.trim();
        if FeatureName::is_silent(cell) || cell.eq_ignore_ascii_case(SERVES_NONE) {
            return Vec::new();
        }
        let names = cell
            .split(',')
            .map(|name| name.trim_matches([' ', '*', '`']));
        names
            .filter(|name| !name.is_empty())
            .map(FeatureName::from)
            .collect()
    }

    /// Whether `cell` leaves open which features its row serves: it neither names one nor says [`SERVES_NONE`].
    pub(crate) fn is_silent(cell: &str) -> bool {
        SILENT.contains(&cell.trim())
    }

    /// The task whose feature it is, where a row of the task `own` names it.
    pub fn task<'n>(&'n self, own: &'n str) -> &'n str {
        self.task.as_ref().map_or(own, TaskId::as_str)
    }

    /// It with its task, as a decision names it, where a row of the task `own` names it: `T-0001/Talk`.
    pub fn qualified(&self, own: &str) -> String {
        format!("{}/{}", self.task(own), self.name)
    }
}

impl From<&str> for FeatureName {
    fn from(text: &str) -> FeatureName {
        let other = text
            .split_once('/')
            .and_then(|(task, name)| Some((task.parse().ok()?, name)));
        let (task, name) = match other {
            Some((task, name)) => (Some(task), name),
            None => (None, text),
        };
        FeatureName {
            task,
            name: name.to_owned(),
        }
    }
}

impl From<String> for FeatureName {
    fn from(text: String) -> FeatureName {
        FeatureName::from(text.as_str())
    }
}

impl From<FeatureName> for String {
    fn from(name: FeatureName) -> String {
        name.to_string()
    }
}

impl fmt::Display for FeatureName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(task) = &self.task {
            write!(f, "{task}/")?;
        }
        f.write_str(&self.name)
    }
}

/// A feature of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feature {
    /// The heading its table stands under, without its `#`; empty above the first.
    pub area: String,
    /// The one word rows name it by.
    pub name: String,
    /// What the task is able to do, as it is when the feature is finished.
    pub says: String,
    /// Whether it stood before any row named it.
    pub stood: bool,
}

/// The features of a task, in the order of its file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spec {
    features: Vec<Feature>,
}

/// Why a `spec.md` cannot be read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SpecError {
    /// A table of features without one of its columns.
    #[error("the table under `{under}` has no column `{column}`: its header is `| {header} |`", header = COLUMNS.join(" | "))]
    Column {
        /// The heading it stands under.
        under: String,
        /// The column.
        column: &'static str,
    },
    /// Table lines that cannot be read into the columns of their header.
    #[error("{0}. Escape a `|` inside a cell as `\\|`")]
    Cells(String),
    /// A header of features without its `|---|` line, or inside a code fence.
    #[error(
        "a table of features reads as text: {0}. Put its `|---|` line under the header, outside a code fence"
    )]
    Text(String),
    /// A name that is not one word.
    #[error("the name `{0}` is not one word of letters, digits and `-`")]
    Name(String),
    /// Two features of one name.
    #[error("two features are named `{0}`")]
    Twice(String),
    /// A feature that says nothing.
    #[error("`{0}` says not what the feature is")]
    Silent(String),
    /// A state that is neither empty nor `done`.
    #[error(
        "the state of `{name}` is `{state}`: it is empty, or `{STOOD}` for a feature that stood before its rows"
    )]
    State {
        /// The feature.
        name: String,
        /// Its state cell.
        state: String,
    },
}

impl FromStr for Spec {
    type Err = SpecError;

    /// The lines of each table with a column `feature`; any other table is prose.
    fn from_str(text: &str) -> Result<Spec, SpecError> {
        let plan = Plan::from(text);
        if let Some(line) = plan.loose_with(FEATURE).next() {
            return Err(SpecError::Text(line));
        }
        if let Some(split) = plan.misshapen_with(FEATURE).into_iter().next() {
            return Err(SpecError::Cells(split));
        }
        let mut names = BTreeSet::new();
        let mut features = Vec::new();
        for line in plan.lines().filter(|line| line.cell(FEATURE).is_some()) {
            let area = line.under().trim_start_matches('#').trim();
            let cell = |column| {
                line.cell(column).ok_or_else(|| SpecError::Column {
                    under: area.to_owned(),
                    column,
                })
            };
            let (name, says, state) = (cell(NAME)?, cell(FEATURE)?, cell(STATE)?);
            let word = |c: char| c.is_alphanumeric() || c == '-';
            if name.is_empty() || !name.chars().all(word) {
                return Err(SpecError::Name(name.to_owned()));
            }
            if !names.insert(name.to_owned()) {
                return Err(SpecError::Twice(name.to_owned()));
            }
            if says.is_empty() {
                return Err(SpecError::Silent(name.to_owned()));
            }
            if !["", STOOD].contains(&state) {
                return Err(SpecError::State {
                    name: name.to_owned(),
                    state: state.to_owned(),
                });
            }
            features.push(Feature {
                area: area.to_owned(),
                name: name.to_owned(),
                says: says.to_owned(),
                stood: state == STOOD,
            });
        }
        Ok(Spec { features })
    }
}

impl Spec {
    /// They, in the file's order.
    pub fn features(&self) -> &[Feature] {
        &self.features
    }

    /// The feature of that name.
    pub fn feature(&self, name: &str) -> Option<&Feature> {
        self.features.iter().find(|feature| feature.name == name)
    }
}

/// How far a feature is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FeatureState {
    /// It is as its sentence says.
    Done,
    /// An open row builds it.
    Building,
    /// Nobody builds it.
    Missing,
}

impl fmt::Display for FeatureState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FeatureState::Done => "done",
            FeatureState::Building => "building",
            FeatureState::Missing => "missing",
        })
    }
}

/// How a row that names a feature stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Built {
    /// Its work is in since then; none where no log says when.
    Done(Option<At>),
    /// It is open: taken, held or waiting.
    Open,
    /// It was given up, by itself or with its task.
    Dropped,
}

/// What the rows of every task say of the features of some.
#[derive(Clone, Debug, Default)]
pub struct Building {
    /// By the feature's task and name, each row that names it, as its task and its id.
    rows: BTreeMap<(String, String), Vec<(FeatureRow, Built)>>,
    /// By the task, when the sentence of each of its features last changed.
    said: BTreeMap<String, BTreeMap<String, At>>,
}

/// A row that names a feature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureRow {
    /// Its task.
    pub task: String,
    /// Its id.
    pub id: String,
}

impl fmt::Display for FeatureRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.task, self.id)
    }
}

impl Building {
    /// That of the features of the tasks `of`, over the plans of `tasks`, a store's, each as `plan` reads it by its
    /// task's id. A row left open in a closed task builds nothing.
    pub fn of(
        of: &BTreeSet<&str>,
        tasks: &[Arc<Task>],
        plan: impl Fn(&str) -> Result<Arc<Plan>, StoreError>,
    ) -> Result<Building, StoreError> {
        let mut building = Building::default();
        if of.is_empty() {
            return Ok(building);
        }
        for task in tasks {
            let own = of.contains(task.id.as_str());
            let ended = Building::ended(task);
            // A closed task's plan is read where it can name a feature: its own, or one a row of it ended for.
            if !own && !task.open() && ended.is_empty() {
                continue;
            }
            if own {
                building.said.insert(task.id.clone(), Building::said(task));
            }
            let plan = plan(&task.id)?;
            if !own && !of.iter().any(|id| plan.text().contains(&format!("{id}/"))) {
                continue;
            }
            for row in plan.every() {
                let built = match RowState::ended(row) {
                    Some(RowState::Done) => Built::Done(ended.get(row.id()).copied()),
                    None if task.open() => Built::Open,
                    Some(_) | None => Built::Dropped,
                };
                for name in &row.features {
                    let key = (name.task(&task.id).to_owned(), name.name.clone());
                    if of.contains(key.0.as_str()) {
                        let row = FeatureRow {
                            task: task.id.clone(),
                            id: row.id().to_owned(),
                        };
                        building.rows.entry(key).or_default().push((row, built));
                    }
                }
            }
        }
        Ok(building)
    }

    /// When each row that `task`'s log ended as done last ended.
    fn ended(task: &Task) -> BTreeMap<&str, At> {
        let ends = task.events.iter().filter_map(|event| match &event.body {
            Body::Finished(end) if end.dropped.is_none() => {
                Some((end.row.as_str(), event.at))
            }
            _ => None,
        });
        ends.collect()
    }

    /// When the sentence of each feature of `task` last changed.
    fn said(task: &Task) -> BTreeMap<String, At> {
        let said = task.events.iter().filter_map(|event| match &event.body {
            Body::FeatureSaid(said) => {
                Some(said.names.iter().map(move |name| (name.clone(), event.at)))
            }
            _ => None,
        });
        said.flatten().collect()
    }

    /// How far `feature` of `task` is.
    pub fn state(&self, task: &str, feature: &Feature) -> FeatureState {
        if self.open(task, &feature.name).next().is_some() {
            return FeatureState::Building;
        }
        let stands = feature.stood && self.said_at(task, &feature.name).is_none();
        match stands || self.done(task, &feature.name).is_some() {
            true => FeatureState::Done,
            false => FeatureState::Missing,
        }
    }

    /// The row that built the feature `name` of `task` as its sentence says now, the last one that ended, and when it
    /// did; no moment where no log says it.
    pub fn done(&self, task: &str, name: &str) -> Option<(&FeatureRow, Option<At>)> {
        let said = self.said_at(task, name);
        let done = self.rows_of(task, name).iter().filter_map(|(row, built)| {
            match (built, said) {
                (Built::Done(at), None) => Some((row, *at)),
                (Built::Done(Some(at)), Some(said)) if at > said => {
                    Some((row, Some(*at)))
                }
                _ => None,
            }
        });
        done.max_by_key(|(_, at)| *at)
    }

    /// When the sentence of the feature `name` of `task` last changed; none where it never did.
    fn said_at(&self, task: &str, name: &str) -> Option<&At> {
        self.said.get(task)?.get(name)
    }

    /// The names of the features `spec` of `task` that nobody builds, by the plans of `tasks`, a store's, each as `plan`
    /// reads it. Where there is no feature, neither is asked.
    pub fn unbuilt<T: Borrow<[Arc<Task>]>>(
        task: &str,
        spec: &Spec,
        tasks: impl FnOnce() -> Result<T, StoreError>,
        plan: impl Fn(&str) -> Result<Arc<Plan>, StoreError>,
    ) -> Result<Vec<String>, StoreError> {
        if spec.features().is_empty() {
            return Ok(Vec::new());
        }
        let building = Building::of(&BTreeSet::from([task]), tasks()?.borrow(), plan)?;
        let missing = spec
            .features()
            .iter()
            .filter(|feature| building.state(task, feature) == FeatureState::Missing);
        Ok(missing.map(|feature| feature.name.clone()).collect())
    }

    /// The open rows that name the feature `name` of `task`.
    pub fn open(&self, task: &str, name: &str) -> impl Iterator<Item = &FeatureRow> {
        let rows = self.rows_of(task, name).iter();
        rows.filter(|(_, built)| *built == Built::Open)
            .map(|(row, _)| row)
    }

    /// Whether a row that names the feature `name` of `task` was given up.
    pub fn dropped(&self, task: &str, name: &str) -> bool {
        let mut rows = self.rows_of(task, name).iter();
        rows.any(|(_, built)| *built == Built::Dropped)
    }

    fn rows_of(&self, task: &str, name: &str) -> &[(FeatureRow, Built)] {
        let rows = self.rows.get(&(task.to_owned(), name.to_owned()));
        rows.map(Vec::as_slice).unwrap_or_default()
    }
}

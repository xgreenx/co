//! The features a member writes with the work that builds them: each a line of the task's `spec.md` and a row of its
//! plan, in a task that stands or in one opened for them, all in one write.

use std::{
    collections::BTreeSet,
    fmt,
    path::Path,
    str::FromStr,
};

use co_core::{
    At,
    DecisionId,
    OneLine as _,
    Refusal,
    TaskId,
};
use co_store::{
    Plain,
    Plan,
    Points,
    Row,
    goal::Goal,
    spec::{
        Building,
        COLUMNS,
        Feature,
        FeatureName,
        FeatureRow,
        FeatureState,
        Spec,
    },
    steps::{
        GivenSteps,
        RowList,
    },
    store::Write,
    task::{
        TaskFile,
        Tasks as _,
    },
};
use serde::Deserialize;

use crate::{
    company::{
        Company,
        CompanyError,
        NewTask,
        Pin,
    },
    plan::{
        HandFile,
        Planned,
        Rewrite,
    },
    split::SplitAnswer,
    worded::WordAnswer,
};

/// A file of new features, and whose work they are.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewFeatures {
    task: Whose,
    feature: Vec<NewFeature>,
}

/// The task whose work features are.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(
    untagged,
    expecting = "`task` is the task they are a subtask of, \"T-0001\", or a new one, { title = \"…\", repos = [\"owner/name\"], goal = \"…\" }"
)]
enum Whose {
    /// One that stands: each feature is a subtask of it.
    Standing(TaskId),
    /// One of its own.
    New(Opening),
}

/// A task to open for features.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Opening {
    title: String,
    repos: Vec<String>,
    /// What it is for, which its intake holds as its `Goal`.
    goal: String,
    /// What differs from the open tasks and rows its goal is near to.
    differs: Option<String>,
}

/// A feature a task gets, or a new sentence for one it has.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct NewFeature {
    /// The heading it stands under; none for one that stands.
    area: Option<String>,
    name: String,
    /// What the task is able to do, once it is finished.
    feature: String,
    row: BuiltBy,
}

/// The row that builds a feature.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(
    untagged,
    expecting = "`row` is the word of an open row, or a new row's `word`, `text`, `owner`, `files`, `after`, `points`, `what`, `why` and `gives`, and `steps`, a list of lines"
)]
enum BuiltBy {
    /// An open row of the plan, by its first word.
    Standing(String),
    /// A new one.
    New(Box<NewRow>),
}

/// A row a plan gets.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct NewRow {
    word: String,
    text: String,
    owner: String,
    files: String,
    after: String,
    points: Points,
    /// What it does, for a reader who does not work on it.
    what: Option<String>,
    /// What is wrong without it, for the same reader.
    why: Option<String>,
    /// What it brings, for the same reader.
    gives: Option<String>,
    /// The steps in which it is built.
    steps: Option<GivenSteps>,
}

/// What the owner's words touch, as a command says it: `Talk, T-0002/Files`, or `none`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Touches(pub Vec<FeatureName>);

/// A feature that no open row builds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idle {
    /// The feature, with its task.
    pub feature: FeatureName,
    /// Whether it is there.
    pub stands: Stands,
}

/// Whether a feature that no open row builds is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stands {
    /// Nobody built it, or not as its sentence says now.
    Missing,
    /// It is as its sentence says: the row that built it last and when that ended, where a log says it; none for one
    /// that stood before the task had rows.
    Done(Option<(FeatureRow, Option<At>)>),
}

/// The features a member names for the owner's words: those that stand, and those written with them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// Each with its task.
    pub features: Vec<FeatureName>,
    /// The task of the new ones; none where all stand.
    pub task: Option<TaskId>,
    /// Those that stand and that no open row builds.
    pub idle: Vec<Idle>,
}

impl fmt::Display for Touches {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<String> = self.0.iter().map(ToString::to_string).collect();
        f.write_str(
            match names.is_empty() {
                true => "none".to_owned(),
                false => names.join(", "),
            }
            .as_str(),
        )
    }
}

impl FromStr for Touches {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Touches, Refusal> {
        match text.trim().is_empty() {
            true => Err(Refusal::new(
                "name features as `Talk, Files`, or say `none`.",
            )),
            false => Ok(Touches(FeatureName::listed(text))),
        }
    }
}

impl FromStr for NewFeatures {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<NewFeatures, Refusal> {
        let given: NewFeatures = toml::from_str(text).map_err(|error| {
            Refusal::new(format!("the features do not read: {error}"))
        })?;
        if given.feature.is_empty() {
            return Err(Refusal::new("the file holds no `[[feature]]`."));
        }
        let mut names = BTreeSet::new();
        for NewFeature {
            area, name, row, ..
        } in &given.feature
        {
            if !names.insert(name) {
                return Err(Refusal::new(format!(
                    "the file names the feature `{name}` twice."
                )));
            }
            if let Some(area) = area
                && (area.trim().is_empty() || area.contains('\n'))
            {
                return Err(Refusal::new(format!(
                    "the `area` of `{name}` is a heading of one line."
                )));
            }
            if let BuiltBy::New(row) = row
                && let word = &row.word
                && word.split_whitespace().count() != 1
            {
                return Err(Refusal::new(format!(
                    "a row is called by one word, not `{word}`."
                )));
            }
        }
        Ok(given)
    }
}

impl NewFeatures {
    /// Those in the file at `path`.
    pub fn read(path: &Path) -> Result<NewFeatures, Refusal> {
        let text = std::fs::read_to_string(path);
        let text =
            text.map_err(|error| Refusal::new(format!("{}: {error}", path.display())))?;
        text.parse().map_err(|refusal: Refusal| {
            Refusal::new(format!("{}: {}", path.display(), refusal.reason()))
        })
    }

    /// Whether they get a task of their own.
    pub fn opens(&self) -> bool {
        matches!(self.task, Whose::New(_))
    }

    /// The steps that their new rows come with.
    fn steps(&self) -> Vec<RowList> {
        let rows = self
            .feature
            .iter()
            .filter_map(|feature| match &feature.row {
                BuiltBy::New(row) => Some(row.as_ref()),
                BuiltBy::Standing(_) => None,
            });
        let list = |row: &NewRow| {
            Some(RowList {
                row: row.word.clone(),
                steps: row.steps.clone()?,
            })
        };
        rows.filter_map(list).collect()
    }

    /// `held`, a task's `spec.md`, with each of them in it: a new one last of its area, whose table is added at the end
    /// where there is none, and a sentence in the place of the one that stood.
    fn spec_over(&self, held: &str) -> Result<String, Refusal> {
        let mut text = held.to_owned();
        for feature in &self.feature {
            let NewFeature {
                area,
                name,
                feature,
                ..
            } = feature;
            let spec = Spec::from_str(&text)
                .map_err(|error| Refusal::new(format!("spec.md: {error}.")))?;
            let plan = Plan::from(text.as_str());
            text = match (spec.feature(name), area) {
                (Some(old), Some(area)) if old.area != *area => {
                    return Err(Refusal::new(format!(
                        "`{name}` stands under `{}`, not `{area}`: leave `area` out for a feature that stands.",
                        old.area
                    )));
                }
                (Some(_), _) => {
                    let line = plan
                        .lines()
                        .find(|line| line.cell(COLUMNS[0]) == Some(name));
                    line.and_then(|line| plan.with_cell(line.text(), COLUMNS[1], feature))
                        .ok_or_else(|| {
                            Refusal::new(format!(
                                "spec.md: the line of `{name}` does not read."
                            ))
                        })?
                }
                (None, None) => {
                    return Err(Refusal::new(format!(
                        "`{name}` is a new feature: name its `area`, the heading it stands under."
                    )));
                }
                (None, Some(area)) => {
                    let under = |line: &str| line.trim_start_matches('#').trim() == area;
                    let stands = plan
                        .lines()
                        .map(|line| line.under().to_owned())
                        .find(|line| under(line));
                    let heading = stands.unwrap_or_else(|| format!("## {area}"));
                    plan.with_row(&heading, &COLUMNS, &[name, feature, ""])
                }
            };
        }
        Ok(text)
    }

    /// `held`, a task's plan, with the row that builds each of them; a new row names `decision`, which asks for it.
    fn plan_over(
        &self,
        held: &str,
        decision: Option<DecisionId>,
    ) -> Result<String, Refusal> {
        let mut text = held.to_owned();
        for feature in &self.feature {
            let (name, plan) = (&feature.name, Plan::from(text.as_str()));
            text = match &feature.row {
                BuiltBy::Standing(word) => {
                    let row = plan.open_row(Row::id_of(word)).ok_or_else(|| {
                        Refusal::new(format!(
                            "`{name}`: the plan has no open row `{word}` to build it."
                        ))
                    })?;
                    let mut names = row.features.clone();
                    let new = FeatureName::from(name.as_str());
                    if !names.contains(&new) {
                        names.push(new);
                    }
                    let cell: Vec<String> =
                        names.iter().map(ToString::to_string).collect();
                    plan.with_cell(&row.line, COLUMNS[1], &cell.join(", ")).ok_or_else(|| {
                        Refusal::new(format!(
                            "row {word} stands in a table without a column `feature`, so it can't say that it builds \
                             `{name}`: give the table one."
                        ))
                    })?
                }
                BuiltBy::New(row) => {
                    let id = Row::id_of(&row.word);
                    if plan.open_row(id).is_some() {
                        return Err(Refusal::new(format!(
                            "`{name}`: the plan has an open row `{id}`. Say `row = \"{id}\"` where it builds this too, \
                             or take another word."
                        )));
                    }
                    let points = row.points.to_string();
                    let cells = [
                        ("owner", row.owner.as_str()),
                        ("files", &row.files),
                        ("after", &row.after),
                        ("points", &points),
                        (COLUMNS[1], name),
                        ("state", "open"),
                    ];
                    let plain = row.plain();
                    let plain = plain.as_ref().map(Plain::cells).unwrap_or_default();
                    plan.with_new_row(&row.label(decision), &cells, &plain)
                }
            };
        }
        Ok(text)
    }
}

impl NewRow {
    /// What it is in plain words; none where the file says not what it does.
    fn plain(&self) -> Option<Plain> {
        let said = |cell: &Option<String>| cell.as_ref().map(|cell| cell.one_line());
        Some(Plain {
            what: said(&self.what)?,
            why: said(&self.why),
            gives: said(&self.gives),
        })
    }

    /// Its first cell: its word and first sentence in bold, then the rest, and `decision`, which asks for it.
    fn label(&self, decision: Option<DecisionId>) -> String {
        let text = self.text.one_line();
        let (first, rest) = text.split_once(". ").unwrap_or((&text, ""));
        let mut label = format!(
            "**{}: {}**",
            Row::id_of(&self.word),
            first.trim_end_matches('.')
        );
        if let Some(id) = decision {
            label += &format!(" ({id})");
        }
        label += ".";
        if !rest.is_empty() {
            label += &format!(" {rest}");
        }
        label
    }
}

impl Company<'_> {
    /// Writes new features with their rows to `task_id`, for its manager or team lead: its `spec.md`, then its plan.
    pub fn plan_features(
        &mut self,
        task_id: &TaskId,
        new: &NewFeatures,
        split: SplitAnswer<'_>,
        word: WordAnswer<'_>,
    ) -> Result<Vec<Planned>, CompanyError> {
        if new.task != Whose::Standing(task_id.clone()) {
            return Err(Refusal::new(format!(
                "the file names another task than {task_id}. A task of its own comes with the decision that asks for \
                 it, by `co decision add --features <file>`."
            ))
            .into());
        }
        let store = self.store;
        store.write(|write| self.write_features(write, task_id, (new, split, word), None))
    }

    /// The features that words recorded for `own` name: `stays`, which stand, and `new`, whose task is opened in
    /// `write` at `pin` where they get one of their own. A name that stands nowhere is refused.
    pub fn name_features(
        &mut self,
        write: &mut Write<'_>,
        own: Option<&TaskId>,
        stays: &[FeatureName],
        new: Option<(&NewFeatures, Option<&Pin>)>,
    ) -> Result<Named, CompanyError> {
        let (mut features, mut standing) = (Vec::new(), Vec::new());
        for name in stays {
            let Some(task) = name.task.as_ref().or(own) else {
                return Err(Refusal::new(format!(
                    "name the task of `{name}`: `T-…/{name}`, or `--task`."
                ))
                .into());
            };
            let spec = Spec::from_str(&write.text(task.as_str(), TaskFile::Spec)?);
            let spec =
                spec.map_err(|error| Refusal::new(format!("{task} spec.md: {error}.")))?;
            let Some(feature) = spec.feature(&name.name) else {
                return Err(Refusal::new(format!(
                    "{task} has no feature `{}`: a new one comes with its work, by `--features <file>`.",
                    name.name
                ))
                .into());
            };
            standing.push((task, feature.clone()));
            features.push(FeatureName {
                task: Some(task.clone()),
                name: name.name.clone(),
            });
        }
        let idle = Company::idle(write, &standing)?;
        let Some((new, pin)) = new else {
            return Ok(Named {
                features,
                task: None,
                idle,
            });
        };
        let task = match (&new.task, pin) {
            (Whose::Standing(task), _) => task.clone(),
            (Whose::New(opening), Some(pin)) => {
                let Some(goal) = Goal::said(&opening.goal) else {
                    return Err(Refusal::new(
                        "a new task says what it is for: `goal = \"…\"` in `task`.",
                    )
                    .into());
                };
                let task = NewTask {
                    title: &opening.title,
                    repos: &opening.repos,
                    pin,
                    chatted: None,
                    goal: &goal,
                    differs: opening.differs.as_deref(),
                    into: None,
                    again: "`differs = \"…\"` beside `goal` in the file's `task`.",
                };
                self.open_task(write, &task)?
                    .id
                    .parse()
                    .map_err(Refusal::of)?
            }
            (Whose::New(_), None) => {
                return Err(
                    Refusal::new("a new task needs the commit it is pinned to.").into()
                )
            }
        };
        features.extend(new.feature.iter().map(|feature| FeatureName {
            task: Some(task.clone()),
            name: feature.name.clone(),
        }));
        Ok(Named {
            features,
            task: Some(task),
            idle,
        })
    }

    /// Those of `standing`, each a feature with its task, that no open row of the tasks in `write` builds.
    fn idle(
        write: &Write<'_>,
        standing: &[(&TaskId, Feature)],
    ) -> Result<Vec<Idle>, CompanyError> {
        let of: BTreeSet<&str> = standing.iter().map(|(task, _)| task.as_str()).collect();
        if of.is_empty() {
            return Ok(Vec::new());
        }
        let tasks = write.tasks()?.tasks;
        let building = Building::of(&of, &tasks, |id| write.plan(id))?;
        let idle = standing.iter().filter_map(|(task, feature)| {
            let stands = match building.state(task.as_str(), feature) {
                FeatureState::Building => return None,
                FeatureState::Missing => Stands::Missing,
                FeatureState::Done => Stands::Done(
                    building
                        .done(task.as_str(), &feature.name)
                        .map(|(row, at)| (row.clone(), at)),
                ),
            };
            Some(Idle {
                feature: FeatureName {
                    task: Some((*task).clone()),
                    name: feature.name.clone(),
                },
                stands,
            })
        });
        Ok(idle.collect())
    }

    /// Writes `new` into the `spec.md` and the plan of `task_id`, each by the checks of a hand write; a new row names
    /// `decision`, which asks for it, and stands by the answer `split`. A closed task gets none, as nobody works there.
    pub fn write_features(
        &mut self,
        write: &mut Write<'_>,
        task_id: &TaskId,
        (new, split, word): (&NewFeatures, SplitAnswer<'_>, WordAnswer<'_>),
        decision: Option<DecisionId>,
    ) -> Result<Vec<Planned>, CompanyError> {
        if !write.load(task_id.as_str())?.open() {
            return Err(Refusal::new(format!(
                "{task_id} is closed, so nobody would build it there: name an open task, or give it a task of its own."
            ))
            .into());
        }
        let steps = new.steps();
        let mut planned = Vec::new();
        for file in [HandFile::Spec, HandFile::Plan] {
            let held = write.text(task_id.as_str(), file.file())?;
            let text = match file {
                HandFile::Spec => new.spec_over(&held)?,
                _ => new.plan_over(&held, decision)?,
            };
            let rewrite = Rewrite {
                task_id,
                file,
                text: &text,
                base: None,
                same: &[],
                split,
                word: match file {
                    HandFile::Plan => word,
                    _ => WordAnswer::Beside,
                },
                steps: match file {
                    HandFile::Plan => &steps,
                    _ => &[],
                },
            };
            let made = self.planned(write, &rewrite);
            planned.push(made.map_err(|error| self.counted(error))?);
        }
        Ok(planned)
    }
}

//! What a workflow asks of whoever starts it by hand: the inputs its file names under `workflow_dispatch`.

use std::{
    collections::BTreeMap,
    fmt,
    str::FromStr,
};

use co_core::Repo;
use yaml_rust2::{
    ScanError,
    Yaml,
    YamlLoader,
};

use crate::act::WorkflowFile;

/// The front of every link to a workflow, and what stands between its repository and its file.
const GITHUB: &str = "https://github.com/";
const WORKFLOWS: &str = "/actions/workflows/";

/// A workflow of a repository, named by its link: `https://github.com/<owner>/<repo>/actions/workflows/<file>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowRef {
    /// Its repository.
    pub repo: Repo,
    /// Its file.
    pub file: WorkflowFile,
}

/// A text that is no link to a workflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "not a workflow's link: https://github.com/<owner>/<repo>/actions/workflows/<file>"
)]
pub struct NotAWorkflow;

impl WorkflowRef {
    /// Where its file stands in the repository.
    pub fn path(&self) -> String {
        format!(".github/workflows/{}", self.file)
    }
}

impl FromStr for WorkflowRef {
    type Err = NotAWorkflow;

    fn from_str(link: &str) -> Result<WorkflowRef, NotAWorkflow> {
        let (repo, file) = link
            .strip_prefix(GITHUB)
            .and_then(|rest| rest.split_once(WORKFLOWS))
            .ok_or(NotAWorkflow)?;
        Ok(WorkflowRef {
            repo: repo.parse().map_err(|_| NotAWorkflow)?,
            file: file.parse().map_err(|_| NotAWorkflow)?,
        })
    }
}

impl fmt::Display for WorkflowRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{GITHUB}{}{WORKFLOWS}{}", self.repo, self.file)
    }
}

/// Why a workflow can't be started by hand with the inputs given.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FormError {
    /// Its file is no YAML.
    #[error("the workflow's file doesn't read: {0}")]
    Unread(#[from] ScanError),
    /// It has no `workflow_dispatch`.
    #[error("the workflow is not started by hand: its file has no `workflow_dispatch`")]
    NotByHand,
    /// It has no input of that name.
    #[error("the workflow has no input `{name}`; it has: {has}")]
    Unknown {
        /// The name.
        name: String,
        /// The names it has, with commas between them.
        has: String,
    },
    /// An input has neither a value nor a default, and the workflow requires it or takes only certain values.
    #[error("the input `{0}` needs a value: the workflow has no default for it")]
    Missing(String),
    /// An input takes other values.
    #[error("the input `{name}` can't be `{value}`; it takes: {takes}")]
    Value {
        /// The input.
        name: String,
        /// What it was given.
        value: String,
        /// What it takes, with commas between them.
        takes: String,
    },
}

/// One input.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Field {
    required: bool,
    /// What GitHub gives it where nothing is.
    default: Option<String>,
    /// The only values it takes; empty where it takes any.
    takes: Vec<String>,
}

impl Field {
    fn of(field: &Yaml) -> Field {
        let takes = match field["type"].as_str() {
            Some("boolean") => vec!["true".to_owned(), "false".to_owned()],
            Some("choice") => field["options"]
                .as_vec()
                .into_iter()
                .flatten()
                .filter_map(Field::text)
                .collect(),
            _ => Vec::new(),
        };
        Field {
            required: field["required"].as_bool().unwrap_or(false),
            default: Field::text(&field["default"]),
            takes,
        }
    }

    /// A plain value as GitHub passes it on; none for an empty one.
    fn text(value: &Yaml) -> Option<String> {
        match value {
            Yaml::String(text) | Yaml::Real(text) => Some(text.clone()),
            Yaml::Integer(number) => Some(number.to_string()),
            Yaml::Boolean(yes) => Some(yes.to_string()),
            _ => None,
        }
    }
}

/// The inputs of a workflow that is started by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartForm(BTreeMap<String, Field>);

impl StartForm {
    /// The form of the workflow whose file holds `text`.
    pub fn read(text: &str) -> Result<StartForm, FormError> {
        let file = YamlLoader::load_from_str(text)?;
        let on = file.first().map_or(&Yaml::BadValue, |file| &file["on"]);
        let by_hand = |event: &Yaml| event.as_str() == Some("workflow_dispatch");
        let inputs = match on {
            Yaml::Hash(events) => events
                .iter()
                .find(|(event, _)| by_hand(event))
                .map(|(_, form)| &form["inputs"]),
            Yaml::Array(events) => events.iter().any(by_hand).then_some(&Yaml::BadValue),
            event => by_hand(event).then_some(&Yaml::BadValue),
        };
        let fields = inputs
            .ok_or(FormError::NotByHand)?
            .as_hash()
            .into_iter()
            .flatten();
        let fields = fields
            .filter_map(|(name, field)| Some((Field::text(name)?, Field::of(field))));
        Ok(StartForm(fields.collect()))
    }

    /// All the workflow starts with where it is given `inputs`: the defaults of the others are among them, so that
    /// nothing that decides what it does goes unsaid. An empty value counts as none.
    pub fn filled(
        &self,
        mut inputs: BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, FormError> {
        if let Some(name) = inputs.keys().find(|name| !self.0.contains_key(*name)) {
            let has: Vec<&str> = self.0.keys().map(String::as_str).collect();
            return Err(FormError::Unknown {
                name: name.clone(),
                has: if has.is_empty() {
                    "none".to_owned()
                } else {
                    has.join(", ")
                },
            });
        }
        inputs.retain(|_, value| !value.is_empty());
        for (name, field) in &self.0 {
            let default = field.default.as_ref().filter(|value| !value.is_empty());
            let Some(value) = inputs.get(name).or(default).cloned() else {
                if field.required || !field.takes.is_empty() {
                    return Err(FormError::Missing(name.clone()));
                }
                continue;
            };
            if !field.takes.is_empty() && !field.takes.contains(&value) {
                return Err(FormError::Value {
                    name: name.clone(),
                    value,
                    takes: field.takes.join(", "),
                });
            }
            inputs.insert(name.clone(), value);
        }
        Ok(inputs)
    }
}

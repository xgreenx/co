//! Whether somebody can use a decision of the owner's again: one plain call to a model, without a tool and without the
//! prompt cache, which no second call would read.

use std::{
    borrow::Cow,
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    company::OWNER,
};
use co_usage::{
    Headless,
    HeadlessEnd,
    SignedIn as _,
    Tokens,
    Uncached as _,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::session::{
    Bare as _,
    Bounds,
    Given as _,
    Opened,
    ReadError,
    input,
};

/// The call's whole system prompt, the owner's name written `{owner}`.
const PROMPT: &str = include_str!("decided.md");
/// The schema of an [`Answer`].
const SCHEMA: &str = include_str!("decided.json");
/// The reason of a no in it that holds only where something was built.
const BUILT: &str = r#""built", "#;
/// How long a call may take.
const DEADLINE: Duration = Duration::from_secs(150);

/// A feature that a decision asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AskedFeature {
    /// The sentence that says what it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub says: Option<String>,
    /// Whether it was built; else it was given up.
    pub built: bool,
}

/// What the model is shown of a decision.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Decided {
    /// The owner's words.
    pub words: String,
    /// What was recorded that they settle.
    pub settles: String,
    /// What the owner was asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    /// The title of its task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// For whom it holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds_for: Option<String>,
    /// What ends it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds_until: Option<String>,
    /// Why it is over; none while it holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub over: Option<String>,
    /// What it asked to be built; empty where nobody named anything.
    pub features: Vec<AskedFeature>,
    /// The decisions that it names.
    pub named: Vec<Opened>,
    /// The lines nearest to it that members read without any note.
    pub told: Vec<Opened>,
    /// The roles a note may name.
    pub roles: Vec<String>,
    /// The repositories it may name.
    pub repositories: Vec<String>,
}

/// What the model says of a decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reuse {
    /// Somebody can use it again, by this note.
    Yes(Draft),
    /// Nobody can, and why.
    No(String),
}

/// The note that a yes makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// What it says.
    pub text: String,
    /// When somebody needs it.
    pub when: String,
    /// The roles it is for; all where there is none.
    pub roles: Vec<String>,
    /// The repositories it is for; all where there is none.
    pub repositories: Vec<String>,
}

/// The model's answer, before it is known to be a yes or a no.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    why: String,
    reuse: bool,
    no: String,
    text: String,
    when: String,
    roles: Vec<String>,
    repositories: Vec<String>,
}

/// Calls the model.
pub struct Judge<'r> {
    /// What runs `claude`.
    pub runner: &'r dyn CommandRunner,
    /// The program to run, `Home::claude`.
    pub program: PathBuf,
    /// The model, by its id in a model call.
    pub model: &'r str,
    /// The most a call may cost, in dollars at list price.
    pub dollars: f64,
    /// The caller's environment, of which the call keeps its PATH, its home and its user.
    pub env: Env,
    /// The folder it runs in, which it has no tool to read.
    pub folder: PathBuf,
}

impl Decided {
    /// The schema of its answer: `built` is one only where a feature was.
    fn schema(&self) -> Cow<'static, str> {
        match self.features.iter().any(|feature| feature.built) {
            true => SCHEMA.into(),
            false => SCHEMA.replace(BUILT, "").into(),
        }
    }

    /// `answer` as a yes or a no; else what is wrong with it.
    fn reuse(&self, answer: Answer) -> Result<Reuse, &'static str> {
        let Answer {
            why,
            reuse,
            no,
            text,
            when,
            roles,
            repositories,
        } = answer;
        let (has_text, has_when) = (!text.trim().is_empty(), !when.trim().is_empty());
        match (reuse, no.is_empty()) {
            (false, false) if !has_text && !has_when => {
                Ok(Reuse::No(format!("{no}: {why}")))
            }
            (true, true) if has_text && has_when => {
                let known = roles.iter().all(|role| self.roles.contains(role))
                    && repositories
                        .iter()
                        .all(|one| self.repositories.contains(one));
                known
                    .then_some(Reuse::Yes(Draft {
                        text,
                        when,
                        roles,
                        repositories,
                    }))
                    .ok_or("it names a role or a repository that is not there")
            }
            _ => Err("it is a yes and a no at once"),
        }
    }
}

impl Judge<'_> {
    /// Whether somebody can use `decided` again, and what the call cost.
    pub fn judge(&self, decided: &Decided) -> Result<(Reuse, Tokens), ReadError> {
        let dollars = self.dollars.to_string();
        let prompt = PROMPT.replace("{owner}", &OWNER);
        let schema = decided.schema();
        let bounds = Bounds {
            schema: &schema,
            dollars: Some(&dollars),
            looks: None,
            blocks: false,
        };
        let material = input(decided).map_err(|source| ReadError::Json {
            what: "decision",
            source,
        })?;
        let session = Headless {
            program: &self.program,
            model: self.model,
            prompt: prompt.as_str().into(),
            tools: "",
        };
        let argv = session.argv(&[&["--effort", "low"], &bounds.flags()[..]].concat());
        let command = Command::new(argv, DEADLINE)
            .env(self.env.bare().signed_in().uncached())
            .cwd(&self.folder)
            .input(material);
        let done = self.runner.run(&command)?;
        let Ok(ending) = serde_json::from_slice::<HeadlessEnd<Answer>>(&done.stdout)
        else {
            done.checked()?;
            return Err(ReadError::Silent);
        };
        let (answer, spent) = ending.given()?;
        match decided.reuse(answer) {
            Ok(reuse) => Ok((reuse, spent)),
            Err(why) => Err(ReadError::Askew { why, spent }),
        }
    }
}

//! A file of the company as origin's main holds it. An edit that nobody merged changes nothing here.

use std::{
    fmt::Display,
    path::PathBuf,
    str::FromStr,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Env,
    Refusal,
    Whole as _,
    company::main_ref,
    daemon::Serves,
};
use co_slack::{
    RulesRoute,
    SettingsRoute,
    SlackSettings,
};

use crate::main_head::MainHead;

/// Who may ask the application, what it answers from, and its limits.
pub const SETTINGS: &str = "build/slack.toml";
/// What an answer keeps to.
pub const RULES: &str = "build/answers/rules.md";

/// One file of origin's main, read as a `T`.
pub struct Merged<T> {
    /// What git is asked with.
    env: Env,
    /// The main checkout.
    main: PathBuf,
    /// The file, from the checkout's top.
    path: &'static str,
    /// The last that read.
    last: Mutex<Option<Read<T>>>,
}

/// The file at one commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read<T> {
    /// The commit.
    pub commit: String,
    /// Its text.
    pub text: String,
    /// What the text says.
    pub value: T,
}

impl<T: FromStr<Err: Display> + Clone> Merged<T> {
    /// The file `path` of the checkout `main`'s origin.
    pub fn of(env: Env, main: PathBuf, path: &'static str) -> Merged<T> {
        Merged {
            env,
            main,
            path,
            last: Mutex::default(),
        }
    }

    /// The file as main holds it now; refused once main holds it no more. Where it does not read, the last that did
    /// stands; without one, the refusal says why.
    pub fn now(&self) -> Result<Read<T>, Refusal> {
        let mut last = self.last.lock().whole();
        match (self.read(last.as_ref()), &*last) {
            (Ok(Some(read)), _) => Ok(last.insert(read).clone()),
            (Ok(None), _) => {
                *last = None;
                Err(Refusal::new(format!(
                    "{} holds no {}",
                    main_ref(),
                    self.path
                )))
            }
            (Err(why), Some(read)) => {
                tracing::warn!(
                    path = self.path,
                    commit = read.commit,
                    "the last that read stands: {why}"
                );
                Ok(read.clone())
            }
            (Err(why), None) => Err(why),
        }
    }

    /// The file at main's commit, which is `last` while the commit is; none where main holds no such file.
    fn read(&self, last: Option<&Read<T>>) -> Result<Option<Read<T>>, Refusal> {
        let head = MainHead::of(&self.env, &self.main);
        let commit = head.pin()?;
        if let Some(last) = last.filter(|last| last.commit == commit) {
            return Ok(Some(last.clone()));
        }
        if head.files(&commit, self.path)?.is_empty() {
            return Ok(None);
        }
        let text = head.file(&commit, self.path)?;
        let value = text.parse().map_err(|e| {
            Refusal::new(format!("{} at {commit} does not read: {e}", self.path))
        })?;
        Ok(Some(Read {
            commit,
            text,
            value,
        }))
    }
}

/// Tells the application its settings.
pub struct TellsSettings(pub Arc<Merged<SlackSettings>>);

impl Serves for TellsSettings {
    type Route = SettingsRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<String, Refusal> {
        self.0.now().map(|read| read.text)
    }
}

/// Tells the application what an answer keeps to.
pub struct TellsRules(pub Merged<String>);

impl Serves for TellsRules {
    type Route = RulesRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<String, Refusal> {
        self.0.now().map(|read| read.text)
    }
}

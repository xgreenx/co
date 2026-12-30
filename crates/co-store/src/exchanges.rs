//! `exchange.toml`: whose chats change their conversation by an exchange of its content, and what a new one begins as.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io,
    path::PathBuf,
};

use co_core::{
    Build,
    ConfigError,
    ForWhom,
    MANAGER,
    Positions,
    Switches,
    TEAM_LEAD,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    de::IgnoredAny,
};
use thiserror::Error;

use crate::{
    roster::{
        Member,
        Roster,
    },
    settings::SettingsSet,
};

/// What stands for the conversation's name in the file that a new one begins as.
const CONVERSATION: &str = "{conversation}";
/// How the app names the chats it starts.
const OF_THE_APP: &str = "local_";

/// `exchange.toml`: whose chats change their conversation by an exchange of its content.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchanges {
    /// Whose.
    #[serde(rename = "for")]
    pub members: ForWhom,
    /// The file beside the settings that a new conversation begins as. `{conversation}` stands for its name there, `{at}`
    /// for the moment. A chat does not start on every file: this one has to be tried.
    pub begins: PathBuf,
}

impl Exchanges {
    /// The file's name.
    pub const FILE: &'static str = "exchange.toml";

    /// The rule of the company's settings; none where they hold no such file.
    pub fn of(build: &Build) -> Result<Option<Exchanges>, ConfigError> {
        build.read_if_there(Exchanges::FILE)
    }

    /// The text that the conversation `name` begins as at `now`.
    pub fn begins(
        &self,
        build: &Build,
        name: &str,
        now: Timestamp,
    ) -> Result<String, BeginsError> {
        let text = self.beginning(build)?;
        Ok(text
            .replace(CONVERSATION, name)
            .replace("{at}", &format!("{now:.3}")))
    }

    /// The text that a new conversation begins as, from the file beside those of `build`; refused where no chat could read it.
    pub fn beginning(&self, build: &Build) -> Result<String, BeginsError> {
        let path = build.path().join(&self.begins);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) => return Err(BeginsError::Unread { path, source }),
        };
        for (line, one) in text.lines().enumerate() {
            let read = serde_json::from_str::<BTreeMap<String, IgnoredAny>>(one);
            if let Err(source) = read {
                let line = line + 1;
                return Err(BeginsError::Line { path, line, source });
            }
        }
        match text.contains(CONVERSATION) {
            true => Ok(text),
            false => Err(BeginsError::Nameless(path)),
        }
    }

    /// The sessions of `roster` whose chats go on with their next piece in the conversation of that piece, by the settings
    /// `set`: of those that begin anew at all the ones that this names, whose conversation the staff log tells. A team lead
    /// and the manager keep one conversation for all they do.
    pub fn chats(
        set: &SettingsSet,
        roster: &Roster,
    ) -> Result<BTreeSet<String>, ConfigError> {
        let Some(exchanges) = Exchanges::of(&set.build)? else {
            return Ok(BTreeSet::new());
        };
        let fresh = &set.config.routing.fresh_start;
        let served = roster.members().iter().filter(|member| {
            exchanges.serves(member)
                && fresh.serves(&member.name, &member.role)
                && ![MANAGER, TEAM_LEAD].contains(&member.role.as_str())
                && roster.running.contains_key(&member.session)
        });
        Ok(served.map(|member| member.session.clone()).collect())
    }

    /// Whether the chat of `member` is one of them: a message starts no session again but the app's own.
    pub fn serves(&self, member: &Member) -> bool {
        member.session.starts_with(OF_THE_APP)
            && self.members.serves(&member.name, &member.role)
    }
}

/// Why no chat can start on the file that a new conversation begins as.
#[derive(Debug, Error)]
pub enum BeginsError {
    /// It does not read.
    #[error("{} does not read: {source}", path.display())]
    Unread {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A line is no object of JSON.
    #[error("{}:{line} is no object of JSON: {source}", path.display())]
    Line {
        /// The file.
        path: PathBuf,
        /// The line's number.
        line: usize,
        /// Why.
        source: serde_json::Error,
    },
    /// It does not say where the conversation's name goes.
    #[error("{} names the conversation nowhere: write `{CONVERSATION}` where its name goes", .0.display())]
    Nameless(PathBuf),
}

impl Switches for Exchanges {
    fn switches(&self) -> Positions {
        let Exchanges { members, begins: _ } = self;
        [("for".to_owned(), members.is_anybody().into())].into()
    }
}

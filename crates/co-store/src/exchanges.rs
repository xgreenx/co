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
    Compaction,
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
    action::Action,
    roster::{
        Member,
        Roster,
    },
    settings::SettingsSet,
};

/// What stands for the conversation's name in the file that a new one begins as.
const CONVERSATION: &str = "{conversation}";
/// What stands for the chat's folder there, as the whole of a line's `cwd`.
const FOLDER: &str = "{cwd}";
/// How the app names the chats it starts.
const OF_THE_APP: &str = "local_";

/// `exchange.toml`: whose chats change their conversation by an exchange of its content.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchanges {
    /// Whose.
    #[serde(rename = "for")]
    pub members: ForWhom,
    /// The file beside the settings that a new conversation begins as. `{conversation}` stands for its name there, `{cwd}` for
    /// the chat's folder and `{at}` for the moment. A chat does not start on every file: this one has to be tried.
    pub begins: PathBuf,
}

/// A line of a conversation: the folder that it names, by which a chat without a process is found again.
#[derive(Deserialize)]
struct Line {
    cwd: Option<String>,
    /// Read as a map, so that no list passes for a line.
    #[serde(flatten)]
    _rest: BTreeMap<String, IgnoredAny>,
}

impl Exchanges {
    /// The file's name.
    pub const FILE: &'static str = "exchange.toml";

    /// The rule of the company's settings; none where they hold no such file.
    pub fn of(build: &Build) -> Result<Option<Exchanges>, ConfigError> {
        build.read_if_there(Exchanges::FILE)
    }

    /// The text that the conversation `name` of a chat in `folder` begins as at `now`.
    pub fn begins(
        &self,
        build: &Build,
        (name, folder): (&str, &str),
        now: Timestamp,
    ) -> Result<String, BeginsError> {
        let text = self.beginning(build)?;
        let folder = serde_json::to_string(folder).map_err(BeginsError::Folder)?;
        // The folder last: its name may hold any text.
        Ok(text
            .replace(CONVERSATION, name)
            .replace("{at}", &format!("{now:.3}"))
            .replace(&format!("\"{FOLDER}\""), &folder))
    }

    /// The text that a new conversation begins as, from the file beside those of `build`; refused where no chat could read it.
    pub fn beginning(&self, build: &Build) -> Result<String, BeginsError> {
        let path = build.path().join(&self.begins);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) => return Err(BeginsError::Unread { path, source }),
        };
        let mut folder = None;
        for (line, one) in text.lines().enumerate() {
            match serde_json::from_str::<Line>(one) {
                Ok(read) => folder = folder.or(read.cwd),
                Err(source) => {
                    let line = line + 1;
                    return Err(BeginsError::Line { path, line, source });
                }
            }
        }
        if !text.contains(CONVERSATION) {
            return Err(BeginsError::Nameless(path));
        }
        match folder.as_deref() {
            Some(FOLDER) => Ok(text),
            _ => Err(BeginsError::Homeless(path)),
        }
    }

    /// The sessions of `roster` whose chats go on with their next piece in the conversation of that piece, by the settings
    /// `set`: those that this names, whose conversation the staff log tells.
    pub fn chats(
        set: &SettingsSet,
        roster: &Roster,
    ) -> Result<BTreeSet<String>, ConfigError> {
        let Some(exchanges) = Exchanges::of(&set.build)? else {
            return Ok(BTreeSet::new());
        };
        Ok(exchanges.of_staff(roster))
    }

    /// Whether `conversation`, which the chat of `session` runs, was begun for a review, by the settings of `build`; where another
    /// one lies there for its summary, whether that was. Whoever keeps one conversation for all work has none for a review.
    pub fn is_of_review(
        build: &Build,
        roster: &Roster,
        (session, conversation): (&str, &str),
    ) -> Result<bool, ConfigError> {
        let known = roster.lies_in(session, conversation);
        if Action::keeper(known).and_then(Action::reviewed).is_none() {
            return Ok(false);
        }
        let Some(member) = roster.by_session(session) else {
            return Ok(false);
        };
        let exchanges = Exchanges::of(build)?;
        Ok(exchanges.is_some_and(|exchanges| exchanges.keeps(member, roster)))
    }

    /// When `conversation`, which the chat of `session` runs, is compacted: by the `role` of its member, or by the review that it
    /// was begun for. None where the settings of `build` leave it to Claude Code.
    pub fn compaction(
        build: &Build,
        roster: &Roster,
        role: Option<&str>,
        (session, conversation): (&str, &str),
    ) -> Result<Option<Compaction>, ConfigError> {
        let Some(size) = build.compaction(role)? else {
            return Ok(None);
        };
        let runs = (session, conversation);
        let reviews = Exchanges::is_of_review(build, roster, runs)?;
        Ok(Some(if reviews { size.of_review() } else { size }))
    }

    /// The same as [`Exchanges::chats`], by this rule.
    pub fn of_staff(&self, roster: &Roster) -> BTreeSet<String> {
        let members = roster.members().iter();
        let served = members.filter(|member| self.keeps(member, roster));
        served.map(|member| member.session.clone()).collect()
    }

    /// Whether the conversation that `member` of `roster` runs is stored and comes back with its piece of work.
    pub fn keeps(&self, member: &Member, roster: &Roster) -> bool {
        self.may_keep(member) && roster.running.contains_key(&member.session)
    }

    /// Whether the chat of `member` is one of them, once the staff log tells which conversation it runs: a message starts no
    /// session again but the app's own, and a team lead and the manager keep one conversation for all they do.
    pub fn may_keep(&self, member: &Member) -> bool {
        member.session.starts_with(OF_THE_APP)
            && ![MANAGER, TEAM_LEAD].contains(&member.role.as_str())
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
    /// It does not say where the chat's folder goes, without which nothing starts the chat again.
    #[error("{} does not name the chat's folder: write `\"cwd\": \"{FOLDER}\"` into its first line", .0.display())]
    Homeless(PathBuf),
    /// The chat's folder has no form in JSON.
    #[error("the chat's folder can't be written down: {0}")]
    Folder(serde_json::Error),
}

impl Switches for Exchanges {
    fn switches(&self) -> Positions {
        let Exchanges { members, begins: _ } = self;
        [("for".to_owned(), members.is_anybody().into())].into()
    }
}

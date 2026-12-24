//! A question of the page to the daemon: a route on a closed list, and its ask from the address's query.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use co_core::daemon::{self, Daemon, Route, Unanswered};
use co_messages::envelope::Seq;
use co_messages::traffic::TrafficRoute;
use co_page::day::DayRoute;
use co_page::decisions::DecisionsRoute;
use co_page::deploys::DeploysRoute;
use co_page::disk::{AskDisk, DiskRoute};
use co_page::follow::{FollowRoute, Marks};
use co_page::history::HistoryRoute;
use co_page::look::LookRoute;
use co_page::members::MembersRoute;
use co_page::notes::NotesRoute;
use co_page::roles::RolesRoute;
use co_page::rows::RowsRoute;
use co_page::steps::StepsRoute;
use co_page::switches::SwitchesRoute;
use co_page::talk::TalkRoute;
use co_page::tasks::TasksRoute;
use co_page::waits::WaitsRoute;
use co_page::wishes::WishesRoute;
use co_watch::versions::VersionsRoute;
use percent_encoding::percent_decode_str;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::copies::Copies;
use crate::follow::Follower;
use crate::text::Text;

/// How long the daemon has for one answer.
pub(crate) const DEADLINE: Duration = Duration::from_secs(10);

/// How long it has where it reads GitHub first.
pub(crate) const GITHUB_DEADLINE: Duration = Duration::from_secs(60);

/// Why a question has no answer. No reason carries a word of the question or of the daemon's.
#[derive(Clone, Copy, Debug, thiserror::Error)]
pub(crate) enum NoAnswer {
    /// The route's ask has no such field, needs another, or cannot read a value.
    #[error("the question does not fit its route")]
    Unfit,
    /// The daemon refused it.
    #[error("the daemon refused the question")]
    Refused,
    /// The daemon did not answer, or not with what the route answers.
    #[error("the daemon gave no answer")]
    Silent,
    /// As many pages wait for a change as may.
    #[error("too many pages wait")]
    Full,
    /// As many files arrive as may at once.
    #[error("two files arrive already")]
    Arriving,
    /// There is no room for one more file.
    #[error("too many files wait to be sent, or the disk is full")]
    NoRoom,
    /// A file came and could not be kept.
    #[error("the file could not be kept")]
    NotKept,
}

impl From<&Unanswered> for NoAnswer {
    fn from(unanswered: &Unanswered) -> NoAnswer {
        match unanswered {
            Unanswered::Refused(_) => NoAnswer::Refused,
            Unanswered::NotRunning
            | Unanswered::Lost
            | Unanswered::Deadline(_)
            | Unanswered::Late(_)
            | Unanswered::Garbled(_) => NoAnswer::Silent,
        }
    }
}

/// The routes a page may ask. Each only reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Question {
    /// The open tasks.
    Tasks,
    /// Every row of one task's plan.
    Rows,
    /// What waits on the owner.
    Waits,
    /// Who the members are.
    Members,
    /// What happened in the tasks.
    Day,
    /// Who wrote to whom.
    Traffic,
    /// How the company's own switches stand.
    Switches,
    /// What could go from the machine's disk.
    Disk,
    /// What was said about a task.
    Talk,
    /// What was done in one task.
    History,
    /// What the members learned.
    Notes,
    /// What the owner decided.
    Decisions,
    /// How each role is set up.
    Roles,
    /// Which versions the networks pin.
    Versions,
    /// How the page draws and names the company.
    Look,
    /// The deployments of a task.
    Deploys,
    /// The steps a task went through.
    Steps,
    /// What the owner wished for.
    Wishes,
    /// Which parts of the page changed.
    Follow,
}

impl Question {
    /// The route `name` names, if a page may ask it.
    pub(crate) fn named(name: &str) -> Option<Question> {
        match name {
            TasksRoute::NAME => Some(Question::Tasks),
            RowsRoute::NAME => Some(Question::Rows),
            WaitsRoute::NAME => Some(Question::Waits),
            MembersRoute::NAME => Some(Question::Members),
            DayRoute::NAME => Some(Question::Day),
            TrafficRoute::NAME => Some(Question::Traffic),
            SwitchesRoute::NAME => Some(Question::Switches),
            DiskRoute::NAME => Some(Question::Disk),
            TalkRoute::NAME => Some(Question::Talk),
            HistoryRoute::NAME => Some(Question::History),
            NotesRoute::NAME => Some(Question::Notes),
            DecisionsRoute::NAME => Some(Question::Decisions),
            RolesRoute::NAME => Some(Question::Roles),
            DeploysRoute::NAME => Some(Question::Deploys),
            StepsRoute::NAME => Some(Question::Steps),
            VersionsRoute::NAME => Some(Question::Versions),
            LookRoute::NAME => Some(Question::Look),
            WishesRoute::NAME => Some(Question::Wishes),
            FollowRoute::NAME => Some(Question::Follow),
            _ => None,
        }
    }

    /// The daemon's answer as JSON to the ask that `query` holds, the text behind the address's `?`.
    pub(crate) fn ask(self, query: &str, daemon: &dyn Daemon, shared: &Shared) -> Result<Arc<Text>, NoAnswer> {
        let read = || {
            let json = self.read(Fields::read(query)?, daemon, &shared.follower)?;
            Ok(Arc::new(Text::from(json)))
        };
        match self {
            // A copy would begin no new look, and hold an old free space.
            Question::Follow | Question::Disk => read(),
            _ => shared.copies.outcome((self, query.to_owned()), &shared.follower, read),
        }
    }

    /// Whether its answer goes out packed. The length of a packed answer tells whether what somebody outside wrote stands
    /// in it twice, so an answer that also holds a secret never joins these.
    pub(crate) fn packs(self) -> bool {
        matches!(self, Question::Tasks)
    }

    fn read(self, fields: Fields, daemon: &dyn Daemon, follower: &Follower) -> Result<String, NoAnswer> {
        match self {
            Question::Tasks => fields.none().and_then(|ask| answer::<TasksRoute>(&ask, daemon)),
            Question::Rows => fields.ask().and_then(|ask| answer::<RowsRoute>(&ask, daemon)),
            Question::Waits => fields.none().and_then(|ask| answer::<WaitsRoute>(&ask, daemon)),
            Question::Members => fields.none().and_then(|ask| answer::<MembersRoute>(&ask, daemon)),
            Question::Day => fields.ask().and_then(|ask| answer::<DayRoute>(&ask, daemon)),
            Question::Traffic => fields.ask().and_then(|ask| answer::<TrafficRoute>(&ask, daemon)),
            Question::Switches => fields.none().and_then(|ask| answer::<SwitchesRoute>(&ask, daemon)),
            Question::Disk => answer::<DiskRoute>(&fields.disk()?, daemon),
            Question::Talk => fields.ask().and_then(|ask| answer::<TalkRoute>(&ask, daemon)),
            Question::History => fields.ask().and_then(|ask| answer::<HistoryRoute>(&ask, daemon)),
            Question::Notes => fields.none().and_then(|ask| answer::<NotesRoute>(&ask, daemon)),
            Question::Decisions => fields.ask().and_then(|ask| answer::<DecisionsRoute>(&ask, daemon)),
            Question::Roles => fields.none().and_then(|ask| answer::<RolesRoute>(&ask, daemon)),
            Question::Deploys => fields.ask().and_then(|ask| answer::<DeploysRoute>(&ask, daemon)),
            Question::Steps => fields.ask().and_then(|ask| answer::<StepsRoute>(&ask, daemon)),
            Question::Versions => fields.none().and_then(|ask| answer::<VersionsRoute>(&ask, daemon)),
            Question::Look => fields.none().and_then(|ask| answer::<LookRoute>(&ask, daemon)),
            Question::Wishes => fields.none().and_then(|ask| answer::<WishesRoute>(&ask, daemon)),
            Question::Follow => json(&follower.follow(fields.marks()?, daemon)?),
        }
    }
}

/// What the pages share, so that many ask the daemon no more than one does.
#[derive(Default)]
pub(crate) struct Shared {
    follower: Follower,
    copies: Copies,
}

impl Shared {
    /// Forgets what the pages read: something was written.
    pub(crate) fn forget(&self) {
        self.copies.forget();
    }
}

/// The answer of a route that only reads.
fn answer<R: Route>(ask: &R::Ask, daemon: &dyn Daemon) -> Result<String, NoAnswer> {
    const { assert!(!R::WRITES, "a page asks no route that writes") };
    json(&daemon::ask::<R>(daemon, ask, DEADLINE).map_err(|unanswered| NoAnswer::from(&unanswered))?)
}

/// What a browser reads.
pub(crate) fn json(answer: &impl Serialize) -> Result<String, NoAnswer> {
    serde_json::to_string(answer).map_err(|_| NoAnswer::Silent)
}

/// The fields of a query, each named once.
struct Fields(BTreeMap<String, String>);

impl Fields {
    /// The fields of `query`, encoded as a form's.
    fn read(query: &str) -> Result<Fields, NoAnswer> {
        let mut fields = BTreeMap::new();
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (name, value) = pair.split_once('=').ok_or(NoAnswer::Unfit)?;
            if fields.insert(Fields::text(name)?, Fields::text(value)?).is_some() {
                return Err(NoAnswer::Unfit);
            }
        }
        Ok(Fields(fields))
    }

    /// A name or a value as it was before the encoding.
    fn text(encoded: &str) -> Result<String, NoAnswer> {
        let spaced = encoded.replace('+', " ");
        let text = percent_decode_str(&spaced).decode_utf8();
        text.map(String::from).map_err(|_| NoAnswer::Unfit)
    }

    /// The ask of a route that takes no field.
    fn none(self) -> Result<(), NoAnswer> {
        self.0.is_empty().then_some(()).ok_or(NoAnswer::Unfit)
    }

    /// The marks a page holds, or none where it names none.
    fn marks(mut self) -> Result<Option<Marks>, NoAnswer> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let marks = Marks {
            started: self.take("started")?,
            mail: Seq(self.take("mail")?),
            store: self.take("store")?,
            staff: self.take("staff")?,
            waits: self.take("waits")?,
            prs: self.take("prs")?,
            unnamed: self.take("unnamed")?,
            quiet: self.take("quiet")?,
            disk: self.take("disk")?,
            deploys: self.take("deploys")?,
        };
        self.none().map(|()| Some(marks))
    }

    /// What a page asks of the disk: the last look, unless it asks for another.
    fn disk(mut self) -> Result<AskDisk, NoAnswer> {
        let again = !self.0.is_empty() && self.take("again")?;
        self.none().map(|()| AskDisk { again })
    }

    /// Takes out the value of the field `name`, which has to be there.
    fn take<T: FromStr>(&mut self, name: &str) -> Result<T, NoAnswer> {
        let value = self.0.remove(name).ok_or(NoAnswer::Unfit)?;
        value.parse().map_err(|_| NoAnswer::Unfit)
    }

    /// The ask with these fields, through JSON, which an ask reads its optional fields from.
    fn ask<A: DeserializeOwned>(self) -> Result<A, NoAnswer> {
        let fields = serde_json::to_string(&self.0).map_err(|_| NoAnswer::Unfit)?;
        serde_json::from_str(&fields).map_err(|_| NoAnswer::Unfit)
    }
}
